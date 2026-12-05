//! The key a device uses on the hub road (ADR-0023).
//!
//! A circle records each member's agreement key (ADR-0019). The hub road needs
//! a plain X25519 key, and every agreement key holds one:
//!
//! * suite 1 (`0x01 || pk_X`): the key itself, from the agreement secret as is.
//! * suite 2 (`0x02 || pk_M || pk_X`): the X25519 half of the X-Wing key, whose
//!   secret is the one X-Wing expands from the agreement secret.
//!
//! So a hub, a device and the circle log all name the same key, with no new
//! key material and no new log entry. This file has no extra dependency, so the
//! browser build can use it while only the command carries the channel itself.

use curve25519_dalek::montgomery::MontgomeryPoint;
use kibiina_core::suite::{SUITE_HYBRID, SUITE_X25519};

use crate::hybrid;

/// The public half of an X25519 secret.
pub fn public_of(secret: &[u8; 32]) -> [u8; 32] {
    MontgomeryPoint::mul_base_clamped(*secret).to_bytes()
}

/// The channel secret for a device whose agreement key is in `suite`.
pub fn secret_for_suite(agreement_secret: &[u8; 32], suite: u8) -> Option<[u8; 32]> {
    match suite {
        SUITE_X25519 => Some(*agreement_secret),
        SUITE_HYBRID => Some(hybrid::x25519_secret(agreement_secret)),
        _ => None,
    }
}

/// The channel public key inside an agreement key as the circle log records
/// it. `None` for a suite or a length we do not know.
pub fn public_in_agreement(key: &[u8]) -> Option<[u8; 32]> {
    match (*key.first()?, key.len()) {
        (SUITE_X25519, 33) | (SUITE_HYBRID, 1217) => key[key.len() - 32..].try_into().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SealedBoxes;
    use kibiina_core::crypto::KeyAgreement;

    #[test]
    fn the_channel_key_is_the_one_inside_the_recorded_agreement_key() {
        let sk = [9u8; 32];
        for suite in [SUITE_X25519, SUITE_HYBRID] {
            let recorded = SealedBoxes.agreement_public_in(&sk, suite).unwrap();
            let secret = secret_for_suite(&sk, suite).unwrap();
            assert_eq!(
                public_in_agreement(&recorded),
                Some(public_of(&secret)),
                "suite {suite}"
            );
        }
        assert_eq!(secret_for_suite(&sk, 9), None);
        assert_eq!(public_in_agreement(&[1, 2, 3]), None);
        assert_eq!(public_in_agreement(&[]), None);
    }
}
