//! The cryptography behind `kibiina-core`'s traits. ADR-0006 lists the crates.
//!
//! Nothing here is invented. Each type wraps one standard construction from an
//! audited crate and adds only framing, which is written down in spec 01:
//!
//! * Hash: SHA-256 over `len(label) || label || (len(part) || part)*`, where
//!   `len(label)` is one byte and `len(part)` is four bytes, big endian. A
//!   value made for one label or one split of parts never equals another.
//! * Signatures: Ed25519, checked with the strict verifier.
//! * Sealing: XChaCha20-Poly1305 with a 24-byte nonce.

#[cfg(feature = "channel")]
pub mod channel;
pub mod hubkey;
pub mod hybrid;
pub mod mac;
pub mod passlock;
#[cfg(feature = "mldsa")]
pub mod pq_sign;
pub mod recovery;

use chacha20poly1305::aead::{Aead as _, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use ed25519_dalek::{Signature, SigningKey, VerifyingKey};
use kibiina_core::crypto::{Aead, Entropy, Hasher, KeyAgreement, Signer, Verifier};
use kibiina_core::ids::DeviceId;
use kibiina_core::suite::{SUITE_HYBRID, SUITE_X25519};
use sha2::{Digest, Sha256};

/// Plain SHA-256, with no domain label. Only for formats that others define,
/// such as the hash of a script in a web page's policy. Everything of our own
/// uses [`Sha256Hasher`].
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// SHA-256 with domain labels.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sha256Hasher;

impl Hasher for Sha256Hasher {
    fn hash(&self, domain: &str, parts: &[&[u8]]) -> [u8; 32] {
        assert!(domain.len() < 256, "domain label is at most 255 bytes");
        let mut h = Sha256::new();
        h.update([domain.len() as u8]);
        h.update(domain.as_bytes());
        for p in parts {
            h.update((p.len() as u32).to_be_bytes());
            h.update(p);
        }
        h.finalize().into()
    }
}

/// An Ed25519 device key. The seed is 32 bytes drawn from [`Entropy`] on the
/// device that will hold it. It is never exported (spec 01, rule 2).
pub struct Ed25519Signer {
    key: SigningKey,
}

impl Ed25519Signer {
    /// Make a new key from the platform's secure random source.
    pub fn generate(entropy: &dyn Entropy) -> Self {
        let mut seed = [0u8; 32];
        entropy.fill(&mut seed);
        Self::from_seed(seed)
    }

    /// Rebuild a key held in the device's key store.
    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self {
            key: SigningKey::from_bytes(&seed),
        }
    }
}

impl Signer for Ed25519Signer {
    fn device_id(&self) -> DeviceId {
        DeviceId(self.key.verifying_key().to_bytes())
    }

    fn sign(&self, message: &[u8]) -> Vec<u8> {
        use ed25519_dalek::Signer as _;
        self.key.sign(message).to_bytes().to_vec()
    }
}

/// Checks Ed25519 signatures. Rejects malleable and small-order cases.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ed25519Verifier;

impl Verifier for Ed25519Verifier {
    fn verify(&self, who: &DeviceId, message: &[u8], signature: &[u8]) -> bool {
        let Ok(key) = VerifyingKey::from_bytes(&who.0) else {
            return false;
        };
        let Ok(sig) = Signature::from_slice(signature) else {
            return false;
        };
        key.verify_strict(message, &sig).is_ok()
    }
}

/// XChaCha20-Poly1305. The 24-byte nonce is large enough to draw at random.
#[derive(Debug, Clone, Copy, Default)]
pub struct XChaChaAead;

impl Aead for XChaChaAead {
    fn seal(&self, key: &[u8; 32], nonce: &[u8; 24], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        XChaCha20Poly1305::new(key.into())
            .encrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .expect("encryption of an in-memory buffer cannot fail")
    }

