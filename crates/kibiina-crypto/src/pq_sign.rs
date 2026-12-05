//! ML-DSA-65 (FIPS 204) for checkpoints that must outlast Ed25519 (ADR-0019
//! point 3, spec 08). Nothing here is invented: it is the standard scheme on
//! `libcrux-ml-dsa`, with one domain-separating context string.
//!
//! A device does not store a second secret. The ML-DSA key is made from a
//! 32 byte seed that is a labelled hash of the device's signing seed, so
//! restoring the signing seed restores this key too.
//!
//! Sizes: public key 1,952 bytes, signature 3,309 bytes. A checkpoint is
//! written rarely (a week or a month apart), so this is paid rarely.

use kibiina_core::crypto::{Entropy, Hasher};
use libcrux_ml_dsa::ml_dsa_65;

use crate::Sha256Hasher;

/// Public key length in bytes.
pub const PUBLIC_LEN: usize = 1952;
/// Signature length in bytes.
pub const SIGNATURE_LEN: usize = 3309;
/// Suite number of this scheme inside a checkpoint (spec 08).
pub const PQ_SUITE_MLDSA65: u64 = 1;
/// Label for the seed this key is made from.
pub const LABEL_SEED: &str = "circle/v0/checkpoint-pq-seed";
/// The ML-DSA context string, so a signature made here is for nothing else.
const CONTEXT: &[u8] = b"kibiina/v0/checkpoint";

fn seed_from(signing_seed: &[u8; 32]) -> [u8; 32] {
    Sha256Hasher.hash(LABEL_SEED, &[signing_seed])
}

/// The public key for a device's signing seed.
pub fn public_from_signing_seed(signing_seed: &[u8; 32]) -> Vec<u8> {
    ml_dsa_65::generate_key_pair(seed_from(signing_seed))
        .verification_key
        .as_ref()
        .to_vec()
}

/// Sign `message`. The hedge (32 random bytes) comes from `entropy`.
pub fn sign(signing_seed: &[u8; 32], message: &[u8], entropy: &dyn Entropy) -> Option<Vec<u8>> {
    let pair = ml_dsa_65::generate_key_pair(seed_from(signing_seed));
    let mut hedge = [0u8; 32];
    entropy.fill(&mut hedge);
    let sig = ml_dsa_65::sign(&pair.signing_key, message, CONTEXT, hedge).ok()?;
    Some(sig.as_ref().to_vec())
}

/// Check a signature. `false` on any failure, including a wrong length.
pub fn verify(public: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let (Ok(vk), Ok(sig)) = (
        <[u8; PUBLIC_LEN]>::try_from(public),
        <[u8; SIGNATURE_LEN]>::try_from(signature),
    ) else {
        return false;
    };
    ml_dsa_65::verify(
        &ml_dsa_65::MLDSA65VerificationKey::new(vk),
        message,
        CONTEXT,
        &ml_dsa_65::MLDSA65Signature::new(sig),
    )
    .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OsEntropy;

    /// An independent implementation (RustCrypto `ml-dsa`, test only) accepts what
    /// libcrux signs, and the other way round: FIPS 204 with an empty context.
    #[test]
    fn two_implementations_agree() {
        use ml_dsa::{KeyInit, MlDsa65, Signature, Verifier, VerifyingKey};
        let seed = [3u8; 32];
        let pair = ml_dsa_65::generate_key_pair(seed);
        let sig = ml_dsa_65::sign(&pair.signing_key, b"agree", b"", [5u8; 32]).unwrap();
        let vk =
            VerifyingKey::<MlDsa65>::new(&pair.verification_key.as_ref()[..].try_into().unwrap());
        let their_sig =
            Signature::<MlDsa65>::decode(&sig.as_ref()[..].try_into().unwrap()).unwrap();
        assert!(vk.verify(b"agree", &their_sig).is_ok());
        assert!(vk.verify(b"agreed", &their_sig).is_err());
    }

    #[test]
    fn sign_verify_and_tamper() {
        let seed = [9u8; 32];
        let public = public_from_signing_seed(&seed);
        assert_eq!(public.len(), PUBLIC_LEN);
        let sig = sign(&seed, b"statement", &OsEntropy).unwrap();
        assert_eq!(sig.len(), SIGNATURE_LEN);
        assert!(verify(&public, b"statement", &sig));
        assert!(!verify(&public, b"statements", &sig));
        let mut bad = sig.clone();
        bad[100] ^= 1;
        assert!(!verify(&public, b"statement", &bad));
        let other = public_from_signing_seed(&[8u8; 32]);
        assert!(!verify(&other, b"statement", &sig));
        assert!(!verify(&public[1..], b"statement", &sig));
        assert!(!verify(&public, b"statement", &sig[1..]));
        // The same seed always gives the same key.
        assert_eq!(public, public_from_signing_seed(&seed));
    }
}
