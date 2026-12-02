//! A tiny deterministic CBOR subset (RFC 8949, section 4.2).
//!
//! Only what headers and entries need: unsigned integers, byte strings, text
//! strings, null, arrays and maps. Lengths are always definite and integers
//! always use the shortest form. The decoder is strict: anything the encoder
//! would not have produced is rejected, so every value has exactly one byte
//! string. This is an encoding, not cryptography.

use crate::error::Error;

const UINT: u8 = 0;
const BYTES: u8 = 2;
const TEXT: u8 = 3;
const ARRAY: u8 = 4;
const MAP: u8 = 5;
const SIMPLE: u8 = 7;
const NULL_BYTE: u8 = (SIMPLE << 5) | 22;

/// Builds canonical bytes.
#[derive(Default)]
pub struct Enc {
    buf: Vec<u8>,
}

impl Enc {
    pub fn new() -> Self {
        Self::default()
    }

    fn head(&mut self, major: u8, val: u64) {
        let m = major << 5;
        if val < 24 {
            self.buf.push(m | val as u8);
        } else if val <= 0xff {
            self.buf.extend_from_slice(&[m | 24, val as u8]);
        } else if val <= 0xffff {
            self.buf.push(m | 25);
            self.buf.extend_from_slice(&(val as u16).to_be_bytes());
        } else if val <= 0xffff_ffff {
            self.buf.push(m | 26);
            self.buf.extend_from_slice(&(val as u32).to_be_bytes());
        } else {
            self.buf.push(m | 27);
            self.buf.extend_from_slice(&val.to_be_bytes());
        }
    }

    pub fn uint(&mut self, v: u64) -> &mut Self {
        self.head(UINT, v);
        self
    }

    pub fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.head(BYTES, b.len() as u64);
        self.buf.extend_from_slice(b);
        self
    }

    pub fn text(&mut self, s: &str) -> &mut Self {
        self.head(TEXT, s.len() as u64);
        self.buf.extend_from_slice(s.as_bytes());
        self
    }

    pub fn null(&mut self) -> &mut Self {
        self.buf.push(NULL_BYTE);
        self
    }

    pub fn array(&mut self, len: u64) -> &mut Self {
        self.head(ARRAY, len);
        self
    }

    pub fn map(&mut self, len: u64) -> &mut Self {
        self.head(MAP, len);
        self
    }

    /// Append bytes that are already canonical CBOR (an embedded value).
    pub fn raw(&mut self, b: &[u8]) -> &mut Self {
        self.buf.extend_from_slice(b);
        self
    }

    pub fn finish(self) -> Vec<u8> {
        self.buf
    }
}

