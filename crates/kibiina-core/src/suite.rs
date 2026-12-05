//! Suite ids: which family of algorithms a key or a sealed box belongs to.
//!
//! The first byte of every public agreement key on the wire, and of every
//! sealed box, names the suite (ADR-0019). A reader that meets a suite it does
//! not know treats the item as unreadable and never guesses. A circle can hold
//! members of both suites, because each box is sealed under the suite of the
//! member it is for.
//!
//! The "v0" inside the domain labels (`circle/v0/...`) names the protocol
//! family. It is not the format version. The format version is the `v` field
//! of the entry header (`FORMAT_VERSION` in [`crate::codec`]).
//!
//! This crate only knows the suite numbers and the lengths. The cryptography
//! lives in `kibiina-crypto` (ADR-0006).

use crate::error::Error;

/// X25519 sealed box (libsodium `crypto_box_seal`). Kept so a device can still
/// read and write it, and so the suite byte is exercised by two suites.
pub const SUITE_X25519: u8 = 1;

/// X-Wing: X25519 and ML-KEM-768 together (ADR-0019 point 2). Breaking one is
/// not enough. New devices use this suite.
pub const SUITE_HYBRID: u8 = 2;

/// A public agreement key as it travels: the suite byte, then the key bytes of
/// that suite. Suite 1: 33 bytes. Suite 2: 1,217 bytes (the ML-KEM-768 key,
/// 1,184 bytes, then the X25519 key, 32 bytes).
pub type AgreementPublic = Vec<u8>;

/// Longest agreement key on the wire.
pub const MAX_AGREEMENT_LEN: usize = 1 + 1184 + 32;

/// How long a public key of `suite` is, suite byte included.
pub fn public_len(suite: u8) -> Result<usize, Error> {
    match suite {
        SUITE_X25519 => Ok(33),
        SUITE_HYBRID => Ok(MAX_AGREEMENT_LEN),
        other => Err(Error::UnknownSuite(other)),
    }
}

/// Check that `key` names a known suite and has that suite's length. This does
/// not check the key itself: a key can have the right shape and still be junk,
/// which sealing to it will notice.
pub fn check_public(key: &[u8]) -> Result<(), Error> {
    let first = *key
        .first()
        .ok_or(Error::BadEncoding("empty agreement key"))?;
    if key.len() != public_len(first)? {
        return Err(Error::BadEncoding("agreement key has the wrong length"));
    }
    Ok(())
}

/// The suite named by the first byte of a key or a sealed box.
pub fn suite_of(bytes: &[u8]) -> Option<u8> {
    bytes.first().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_suites_and_lengths() {
        assert_eq!(
            check_public(&[&[SUITE_X25519][..], &[7u8; 32]].concat()),
            Ok(())
        );
        assert_eq!(
            check_public(&[&[SUITE_HYBRID][..], &[7u8; 1216]].concat()),
            Ok(())
        );
    }

    #[test]
    fn unknown_suite_and_wrong_length_are_named() {
        let mut k = vec![9u8];
        k.extend_from_slice(&[1u8; 32]);
        assert_eq!(check_public(&k), Err(Error::UnknownSuite(9)));
        k[0] = SUITE_X25519;
        k.pop();
        assert!(matches!(check_public(&k), Err(Error::BadEncoding(_))));
        assert!(matches!(check_public(&[]), Err(Error::BadEncoding(_))));
        let short = [&[SUITE_HYBRID][..], &[1u8; 32]].concat();
        assert!(matches!(check_public(&short), Err(Error::BadEncoding(_))));
    }
}
