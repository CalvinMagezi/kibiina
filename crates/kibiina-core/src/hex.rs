//! Lowercase hex without dependencies. Used for ids in logs and file names.

use crate::error::Error;

const DIGITS: &[u8; 16] = b"0123456789abcdef";

/// Encode bytes as lowercase hex.
pub fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(DIGITS[usize::from(b >> 4)] as char);
        out.push(DIGITS[usize::from(b & 0x0f)] as char);
    }
    out
}

fn nibble(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    }
}

/// Decode exactly `N` bytes from lowercase hex. Uppercase is rejected on
/// purpose: one spelling per value keeps names and vectors comparable.
pub fn decode_array<const N: usize>(s: &str) -> Result<[u8; N], Error> {
    let b = s.as_bytes();
    if b.len() != N * 2 {
        return Err(Error::BadEncoding("hex has the wrong length"));
    }
    let mut out = [0u8; N];
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = nibble(b[2 * i]).ok_or(Error::BadEncoding("hex has a bad digit"))?;
        let lo = nibble(b[2 * i + 1]).ok_or(Error::BadEncoding("hex has a bad digit"))?;
        *slot = (hi << 4) | lo;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let bytes = [0u8, 1, 0x7f, 0x80, 0xff];
        let s = encode(&bytes);
        assert_eq!(s, "00017f80ff");
        assert_eq!(decode_array::<5>(&s).unwrap(), bytes);
    }

    #[test]
    fn rejects_wrong_length_and_bad_digits() {
        assert!(decode_array::<2>("00").is_err());
        assert!(decode_array::<2>("00zz").is_err());
        assert!(decode_array::<2>("00FF").is_err(), "uppercase is rejected");
    }
}