/// Reads canonical bytes and rejects everything else.
pub struct Dec<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Dec<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    /// Bytes consumed so far.
    pub fn position(&self) -> usize {
        self.pos
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or(Error::BadEncoding("length"))?;
        let s = self
            .buf
            .get(self.pos..end)
            .ok_or(Error::BadEncoding("truncated"))?;
        self.pos = end;
        Ok(s)
    }

    fn head(&mut self) -> Result<(u8, u64), Error> {
        let b = self.take(1)?[0];
        let (major, ai) = (b >> 5, b & 31);
        let val = match ai {
            0..=23 => u64::from(ai),
            24 => {
                let v = u64::from(self.take(1)?[0]);
                if v < 24 {
                    return Err(Error::BadEncoding("non-minimal integer"));
                }
                v
            }
            25 => {
                let v = u64::from(u16::from_be_bytes(self.take(2)?.try_into().unwrap()));
                if v <= 0xff {
                    return Err(Error::BadEncoding("non-minimal integer"));
                }
                v
            }
            26 => {
                let v = u64::from(u32::from_be_bytes(self.take(4)?.try_into().unwrap()));
                if v <= 0xffff {
                    return Err(Error::BadEncoding("non-minimal integer"));
                }
                v
            }
            27 => {
                let v = u64::from_be_bytes(self.take(8)?.try_into().unwrap());
                if v <= 0xffff_ffff {
                    return Err(Error::BadEncoding("non-minimal integer"));
                }
                v
            }
            _ => return Err(Error::BadEncoding("indefinite or reserved length")),
        };
        Ok((major, val))
    }

    pub fn uint(&mut self) -> Result<u64, Error> {
        match self.head()? {
            (UINT, v) => Ok(v),
            _ => Err(Error::BadEncoding("expected unsigned integer")),
        }
    }

    /// A byte string no longer than `max` bytes.
    pub fn bytes(&mut self, max: usize) -> Result<&'a [u8], Error> {
        match self.head()? {
            (BYTES, n) if n <= max as u64 => self.take(n as usize),
            (BYTES, _) => Err(Error::BadEncoding("byte string too long")),
            _ => Err(Error::BadEncoding("expected byte string")),
        }
    }

    pub fn bytes_exact<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        match self.head()? {
            (BYTES, n) if n == N as u64 => Ok(self.take(N)?.try_into().unwrap()),
            (BYTES, _) => Err(Error::BadEncoding("wrong byte string length")),
            _ => Err(Error::BadEncoding("expected byte string")),
        }
    }

    /// A text string no longer than `max` bytes, valid UTF-8.
    pub fn text(&mut self, max: usize) -> Result<&'a str, Error> {
        match self.head()? {
            (TEXT, n) if n <= max as u64 => core::str::from_utf8(self.take(n as usize)?)
                .map_err(|_| Error::BadEncoding("text is not UTF-8")),
            (TEXT, _) => Err(Error::BadEncoding("text too long")),
            _ => Err(Error::BadEncoding("expected text")),
        }
    }

    /// True and consumed if the next value is null. Otherwise nothing moves.
    pub fn null(&mut self) -> bool {
        if self.buf.get(self.pos) == Some(&NULL_BYTE) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// True and consumed if the next value is the unsigned integer 0, which
    /// formats use as a "same as before" marker where a byte string may stand.
    pub fn same_as_before(&mut self) -> bool {
        if self.buf.get(self.pos) == Some(&0x00) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    pub fn array(&mut self) -> Result<u64, Error> {
        match self.head()? {
            (ARRAY, n) => Ok(n),
            _ => Err(Error::BadEncoding("expected array")),
        }
    }

    pub fn map(&mut self) -> Result<u64, Error> {
        match self.head()? {
            (MAP, n) => Ok(n),
            _ => Err(Error::BadEncoding("expected map")),
        }
    }

    /// Fail if anything is left over.
    pub fn end(&self) -> Result<(), Error> {
        if self.pos == self.buf.len() {
            Ok(())
        } else {
            Err(Error::BadEncoding("trailing bytes"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enc_uint(v: u64) -> Vec<u8> {
        let mut e = Enc::new();
        e.uint(v);
        e.finish()
    }

    #[test]
    fn integers_use_the_shortest_form() {
        // Examples from RFC 8949, appendix A.
        assert_eq!(enc_uint(0), [0x00]);
        assert_eq!(enc_uint(23), [0x17]);
        assert_eq!(enc_uint(24), [0x18, 0x18]);
        assert_eq!(enc_uint(255), [0x18, 0xff]);
        assert_eq!(enc_uint(256), [0x19, 0x01, 0x00]);
        assert_eq!(enc_uint(65536), [0x1a, 0x00, 0x01, 0x00, 0x00]);
        assert_eq!(enc_uint(4_294_967_296), [0x1b, 0, 0, 0, 1, 0, 0, 0, 0]);
    }

    #[test]
    fn round_trip_every_kind() {
        let mut e = Enc::new();
        e.map(2).uint(1).bytes(&[1, 2, 3]).uint(2).text("kind");
        e.array(2).null().uint(300);
        let b = e.finish();
        let mut d = Dec::new(&b);
        assert_eq!(d.map().unwrap(), 2);
        assert_eq!(d.uint().unwrap(), 1);
        assert_eq!(d.bytes(8).unwrap(), &[1, 2, 3]);
        assert_eq!(d.uint().unwrap(), 2);
        assert_eq!(d.text(8).unwrap(), "kind");
        assert_eq!(d.array().unwrap(), 2);
        assert!(d.null());
        assert_eq!(d.uint().unwrap(), 300);
        d.end().unwrap();
    }

    #[test]
    fn non_minimal_integers_are_rejected() {
        for bad in [
            &[0x18, 0x05][..],
            &[0x19, 0x00, 0xff],
            &[0x1a, 0x00, 0x00, 0xff, 0xff],
            &[0x1b, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff],
        ] {
            assert!(Dec::new(bad).uint().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn indefinite_lengths_and_floats_are_rejected() {
        assert!(Dec::new(&[0x5f]).bytes(8).is_err());
        assert!(Dec::new(&[0x9f]).array().is_err());
        assert!(Dec::new(&[0xf9, 0x3c, 0x00]).uint().is_err());
    }

    #[test]
    fn truncated_and_oversize_input_is_rejected() {
        assert!(Dec::new(&[0x43, 1, 2]).bytes(8).is_err());
        assert!(Dec::new(&[0x43, 1, 2, 3]).bytes(2).is_err());
        assert!(Dec::new(&[0x62, 0xff, 0xfe]).text(8).is_err());
        assert!(
            Dec::new(&[0x00, 0x00])
                .uint()
                .and_then(|_| Dec::new(&[0x00, 0x00]).end())
                .is_err()
        );
    }
}
