//! Suite ids: which family of algorithms a key or a sealed box belongs to.
//!
//! The first byte of every public agreement key on the wire, and of every
//! sealed box, names the suite. Today there is one: [`SUITE_X25519`], the
//! X25519 sealed box. A later suite can add a post-quantum key without
//! changing the entry header again (ADR-0019). A reader that meets a suite
//! it does not know treats the item as unreadable and never guesses.
//!
//! The "v0" inside the domain labels (`circle/v0/...`) names the protocol
//! family. It is not the format version. The format version is the `v` field
//! of the entry header (`FORMAT_VERSION` in [`crate::codec`]).

use crate::error::Error;

/// X25519 key agreement with XSalsa20-Poly1305 sealed boxes (ADR-0006).
pub const SUITE_X25519: u8 = 1;

/// Length of an agreement key on the wire: the suite byte, then the key.
pub const AGREEMENT_WIRE_LEN: usize = 33;

/// Put an X25519 agreement key into its wire form.
pub fn agreement_to_wire(key: &[u8; 32]) -> [u8; AGREEMENT_WIRE_LEN] {
    let mut out = [0u8; AGREEMENT_WIRE_LEN];
    out[0] = SUITE_X25519;
    out[1..].copy_from_slice(key);
    out
}

/// Read an agreement key from its wire form. Unknown suites are refused.
pub fn agreement_from_wire(wire: &[u8; AGREEMENT_WIRE_LEN]) -> Result<[u8; 32], Error> {
    if wire[0] != SUITE_X25519 {
        return Err(Error::UnknownSuite(wire[0]));
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&wire[1..]);
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let k = [7u8; 32];
        let w = agreement_to_wire(&k);
        assert_eq!(w[0], SUITE_X25519);
        assert_eq!(agreement_from_wire(&w).unwrap(), k);
    }

    #[test]
    fn unknown_suite_is_named() {
        let mut w = agreement_to_wire(&[1u8; 32]);
        w[0] = 9;
        assert_eq!(agreement_from_wire(&w), Err(Error::UnknownSuite(9)));
        w[0] = 0;
        assert_eq!(agreement_from_wire(&w), Err(Error::UnknownSuite(0)));
    }
}
