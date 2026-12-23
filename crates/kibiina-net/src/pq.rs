//! The post-quantum half of the hub road (ADR-0056).
//!
//! A hub on the open internet can be recorded by anyone on the path, and the
//! recording kept until a quantum computer can break X25519. Until now one
//! thing stood against that: the secret in the link line (ADR-0023). A line is
//! shown on screens and pasted into chats, so it is not enough on its own.
//!
//! So a hub also has an X-Wing key (X25519 and ML-KEM-768, ADR-0019). The line
//! names it by a short fingerprint. The secret mixed into the channel is then
//! made from both: the line's secret and what X-Wing agrees. A recorder needs
//! the line *and* a break of X-Wing.
//!
//! An X-Wing ciphertext is 1,120 bytes, too much to pay on every connection of a
//! person on a small bundle. So the first connection does it in full, and inside
//! that channel the hub hands the device a second secret that no screen ever
//! shows. Later connections mix that in and cost no extra byte.
//!
//! Nothing here is a cipher or a key exchange of ours: X-Wing from
//! `kibiina-crypto`, HKDF-SHA-256 and HMAC-SHA-256, and the Noise pattern of
//! ADR-0023 around them.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use kibiina_core::crypto::Entropy;
use kibiina_core::hex;
use kibiina_crypto::mac::{ct_eq, hkdf_sha256, hmac_sha256, sha256};
use kibiina_crypto::{OsEntropy, hybrid};

use crate::secrets::write_private;

/// Bytes of the fingerprint in a link line.
pub const FINGERPRINT: usize = 16;
/// An X-Wing public key as it travels: the suite byte and 1,216 bytes.
pub const PUBLIC_LEN: usize = 1217;
/// An X-Wing ciphertext.
pub const CIPHERTEXT_LEN: usize = 1120;
/// Resume secrets a device keeps for one hub: the newest secrets it may try.
const KEPT: usize = 4;
const MAGIC: &str = "kibiina-hub-pq 1";

/// How a line names the hub's X-Wing key.
pub fn fingerprint(public: &[u8]) -> [u8; FINGERPRINT] {
    let mut m = b"kibiina-hub-kem/1".to_vec();
    m.extend_from_slice(public);
    let mut out = [0u8; FINGERPRINT];
    out.copy_from_slice(&sha256(&m)[..FINGERPRINT]);
    out
}

/// Shows that someone who asks for the hub's key holds the line, so the hub
/// says nothing to a stranger.
pub(crate) fn ask_proof(link_secret: &[u8; 32], nonce: &[u8; 16]) -> [u8; 16] {
    let mut m = b"kibiina-hub-kem-ask/1".to_vec();
    m.extend_from_slice(nonce);
    let mut out = [0u8; 16];
    out.copy_from_slice(&hmac_sha256(link_secret, &m)[..16]);
    out
}

pub(crate) fn ask_is_from_a_holder(
    link_secrets: &[[u8; 32]],
    nonce: &[u8; 16],
    proof: &[u8],
) -> bool {
    link_secrets
        .iter()
        .fold(false, |found, s| ct_eq(&ask_proof(s, nonce), proof) | found)
}

/// The secret of a channel opened with a fresh X-Wing agreement.
pub(crate) fn psk_from_kem(link_secret: &[u8; 32], shared: &[u8; 32], ct: &[u8]) -> [u8; 32] {
    let mut info = b"kibiina-hub-pq/1".to_vec();
    info.extend_from_slice(&sha256(ct));
    hkdf_sha256(link_secret, shared, &info)
}

/// The secret of a channel opened with what an earlier one handed over.
pub(crate) fn psk_from_resume(link_secret: &[u8; 32], resume: &[u8; 32]) -> [u8; 32] {
    hkdf_sha256(link_secret, resume, b"kibiina-hub-pq-resume/1")
}

/// A fresh agreement with the hub's key: what to send, and the shared secret.
/// `None` when the key is not a valid X-Wing key.
pub(crate) fn encapsulate(public: &[u8]) -> Option<(Vec<u8>, [u8; 32])> {
    if public.len() != PUBLIC_LEN {
        return None;
    }
    let mut seed = [0u8; 64];
    OsEntropy.fill(&mut seed);
    let (shared, ct) = hybrid::encapsulate_derand(&public[1..], &seed)?;
    Some((ct, shared))
}

