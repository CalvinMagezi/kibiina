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

/// Label for the seed an app release key is made from (ADR-0033).
pub const LABEL_RELEASE_SEED: &str = "circle/v0/app-pq-seed";
/// The ML-DSA context string for app releases. A checkpoint signature can never
/// pass for a release, nor the other way round.
const CONTEXT_RELEASE: &[u8] = b"kibiina/v0/app-release";
/// The ML-DSA context string for a publisher's key change (ADR-0044), so a
/// release can never pass for one.
const CONTEXT_KEY_CHANGE: &[u8] = b"kibiina/v0/app-key-change";

fn seed_from(signing_seed: &[u8; 32]) -> [u8; 32] {
    Sha256Hasher.hash(LABEL_SEED, &[signing_seed])
}

/// The public key for a device's signing seed.
pub fn public_from_signing_seed(signing_seed: &[u8; 32]) -> Vec<u8> {
    public_with(seed_from(signing_seed))
}

fn public_with(seed: [u8; 32]) -> Vec<u8> {
    ml_dsa_65::generate_key_pair(seed)
        .verification_key
        .as_ref()
        .to_vec()
}

fn sign_with(
    seed: [u8; 32],
    context: &[u8],
    message: &[u8],
    entropy: &dyn Entropy,
) -> Option<Vec<u8>> {
    let pair = ml_dsa_65::generate_key_pair(seed);
    let mut hedge = [0u8; 32];
    entropy.fill(&mut hedge);
    let sig = ml_dsa_65::sign(&pair.signing_key, message, context, hedge).ok()?;
    Some(sig.as_ref().to_vec())
}

/// Sign `message`. The hedge (32 random bytes) comes from `entropy`.
pub fn sign(signing_seed: &[u8; 32], message: &[u8], entropy: &dyn Entropy) -> Option<Vec<u8>> {
    sign_with(seed_from(signing_seed), CONTEXT, message, entropy)
}

/// The public key of an app release key (ADR-0033), made from its own seed
/// under its own label, so it is unrelated to any device key.
pub fn release_public(release_seed: &[u8; 32]) -> Vec<u8> {
    public_with(Sha256Hasher.hash(LABEL_RELEASE_SEED, &[release_seed]))
}

/// Sign `message` with an app release key.
pub fn release_sign(
    release_seed: &[u8; 32],
    message: &[u8],
    entropy: &dyn Entropy,
) -> Option<Vec<u8>> {
    let seed = Sha256Hasher.hash(LABEL_RELEASE_SEED, &[release_seed]);
    sign_with(seed, CONTEXT_RELEASE, message, entropy)
}

/// Sign a publisher's key change with the spare key, which the change makes the
/// release key, so it is made from the same label (ADR-0044).
pub fn key_change_sign(
    release_seed: &[u8; 32],
    message: &[u8],
    entropy: &dyn Entropy,
) -> Option<Vec<u8>> {
    let seed = Sha256Hasher.hash(LABEL_RELEASE_SEED, &[release_seed]);
    sign_with(seed, CONTEXT_KEY_CHANGE, message, entropy)
}

/// Check a key change signature (ADR-0044).
pub fn key_change_verify(public: &[u8], message: &[u8], signature: &[u8]) -> bool {
    verify_in(CONTEXT_KEY_CHANGE, public, message, signature)
}

/// Check a checkpoint signature. `false` on any failure, including a wrong length.
pub fn verify(public: &[u8], message: &[u8], signature: &[u8]) -> bool {
    verify_in(CONTEXT, public, message, signature)
}

/// Check an app release signature (ADR-0033).
pub fn release_verify(public: &[u8], message: &[u8], signature: &[u8]) -> bool {
    verify_in(CONTEXT_RELEASE, public, message, signature)
}

fn verify_in(context: &[u8], public: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let (Ok(vk), Ok(sig)) = (
        <[u8; PUBLIC_LEN]>::try_from(public),
        <[u8; SIGNATURE_LEN]>::try_from(signature),
    ) else {
        return false;
    };
    ml_dsa_65::verify(
        &ml_dsa_65::MLDSA65VerificationKey::new(vk),
        message,
        context,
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

    #[test]
    fn a_release_signature_is_not_a_checkpoint_signature() {
        let seed = [4u8; 32];
        let public = release_public(&seed);
        let sig = release_sign(&seed, b"release", &OsEntropy).unwrap();
        assert!(release_verify(&public, b"release", &sig));
        assert!(!release_verify(&public, b"releases", &sig));
        let change = key_change_sign(&seed, b"release", &OsEntropy).unwrap();
        assert!(key_change_verify(&public, b"release", &change));
        assert!(!key_change_verify(&public, b"release", &sig));
        assert!(!release_verify(&public, b"release", &change));
        // Another context never accepts it, and the release key is not the
        // checkpoint key of the same seed.
        assert!(!verify(&public, b"release", &sig));
        assert_ne!(public, public_from_signing_seed(&seed));
        let cp = sign(&seed, b"release", &OsEntropy).unwrap();
        assert!(!release_verify(
            &public_from_signing_seed(&seed),
            b"release",
            &cp
        ));
    }
}
