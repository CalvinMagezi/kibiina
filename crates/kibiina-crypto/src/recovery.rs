//! From recovery words to recovery keys (spec 06).
//!
//! The 88 bits of the phrase go through Argon2id, which makes every guess cost
//! memory and time, then HKDF to split the result into the two keys of the
//! recovery member: an Ed25519 signing key and an X25519 agreement key. The
//! words are the only input. Nothing here is stored.

use argon2::{Algorithm, Argon2, Params, Version};
use hkdf::Hkdf;
use kibiina_backup::words::{self, PHRASE_BYTES};
use sha2::Sha256;

/// Domain label for the derivation (spec 01).
pub const LABEL_RECOVERY_KEYS: &str = "circle/v0/recovery-keys";

/// Argon2id settings. Memory in KiB, passes, lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Argon {
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

/// What a real circle uses: 64 MiB, three passes, one lane. About a second on a
/// laptop. Chosen above the 19 MiB floor in the OWASP guidance because the words
/// are the only protection if a store's ciphertext is read; to be measured on the
/// oldest phone (docs/measurements.md) and lowered only with a written reason.
pub const PRODUCTION: Argon = Argon {
    m_kib: 64 * 1024,
    t: 3,
    p: 1,
};

/// A light setting for tests that must run many derivations. Never for a real circle.
pub const TEST_ONLY_WEAK: Argon = Argon {
    m_kib: 64,
    t: 1,
    p: 1,
};

/// The two keys of the recovery member.
#[derive(Clone, PartialEq, Eq)]
pub struct RecoveryKeys {
    pub signing_seed: [u8; 32],
    pub agreement_secret: [u8; 32],
}

impl core::fmt::Debug for RecoveryKeys {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("RecoveryKeys(..)")
    }
}

/// Turn a phrase into keys. The same phrase and settings always give the same keys.
pub fn derive(entropy: &[u8; PHRASE_BYTES], settings: Argon) -> RecoveryKeys {
    let phrase = words::canonical(entropy);
    let params = Params::new(settings.m_kib, settings.t, settings.p, Some(32))
        .expect("the settings are valid");
    let mut master = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(
            phrase.as_bytes(),
            LABEL_RECOVERY_KEYS.as_bytes(),
            &mut master,
        )
        .expect("the output length is valid");
    let hk = Hkdf::<Sha256>::new(None, &master);
    let mut keys = RecoveryKeys {
        signing_seed: [0; 32],
        agreement_secret: [0; 32],
    };
    hk.expand(b"circle/v0/recovery-keys/sign", &mut keys.signing_seed)
        .expect("32 bytes is a valid length");
    hk.expand(b"circle/v0/recovery-keys/agree", &mut keys.agreement_secret)
        .expect("32 bytes is a valid length");
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_and_the_two_keys_differ() {
        let e = [9u8; 11];
        let a = derive(&e, TEST_ONLY_WEAK);
        assert_eq!(a, derive(&e, TEST_ONLY_WEAK));
        assert_ne!(a.signing_seed, a.agreement_secret);
        assert_ne!(a, derive(&[8u8; 11], TEST_ONLY_WEAK));
        assert_ne!(
            a,
            derive(
                &e,
                Argon {
                    t: 2,
                    ..TEST_ONLY_WEAK
                }
            ),
            "settings change the keys"
        );
    }

    #[test]
    fn production_settings_cost_what_we_say() {
        let started = std::time::Instant::now();
        let k = derive(&[1u8; 11], PRODUCTION);
        let took = started.elapsed();
        println!("recovery derivation at 64 MiB, 3 passes: {took:?}");
        assert_ne!(k.signing_seed, [0u8; 32]);
        // The first run on a slow machine may take seconds; a minute means the setting is wrong.
        assert!(took.as_secs() < 60);
    }
}
