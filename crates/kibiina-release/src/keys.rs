//! The publisher's keys (ADR-0033, ADR-0044): the working key that signs
//! releases, a spare that sleeps on 24 paper words, and the signed change that
//! moves every pin from one to the other.
//!
//! ```text
//! keys  = H("keys", ed25519 public key, ml-dsa public key)
//! pin   = H("pin", keys of the working key, keys of the spare)
//! change = [ "kibiina-app-newkey/1", body bytes, ed25519 signature,
//!            1 (ML-DSA-65), ml-dsa signature ]
//! body  = [ [ [app, last good version] ... sorted by app ],
//!           keys of the key being replaced,
//!           ed25519 public key, ml-dsa public key,   (the spare, now working)
//!           keys of the next spare ]
//! ```
//!
//! A pin already names the spare, so only the holder of the spare can move it,
//! and the change needs nothing but the pin to be checked. Nothing here reads a
//! file or a clock.

use std::collections::BTreeSet;

use kibiina_backup::words;
use kibiina_core::cbor::{Dec, Enc};
use kibiina_core::crypto::{Entropy, Signer, Verifier};
use kibiina_core::error::Error;
use kibiina_core::ids::DeviceId;
use kibiina_crypto::{Ed25519Signer, Ed25519Verifier, pq_sign};

use crate::release::{Manifest, SignedRelease};
use crate::{bad, check_app_name, h};

const MAGIC: &str = "kibiina-app-newkey/1";
/// Most apps one change can name.
pub const MAX_CHANGE_APPS: usize = 64;
/// Most changes a carried file or a key file holds, and most followed in a row.
pub const MAX_CHANGES: usize = 16;
const MAX_BODY: usize = 8 << 10;
/// Most bytes of one encoded change.
pub const MAX_CHANGE_BYTES: usize = MAX_BODY + 4096;

/// The two public keys of one publisher seed, as one hash.
fn keys_hash(ed: &[u8; 32], pq: &[u8]) -> [u8; 32] {
    h(&[b"keys", ed, pq])
}

fn pin_of(keys: &[u8; 32], spare: &[u8; 32]) -> [u8; 32] {
    h(&[b"pin", keys, spare])
}

fn ed_of(seed: &[u8; 32]) -> Ed25519Signer {
    Ed25519Signer::from_seed(h(&[b"ed-seed", seed]))
}

/// Who signed a release: the two public keys and the spare the release names.
/// Their hash is the **pin** a device keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub ed: [u8; 32],
    pub pq: Vec<u8>,
    /// Keys hash of the spare.
    pub spare: [u8; 32],
}

impl Identity {
    pub fn keys_hash(&self) -> [u8; 32] {
        keys_hash(&self.ed, &self.pq)
    }

    /// All 256 bits of a hash over the keys and the spare, so a pin holds
    /// against a quantum search too (spec 08 does the same for checkpoints).
    pub fn fingerprint(&self) -> [u8; 32] {
        pin_of(&self.keys_hash(), &self.spare)
    }
}

/// The spare key: 32 bytes that live on paper as 24 words and sign nothing
/// until the publisher changes keys.
pub struct SpareKey {
    seed: [u8; 32],
}

impl SpareKey {
    pub fn generate(entropy: &dyn Entropy) -> Self {
        let mut seed = [0u8; 32];
        entropy.fill(&mut seed);
        Self { seed }
    }

    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self { seed }
    }

    /// The last byte of the 33 the words hold. It catches a wrong word 255
    /// times in 256, and it is our own label, so these words are no other
    /// tool's wallet phrase.
    fn check_byte(seed: &[u8; 32]) -> u8 {
        h(&[b"spare-words", seed])[0]
    }

    pub fn words(&self) -> Vec<&'static str> {
        let mut bytes = [0u8; words::KEY_BYTES];
        bytes[..32].copy_from_slice(&self.seed);
        bytes[32] = Self::check_byte(&self.seed);
        words::encode_key(&bytes)
    }

    pub fn from_words(text: &str) -> Result<Self, String> {
        let bytes = words::decode_key(text).map_err(|e| e.to_string())?;
        let mut seed = [0u8; 32];
        seed.copy_from_slice(&bytes[..32]);
        if bytes[32] != Self::check_byte(&seed) {
            return Err(
                "the words are all real words but do not fit together: one is wrong or out of order"
                    .into(),
            );
        }
        Ok(Self { seed })
    }

    pub fn keys_hash(&self) -> [u8; 32] {
        keys_hash(&ed_of(&self.seed).device_id().0, &self.public_pq())
    }

    fn public_pq(&self) -> Vec<u8> {
        pq_sign::release_public(&self.seed)
    }
}

/// The publisher's working secret: 32 bytes kept offline (ADR-0033), the keys
/// hash of the spare, and the key changes so far. It is not a device key.
pub struct ReleaseKey {
    seed: [u8; 32],
    spare: [u8; 32],
    changes: Vec<KeyChange>,
}