/// The hub's side.
pub struct HubKem {
    secret: [u8; 32],
    public: Vec<u8>,
    resume_key: [u8; 32],
}

impl HubKem {
    pub fn new(secret: [u8; 32]) -> Self {
        Self {
            public: hybrid::public_from_secret(&secret),
            resume_key: hmac_sha256(&secret, b"kibiina-hub-resume-key/1"),
            secret,
        }
    }

    pub fn public(&self) -> &[u8] {
        &self.public
    }

    pub fn fingerprint(&self) -> [u8; FINGERPRINT] {
        fingerprint(&self.public)
    }

    pub(crate) fn decapsulate(&self, ct: &[u8]) -> Option<[u8; 32]> {
        hybrid::decapsulate(&self.secret, ct)
    }

    /// The second secret that goes with a link secret. It changes when the
    /// line's secret changes, so a removed device never learns the new one
    /// (ADR-0043).
    pub(crate) fn resume_for(&self, link_secret: &[u8; 32]) -> [u8; 32] {
        let mut m = b"kibiina-hub-resume/1".to_vec();
        m.extend_from_slice(link_secret);
        hmac_sha256(&self.resume_key, &m)
    }
}

/// Which link secret a resume secret belongs to, without writing the secret.
fn id_of(link_secret: &[u8; 32]) -> [u8; 32] {
    let mut m = b"kibiina-hub-resume-id/1".to_vec();
    m.extend_from_slice(link_secret);
    sha256(&m)
}

#[derive(Default)]
struct Known {
    public: Option<Vec<u8>>,
    /// Newest first: which link secret, and the resume secret for it.
    resume: Vec<([u8; 32], [u8; 32])>,
}

/// What a device remembers about one hub's post-quantum side, so the next
/// connection costs nothing extra. Losing it costs about 2.5 KB once.
pub struct PqCache {
    path: Option<PathBuf>,
    hub_public: [u8; 32],
    known: Mutex<Known>,
}

impl PqCache {
    pub fn in_memory(hub_public: [u8; 32]) -> Self {
        Self {
            path: None,
            hub_public,
            known: Mutex::new(Known::default()),
        }
    }

    /// The cache kept at `path` for the hub with this key. A file for another
    /// hub, or a damaged one, is started again.
    pub fn open(path: impl Into<PathBuf>, hub_public: [u8; 32]) -> Self {
        let path = path.into();
        let known = fs::read_to_string(&path)
            .ok()
            .and_then(|t| parse(&t, &hub_public))
            .unwrap_or_default();
        Self {
            path: Some(path),
            hub_public,
            known: Mutex::new(known),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The hub's X-Wing key, only if it is the one the line names.
    pub(crate) fn public(&self, want: &[u8; FINGERPRINT]) -> Option<Vec<u8>> {
        self.lock()
            .public
            .clone()
            .filter(|p| fingerprint(p) == *want)
    }

    pub(crate) fn keep_public(&self, public: &[u8]) {
        let mut k = self.lock();
        k.public = Some(public.to_vec());
        self.save(&k);
    }

    pub(crate) fn resume(&self, link_secret: &[u8; 32]) -> Option<[u8; 32]> {
        let id = id_of(link_secret);
        self.lock()
            .resume
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, r)| *r)
    }

    pub(crate) fn keep_resume(&self, link_secret: &[u8; 32], resume: [u8; 32]) {
        let id = id_of(link_secret);
        let mut k = self.lock();
        k.resume.retain(|(i, _)| *i != id);
        k.resume.insert(0, (id, resume));
        k.resume.truncate(KEPT);
        self.save(&k);
    }

    /// A cache that cannot be written only costs bytes, so errors are dropped.
    fn save(&self, k: &Known) {
        let Some(path) = &self.path else { return };
        let mut t = format!("{MAGIC}\nhub {}\n", hex::encode(&self.hub_public));
        if let Some(p) = &k.public {
            t.push_str(&format!("kem {}\n", hex::encode(p)));
        }
        for (id, r) in &k.resume {
            t.push_str(&format!("resume {} {}\n", hex::encode(id), hex::encode(r)));
        }
        let _ = write_private(path, &t);
    }
}