    fn open(
        &self,
        key: &[u8; 32],
        nonce: &[u8; 24],
        aad: &[u8],
        ciphertext: &[u8],
    ) -> Option<Vec<u8>> {
        XChaCha20Poly1305::new(key.into())
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: ciphertext,
                    aad,
                },
            )
            .ok()
    }
}

/// Sealed boxes with the libsodium `crypto_box_seal` construction: an ephemeral
/// X25519 key, XSalsa20-Poly1305, and a nonce derived from both public keys.
/// Used to hand epoch keys to members.
#[derive(Debug, Clone, Copy, Default)]
pub struct SealedBoxes;

/// Lets a `crypto_box` call draw from our injected [`Entropy`].
struct EntropyRng<'a>(&'a dyn Entropy);

impl rand_core::RngCore for EntropyRng<'_> {
    fn next_u32(&mut self) -> u32 {
        let mut b = [0u8; 4];
        self.0.fill(&mut b);
        u32::from_le_bytes(b)
    }
    fn next_u64(&mut self) -> u64 {
        let mut b = [0u8; 8];
        self.0.fill(&mut b);
        u64::from_le_bytes(b)
    }
    fn fill_bytes(&mut self, dest: &mut [u8]) {
        self.0.fill(dest);
    }
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        self.0.fill(dest);
        Ok(())
    }
}

// The injected source must be a secure one wherever real keys are involved.
// Tests inject seeded bytes on purpose; production passes `OsEntropy`.
impl rand_core::CryptoRng for EntropyRng<'_> {}

impl KeyAgreement for SealedBoxes {
    fn agreement_public(&self, secret: &[u8; 32]) -> Vec<u8> {
        hybrid::public_from_secret(secret)
    }

    fn agreement_public_in(&self, secret: &[u8; 32], suite: u8) -> Option<Vec<u8>> {
        match suite {
            SUITE_X25519 => {
                let mut out = vec![SUITE_X25519];
                out.extend_from_slice(crypto_box::SecretKey::from(*secret).public_key().as_bytes());
                Some(out)
            }
            SUITE_HYBRID => Some(hybrid::public_from_secret(secret)),
            _ => None,
        }
    }

    fn seal_to(
        &self,
        recipient: &[u8],
        plaintext: &[u8],
        entropy: &dyn Entropy,
    ) -> Option<Vec<u8>> {
        match *recipient.first()? {
            SUITE_X25519 => {
                let key: [u8; 32] = recipient[1..].try_into().ok()?;
                // The first byte names the suite (ADR-0019).
                let boxed = crypto_box::PublicKey::from(key)
                    .seal(&mut EntropyRng(entropy), plaintext)
                    .expect("sealing an in-memory buffer cannot fail");
                let mut out = Vec::with_capacity(1 + boxed.len());
                out.push(SUITE_X25519);
                out.extend_from_slice(&boxed);
                Some(out)
            }
            SUITE_HYBRID => hybrid::seal_to(recipient, plaintext, entropy),
            _ => None,
        }
    }

    fn open_sealed(&self, secret: &[u8; 32], sealed: &[u8]) -> Option<Vec<u8>> {
        match *sealed.first()? {
            SUITE_X25519 => crypto_box::SecretKey::from(*secret)
                .unseal(&sealed[1..])
                .ok(),
            SUITE_HYBRID => hybrid::open_sealed(secret, sealed),
            _ => None,
        }
    }
}

/// The operating system's secure random source.
#[derive(Debug, Clone, Copy, Default)]
pub struct OsEntropy;

impl Entropy for OsEntropy {
    fn fill(&self, buf: &mut [u8]) {
        getrandom::getrandom(buf).expect("the operating system has a random source");
    }
}

/// Everything a replica needs, in one place.
#[derive(Debug, Clone, Copy, Default)]
pub struct Suite {
    pub hasher: Sha256Hasher,
    pub verifier: Ed25519Verifier,
    pub aead: XChaChaAead,
    pub boxes: SealedBoxes,
}

