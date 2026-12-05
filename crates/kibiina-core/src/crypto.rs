//! What the core needs from the outside world. No implementation lives here.
//!
//! The spike (ADR-0003) picks the libraries. Whatever it picks must satisfy
//! these traits and must reproduce the test vectors in `conformance/vectors`.
//! Domain separation labels are listed in `spec/01-keys-and-identity.md`.

use crate::ids::DeviceId;

/// Hash with a domain label, so a hash made for one purpose can never be
/// replayed for another. The result is 32 bytes.
pub trait Hasher {
    fn hash(&self, domain: &str, parts: &[&[u8]]) -> [u8; 32];
}

/// Signs as one device. The secret never leaves the implementation.
pub trait Signer {
    fn device_id(&self) -> DeviceId;
    fn sign(&self, message: &[u8]) -> Vec<u8>;
}

/// Checks a signature against a device's public key.
pub trait Verifier {
    fn verify(&self, who: &DeviceId, message: &[u8], signature: &[u8]) -> bool;
}

/// Authenticated encryption with a 32-byte key and a 24-byte nonce.
/// `open` returns `None` on any failure and never says why.
pub trait Aead {
    fn seal(&self, key: &[u8; 32], nonce: &[u8; 24], aad: &[u8], plaintext: &[u8]) -> Vec<u8>;
    fn open(
        &self,
        key: &[u8; 32],
        nonce: &[u8; 24],
        aad: &[u8],
        ciphertext: &[u8],
    ) -> Option<Vec<u8>>;
}

/// Sealed boxes: encrypt to a member's agreement key so only that member can
/// open it. Used to hand epoch keys to members (spec 01, rule 3). The sender
/// is not authenticated by the box; the signed control entry that carries it is.
pub trait KeyAgreement {
    /// The public half of a 32-byte agreement secret, in the newest suite,
    /// with the suite byte first (ADR-0019).
    fn agreement_public(&self, secret: &[u8; 32]) -> Vec<u8>;
    /// The same secret's public key in a named suite. `None` for an unknown one.
    fn agreement_public_in(&self, secret: &[u8; 32], suite: u8) -> Option<Vec<u8>>;
    /// Seal `plaintext` to `recipient`'s public key, in the suite its first
    /// byte names. Draws what it needs from `entropy`. `None` if the key names
    /// an unknown suite or is not a valid key of that suite.
    fn seal_to(&self, recipient: &[u8], plaintext: &[u8], entropy: &dyn Entropy)
    -> Option<Vec<u8>>;
    /// Open a box with the recipient's secret, in the suite its first byte
    /// names. `None` on any failure, including an unknown suite.
    fn open_sealed(&self, secret: &[u8; 32], sealed: &[u8]) -> Option<Vec<u8>>;
}

/// Wall clock in milliseconds. Injected so tests and the simulator control time.
pub trait Clock {
    fn now_ms(&self) -> u64;
}

/// Source of random bytes. Injected for the same reason.
pub trait Entropy {
    fn fill(&self, buf: &mut [u8]);
}