impl ReleaseKey {
    /// A new key and its spare. The spare is returned so its words can be
    /// written down. Nothing else keeps it.
    pub fn generate(entropy: &dyn Entropy) -> (Self, SpareKey) {
        let mut seed = [0u8; 32];
        entropy.fill(&mut seed);
        let spare = SpareKey::generate(entropy);
        (Self::new(seed, spare.keys_hash(), Vec::new()), spare)
    }

    /// The key after a change: the spare becomes the working key.
    pub fn from_spare(spare: &SpareKey, next: [u8; 32], changes: Vec<KeyChange>) -> Self {
        Self::new(spare.seed, next, changes)
    }

    pub fn new(seed: [u8; 32], spare: [u8; 32], changes: Vec<KeyChange>) -> Self {
        Self {
            seed,
            spare,
            changes,
        }
    }

    pub fn seed(&self) -> &[u8; 32] {
        &self.seed
    }

    pub fn spare(&self) -> &[u8; 32] {
        &self.spare
    }

    /// The changes that led to this key, oldest first. `pack` carries them.
    pub fn changes(&self) -> &[KeyChange] {
        &self.changes
    }

    pub fn identity(&self) -> Identity {
        Identity {
            ed: ed_of(&self.seed).device_id().0,
            pq: pq_sign::release_public(&self.seed),
            spare: self.spare,
        }
    }

    /// Sign a manifest with both keys. `None` only if the library cannot sign.
    /// The manifest's spare must be this key's.
    pub fn sign(&self, manifest: &Manifest, entropy: &dyn Entropy) -> Option<SignedRelease> {
        if manifest.spare != self.spare {
            return None;
        }
        let manifest_bytes = manifest.encode();
        let ed = ed_of(&self.seed);
        let ed_pub = ed.device_id().0;
        let ed_sig = ed.sign(&SignedRelease::ed_message(&manifest_bytes));
        let pq_sig = pq_sign::release_sign(
            &self.seed,
            &SignedRelease::pq_message(&manifest_bytes, &ed_pub),
            entropy,
        )?;
        Some(SignedRelease {
            manifest_bytes,
            ed_pub,
            ed_sig,
            pq_pub: pq_sign::release_public(&self.seed),
            pq_sig,
        })
    }
}

/// A signed change of key, read but not yet checked (see [`KeyChange::verify`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyChange {
    /// For each app it speaks for, the highest version that still counts.
    pub apps: Vec<(String, u64)>,
    /// Keys hash of the key being replaced.
    pub old_keys: [u8; 32],
    /// The new working key, which was the spare.
    pub ed: [u8; 32],
    pub pq: Vec<u8>,
    /// Keys hash of the next spare.
    pub spare: [u8; 32],
    ed_sig: Vec<u8>,
    pq_sig: Vec<u8>,
}

fn encode_body(
    apps: &[(String, u64)],
    old_keys: &[u8; 32],
    ed: &[u8; 32],
    pq: &[u8],
    spare: &[u8; 32],
) -> Vec<u8> {
    let mut e = Enc::new();
    e.array(5).array(apps.len() as u64);
    for (app, last_good) in apps {
        e.array(2).text(app).uint(*last_good);
    }
    e.bytes(old_keys).bytes(ed).bytes(pq).bytes(spare);
    e.finish()
}

fn ed_message(body: &[u8]) -> [u8; 32] {
    h(&[b"ed-newkey", body])
}

fn pq_message(body: &[u8]) -> [u8; 32] {
    h(&[b"pq-newkey", body, &pq_sign::PQ_SUITE_MLDSA65.to_be_bytes()])
}