impl Suite {
    /// The view the core's checks want.
    pub fn crypto(&self) -> kibiina_core::log::Crypto<'_> {
        kibiina_core::log::Crypto {
            hasher: &self.hasher,
            verifier: &self.verifier,
            aead: &self.aead,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_known_answer() {
        // Computed independently with Python's hashlib (see conformance/check_vectors.py).
        let h = Sha256Hasher.hash("circle/v0/entry-id", &[b"abc"]);
        let mut manual = Sha256::new();
        manual.update([18u8]);
        manual.update(b"circle/v0/entry-id");
        manual.update(3u32.to_be_bytes());
        manual.update(b"abc");
        assert_eq!(h, <[u8; 32]>::from(manual.finalize()));
    }

    #[test]
    fn labels_and_splits_never_collide() {
        let a = Sha256Hasher.hash("circle/v0/entry-id", &[b"ab", b"c"]);
        let b = Sha256Hasher.hash("circle/v0/entry-id", &[b"a", b"bc"]);
        let c = Sha256Hasher.hash("circle/v0/header-sig", &[b"ab", b"c"]);
        assert!(a != b && a != c);
    }

    #[test]
    fn sign_and_verify_reject_other_keys_and_messages() {
        let s1 = Ed25519Signer::from_seed([1; 32]);
        let s2 = Ed25519Signer::from_seed([2; 32]);
        let sig = s1.sign(b"hello");
        assert!(Ed25519Verifier.verify(&s1.device_id(), b"hello", &sig));
        assert!(!Ed25519Verifier.verify(&s2.device_id(), b"hello", &sig));
        assert!(!Ed25519Verifier.verify(&s1.device_id(), b"hullo", &sig));
        assert!(!Ed25519Verifier.verify(&s1.device_id(), b"hello", &sig[..63]));
    }

    #[test]
    fn aead_round_trip_and_tamper() {
        let key = [7u8; 32];
        let nonce = [9u8; 24];
        let ct = XChaChaAead.seal(&key, &nonce, b"header", b"payload");
        assert_eq!(
            XChaChaAead.open(&key, &nonce, b"header", &ct).unwrap(),
            b"payload"
        );
        assert!(XChaChaAead.open(&key, &nonce, b"other", &ct).is_none());
        let mut bad = ct.clone();
        bad[0] ^= 1;
        assert!(XChaChaAead.open(&key, &nonce, b"header", &bad).is_none());
        assert!(XChaChaAead.open(&[8; 32], &nonce, b"header", &ct).is_none());
    }

    #[test]
    fn sealed_box_opens_only_for_its_recipient() {
        let (a, b) = ([5u8; 32], [6u8; 32]);
        let pa = SealedBoxes
            .agreement_public_in(&a, kibiina_core::suite::SUITE_X25519)
            .unwrap();
        let sealed = SealedBoxes.seal_to(&pa, b"epoch key", &OsEntropy).unwrap();
        assert_eq!(SealedBoxes.open_sealed(&a, &sealed).unwrap(), b"epoch key");
        assert!(SealedBoxes.open_sealed(&b, &sealed).is_none());
        let mut bad = sealed.clone();
        bad[40] ^= 1;
        assert!(SealedBoxes.open_sealed(&a, &bad).is_none());
        // Two boxes of the same text differ: the ephemeral key is fresh.
        assert_ne!(
            sealed,
            SealedBoxes.seal_to(&pa, b"epoch key", &OsEntropy).unwrap()
        );
        // The suite byte leads, and an unknown suite never opens.
        assert_eq!(sealed[0], kibiina_core::suite::SUITE_X25519);
        let mut other = sealed.clone();
        other[0] = 9;
        assert!(SealedBoxes.open_sealed(&a, &other).is_none());
        assert!(SealedBoxes.open_sealed(&a, &[]).is_none());
    }

    #[test]
    fn os_entropy_fills_and_differs() {
        let (mut a, mut b) = ([0u8; 24], [0u8; 24]);
        OsEntropy.fill(&mut a);
        OsEntropy.fill(&mut b);
        assert!(a != b);
    }
}
