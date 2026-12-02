//! `.circle` bundles: a file that carries a circle's sealed segments by hand,
//! over a chat, an email or a cable. A bundle is what a blind store holds, in
//! one file, so importing is the same as pulling. The sender of the file learns
//! no more than a store would: names, sizes, nothing readable.

use kibiina_core::cbor::{Dec, Enc};
use kibiina_core::error::Error;

const MAGIC: &[u8; 16] = b"KIBIINA-BUNDLE\x00\x01";
/// Most files in one bundle, and the biggest one. Parsers must not be made to
/// allocate without limit by a hostile file.
const MAX_FILES: u64 = 100_000;
const MAX_FILE_BYTES: usize = 8 << 20;
/// Longest segment name we accept.
const MAX_NAME: usize = 200;

/// Files of a bundle as `(store name, sealed bytes)`.
pub type Files = Vec<(String, Vec<u8>)>;

pub fn encode_bundle(files: &Files) -> Vec<u8> {
    let mut e = Enc::new();
    e.array(files.len() as u64);
    for (name, bytes) in files {
        e.array(2).text(name).bytes(bytes);
    }
    let mut out = MAGIC.to_vec();
    out.extend(e.finish());
    out
}

pub fn decode_bundle(bytes: &[u8]) -> Result<Files, Error> {
    let body = bytes
        .strip_prefix(MAGIC.as_slice())
        .ok_or(Error::BadEncoding("this is not a Kibiina bundle"))?;
    let mut d = Dec::new(body);
    let n = d.array()?;
    if n > MAX_FILES {
        return Err(Error::BadEncoding("bundle has too many files"));
    }
    let mut out = Vec::new();
    for _ in 0..n {
        if d.array()? != 2 {
            return Err(Error::BadEncoding("bundle file shape"));
        }
        let name = d.text(MAX_NAME)?.to_string();
        out.push((name, d.bytes(MAX_FILE_BYTES)?.to_vec()));
    }
    d.end()?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_refusals() {
        let files: Files = vec![("a/b/c.seg".into(), vec![1, 2, 3]), ("d".into(), vec![])];
        let b = encode_bundle(&files);
        assert_eq!(decode_bundle(&b).unwrap(), files);
        assert!(decode_bundle(b"nope").is_err());
        assert!(decode_bundle(&b[..b.len() - 1]).is_err());
        let mut extra = b.clone();
        extra.push(0);
        assert!(decode_bundle(&extra).is_err());
    }
}