impl KeyChange {
    /// Say that `spare` is the working key from now on. `old_keys` is the keys
    /// hash of the key it replaces and `next` the spare after this one.
    pub fn sign(
        spare: &SpareKey,
        old_keys: [u8; 32],
        next: [u8; 32],
        apps: &[(String, u64)],
        entropy: &dyn Entropy,
    ) -> Result<Self, Error> {
        let mut apps = apps.to_vec();
        apps.sort();
        check_apps(&apps)?;
        let ed = ed_of(&spare.seed);
        let ed_pub = ed.device_id().0;
        let pq = spare.public_pq();
        let body = encode_body(&apps, &old_keys, &ed_pub, &pq, &next);
        let ed_sig = ed.sign(&ed_message(&body));
        let pq_sig = pq_sign::key_change_sign(&spare.seed, &pq_message(&body), entropy)
            .ok_or(bad("the post-quantum signature could not be made"))?;
        Ok(Self {
            apps,
            old_keys,
            ed: ed_pub,
            pq,
            spare: next,
            ed_sig,
            pq_sig,
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let body = encode_body(&self.apps, &self.old_keys, &self.ed, &self.pq, &self.spare);
        let mut e = Enc::new();
        e.array(5)
            .text(MAGIC)
            .bytes(&body)
            .bytes(&self.ed_sig)
            .uint(pq_sign::PQ_SUITE_MLDSA65)
            .bytes(&self.pq_sig);
        e.finish()
    }

    /// Is this the start of an encoded change (and not of an app file)?
    pub fn looks_like(bytes: &[u8]) -> bool {
        let mut d = Dec::new(bytes);
        d.array().ok() == Some(5) && d.text(32).ok() == Some(MAGIC)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_CHANGE_BYTES {
            return Err(bad("the key change is too big"));
        }
        let mut d = Dec::new(bytes);
        if d.array()? != 5 || d.text(32)? != MAGIC {
            return Err(bad("not a key change this version reads"));
        }
        let body = d.bytes(MAX_BODY)?;
        let ed_sig = d.bytes_exact::<64>()?.to_vec();
        if d.uint()? != pq_sign::PQ_SUITE_MLDSA65 {
            return Err(Error::UnknownSuite(0));
        }
        let pq_sig = d.bytes_exact::<{ pq_sign::SIGNATURE_LEN }>()?.to_vec();
        d.end()?;

        let mut b = Dec::new(body);
        if b.array()? != 5 {
            return Err(bad("a key change says five things"));
        }
        let n = b.array()?;
        if n == 0 || n > MAX_CHANGE_APPS as u64 {
            return Err(bad("a key change names between 1 and 64 apps"));
        }
        let mut apps = Vec::with_capacity(n as usize);
        for _ in 0..n {
            if b.array()? != 2 {
                return Err(bad("an app line is two items"));
            }
            let app = b.text(48)?.to_string();
            apps.push((app, b.uint()?));
        }
        let old_keys = b.bytes_exact::<32>()?;
        let ed = b.bytes_exact::<32>()?;
        let pq = b.bytes_exact::<{ pq_sign::PUBLIC_LEN }>()?.to_vec();
        let spare = b.bytes_exact::<32>()?;
        b.end()?;
        check_apps(&apps)?;
        let out = Self {
            apps,
            old_keys,
            ed,
            pq,
            spare,
            ed_sig,
            pq_sig,
        };
        if out.encode() != bytes {
            return Err(bad("the key change is not in its one exact form"));
        }
        Ok(out)
    }

    /// Both signatures of the new working key. What makes it *allowed* to move
    /// a pin is that the pin already names it: see [`follow`].
    pub fn verify(&self) -> bool {
        let body = encode_body(&self.apps, &self.old_keys, &self.ed, &self.pq, &self.spare);
        Ed25519Verifier.verify(&DeviceId(self.ed), &ed_message(&body), &self.ed_sig)
            && pq_sign::key_change_verify(&self.pq, &pq_message(&body), &self.pq_sig)
    }

    /// The pin this change moves a device from.
    pub fn from_pin(&self) -> [u8; 32] {
        pin_of(&self.old_keys, &keys_hash(&self.ed, &self.pq))
    }

    /// The pin it moves the device to.
    pub fn to_pin(&self) -> [u8; 32] {
        pin_of(&keys_hash(&self.ed, &self.pq), &self.spare)
    }

    pub fn last_good(&self, app: &str) -> Option<u64> {
        self.apps.iter().find(|(a, _)| a == app).map(|(_, v)| *v)
    }
}

fn check_apps(apps: &[(String, u64)]) -> Result<(), Error> {
    if apps.is_empty() || apps.len() > MAX_CHANGE_APPS {
        return Err(bad("a key change names between 1 and 64 apps"));
    }
    for (app, _) in apps {
        check_app_name(app).map_err(bad)?;
    }
    if apps.windows(2).any(|w| w[0].0 >= w[1].0) {
        return Err(bad("apps are not sorted and distinct"));
    }
    Ok(())
}

/// Where a chain of changes leads from one pin, for one app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    pub pin: [u8; 32],
    /// Each pin left behind, with the highest version that still counts for it.
    pub steps: Vec<([u8; 32], u64)>,
    /// Two different changes from one pin: the spare signed twice. Neither is
    /// taken.
    pub forked: bool,
}

/// Apply every change that leads on from `start`, in order, whatever order
/// they arrived in. A pin once left is never taken again. Only changes that
/// name `app` count, and only with both signatures good.
pub fn follow(start: [u8; 32], app: &str, changes: &[KeyChange]) -> Followed {
    let mut out = Followed {
        pin: start,
        steps: Vec::new(),
        forked: false,
    };
    let mut left = BTreeSet::new();
    while out.steps.len() < MAX_CHANGES {
        left.insert(out.pin);
        // The cheap check (does it start here) before the costly one.
        let next: Vec<(&KeyChange, u64)> = changes
            .iter()
            .filter(|c| c.from_pin() == out.pin)
            .filter_map(|c| c.last_good(app).map(|v| (c, v)))
            .filter(|(c, _)| !left.contains(&c.to_pin()) && c.verify())
            .collect();
        let Some(to) = next.first().map(|(c, _)| c.to_pin()) else {
            break;
        };
        if next.iter().any(|(c, _)| c.to_pin() != to) {
            out.forked = true;
            break;
        }
        let last_good = next.iter().map(|(_, v)| *v).min().unwrap_or(0);
        out.steps.push((out.pin, last_good));
        out.pin = to;
    }
    out
}