fn parse(text: &str, hub_public: &[u8; 32]) -> Option<Known> {
    let mut lines = text.lines();
    if lines.next()? != MAGIC {
        return None;
    }
    if lines.next()?.strip_prefix("hub ")? != hex::encode(hub_public) {
        return None;
    }
    let mut k = Known::default();
    for line in lines {
        if let Some(p) = line.strip_prefix("kem ") {
            k.public = Some(hex::decode(p).ok().filter(|p| p.len() == PUBLIC_LEN)?);
        } else {
            let (id, r) = line.strip_prefix("resume ")?.split_once(' ')?;
            k.resume.push((
                hex::decode_array::<32>(id).ok()?,
                hex::decode_array::<32>(r).ok()?,
            ));
        }
    }
    k.resume.truncate(KEPT);
    Some(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_agree_and_every_input_matters() {
        let hub = HubKem::new([5; 32]);
        let (ct, shared) = encapsulate(hub.public()).unwrap();
        assert_eq!(ct.len(), CIPHERTEXT_LEN);
        assert_eq!(hub.decapsulate(&ct), Some(shared));
        let psk = psk_from_kem(&[1; 32], &shared, &ct);
        // Another link secret, another agreement, another ciphertext.
        assert_ne!(psk, psk_from_kem(&[2; 32], &shared, &ct));
        assert_ne!(psk, psk_from_kem(&[1; 32], &[0; 32], &ct));
        let mut other = ct.clone();
        other[0] ^= 1;
        assert_ne!(psk, psk_from_kem(&[1; 32], &shared, &other));
        // A changed ciphertext does not give the hub the same secret.
        assert_ne!(hub.decapsulate(&other), Some(shared));
        assert_ne!(hub.fingerprint(), HubKem::new([6; 32]).fingerprint());
    }

    #[test]
    fn a_resume_secret_follows_the_link_secret_and_the_hub() {
        let hub = HubKem::new([5; 32]);
        assert_eq!(hub.resume_for(&[1; 32]), hub.resume_for(&[1; 32]));
        assert_ne!(hub.resume_for(&[1; 32]), hub.resume_for(&[2; 32]));
        assert_ne!(
            hub.resume_for(&[1; 32]),
            HubKem::new([6; 32]).resume_for(&[1; 32])
        );
    }

    #[test]
    fn only_a_holder_of_a_secret_gets_the_key() {
        let proof = ask_proof(&[1; 32], &[9; 16]);
        assert!(ask_is_from_a_holder(&[[2; 32], [1; 32]], &[9; 16], &proof));
        assert!(!ask_is_from_a_holder(&[[2; 32]], &[9; 16], &proof));
        assert!(!ask_is_from_a_holder(&[[1; 32]], &[8; 16], &proof));
    }

    #[test]
    fn the_cache_survives_a_restart_and_keeps_to_its_hub() {
        let dir = std::env::temp_dir().join(format!("kibiina-pq-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hub.pq");
        let kem = HubKem::new([5; 32]);
        let c = PqCache::open(&path, [7; 32]);
        c.keep_public(kem.public());
        for n in 1..=6u8 {
            c.keep_resume(&[n; 32], [n + 100; 32]);
        }
        let again = PqCache::open(&path, [7; 32]);
        assert_eq!(
            again.public(&kem.fingerprint()).as_deref(),
            Some(kem.public())
        );
        // A line that names another key does not get the one held.
        assert_eq!(again.public(&[0; FINGERPRINT]), None);
        assert_eq!(again.resume(&[6; 32]), Some([106; 32]));
        assert_eq!(again.resume(&[1; 32]), None, "only the newest are kept");
        // Neither secret is written as it is.
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains(&hex::encode(&[6u8; 32])));
        assert_eq!(PqCache::open(&path, [8; 32]).resume(&[6; 32]), None);
        fs::write(&path, "junk").unwrap();
        assert_eq!(PqCache::open(&path, [7; 32]).resume(&[6; 32]), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
