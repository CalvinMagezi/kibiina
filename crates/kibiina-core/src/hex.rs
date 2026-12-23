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

/// Decode any number of bytes from lowercase hex.
pub fn decode(s: &str) -> Result<Vec<u8>, Error> {
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return Err(Error::BadEncoding("hex has the wrong length"));
    }
    b.chunks_exact(2)
        .map(|pair| Ok((digit(pair[0])? << 4) | digit(pair[1])?))
        .collect()
}

fn digit(c: u8) -> Result<u8, Error> {
    nibble(c).ok_or(Error::BadEncoding("hex has a bad digit"))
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
        *slot = (digit(b[2 * i])? << 4) | digit(b[2 * i + 1])?;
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
        assert_eq!(decode(&s).unwrap(), bytes);
        assert!(decode("0").is_err());
        assert!(decode("0g").is_err());
    }

    #[test]
    fn rejects_wrong_length_and_bad_digits() {
        assert!(decode_array::<2>("00").is_err());
        assert!(decode_array::<2>("00zz").is_err());
        assert!(decode_array::<2>("00FF").is_err(), "uppercase is rejected");
    }
}
