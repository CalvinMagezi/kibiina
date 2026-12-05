//! Wire encoding of headers and entries. See `spec/03-entry-format.md`.
//!
//! A header is a CBOR array of 11 items in a fixed order, version first. An
//! entry is a three item array: header, sealed payload, signature. The id is
//! not sent: it is derived from the header and ciphertext (spec 03), so it can
//! never disagree with them. Decoding is strict: input that is not the exact
//! canonical encoding of a valid value is an error, so the same entry has one
//! byte string only.

use crate::cbor::{Dec, Enc};
use crate::crypto::Hasher;
use crate::entry::{Entry, EntryClass, Header, Hlc};
use crate::error::Error;
use crate::ids::{CircleId, DeviceId, EntryId, Epoch};
use crate::seal::entry_id;

/// The format version this code reads and writes.
pub const FORMAT_VERSION: u64 = 1;
/// Longest `kind`, in bytes.
pub const MAX_KIND: usize = 64;
/// Longest sealed payload accepted from the wire (nonce, ciphertext, tag).
pub const MAX_SEALED: usize = 1 << 20;
/// Bytes of nonce in front of the ciphertext.
pub const NONCE_LEN: usize = 24;
/// Bytes of authentication tag at the end of the ciphertext.
pub const TAG_LEN: usize = 16;
/// The longest payload that fits in one entry: a sealed payload is the payload
/// plus the nonce and the tag, and must not pass [`MAX_SEALED`].
pub const MAX_PAYLOAD: usize = MAX_SEALED - NONCE_LEN - TAG_LEN;
/// Ed25519 signature length.
pub const SIGNATURE_LEN: usize = 64;

/// Canonical bytes of a header. These are the associated data and the input to
/// the entry id.
pub fn encode_header(h: &Header) -> Vec<u8> {
    let mut e = Enc::new();
    write_header(&mut e, h);
    e.finish()
}

fn write_header(e: &mut Enc, h: &Header) {
    e.array(11);
    e.uint(FORMAT_VERSION);
    e.bytes(&h.circle.0);
    e.bytes(&h.author.0);
    e.uint(h.seq);
    match &h.prev {
        Some(id) => e.bytes(&id.0),
        None => e.null(),
    };
    e.uint(u64::from(h.epoch.0));
    e.uint(match h.class {
        EntryClass::Control => 0,
        EntryClass::Data => 1,
    });
    e.array(2)
        .uint(h.hlc.wall_ms)
        .uint(u64::from(h.hlc.counter));
    match &h.control_head {
        Some(id) => e.bytes(&id.0),
        None => e.null(),
    };
    e.text(&h.kind);
    e.uint(u64::from(h.schema));
}

/// Decode a header from exactly these bytes.
pub fn decode_header(b: &[u8]) -> Result<Header, Error> {
    let mut d = Dec::new(b);
    let h = read_header(&mut d)?;
    d.end()?;
    Ok(h)
}

fn opt_id(d: &mut Dec) -> Result<Option<EntryId>, Error> {
    if d.null() {
        Ok(None)
    } else {
        Ok(Some(EntryId(d.bytes_exact::<32>()?)))
    }
}

fn small(v: u64, what: &'static str) -> Result<u32, Error> {
    u32::try_from(v).map_err(|_| Error::BadEncoding(what))
}

fn read_header(d: &mut Dec) -> Result<Header, Error> {
    if d.array()? != 11 {
        return Err(Error::BadEncoding("header must have 11 items"));
    }
    let v = d.uint()?;
    if v != FORMAT_VERSION {
        return Err(Error::UnknownVersion(v));
    }
    let circle = CircleId(d.bytes_exact::<32>()?);
    let author = DeviceId(d.bytes_exact::<32>()?);
    let seq = d.uint()?;
    let prev = opt_id(d)?;
    let epoch = Epoch(small(d.uint()?, "epoch too large")?);
    let class = match d.uint()? {
        0 => EntryClass::Control,
        1 => EntryClass::Data,
        _ => return Err(Error::BadEncoding("unknown class")),
    };
    if d.array()? != 2 {
        return Err(Error::BadEncoding("hlc must have 2 items"));
    }
    let hlc = Hlc {
        wall_ms: d.uint()?,
        counter: small(d.uint()?, "hlc counter too large")?,
    };
    let control_head = opt_id(d)?;
    let kind = d.text(MAX_KIND)?.to_string();
    let schema = small(d.uint()?, "schema too large")?;

    if seq == 0 {
        return Err(Error::BadEncoding("seq starts at 1"));
    }
    if prev.is_none() != (seq == 1) {
        return Err(Error::BadEncoding("prev is null only at seq 1"));
    }
    Ok(Header {
        circle,
        author,
        seq,
        prev,
        epoch,
        class,
        hlc,
        control_head,
        kind,
        schema,
    })
}

/// Canonical bytes of a whole entry. The id is not part of them.
pub fn encode_entry(entry: &Entry) -> Vec<u8> {
    let mut e = Enc::new();
    e.array(3);
    write_header(&mut e, &entry.header);
    e.bytes(&entry.ciphertext);
    e.bytes(&entry.signature);
    e.finish()
}

/// Strictly decode an entry whose id is already known, for bytes we wrote
/// ourselves into our own storage. Everything is checked again when a stored
/// entry goes back through ingest on load.
pub fn decode_entry_with_id(b: &[u8], id: EntryId) -> Result<Entry, Error> {
    let mut e = decode_entry_inner(b)?;
    e.id = id;
    Ok(e)
}

/// Strictly decode an entry and derive its id. Size limits and canonical form
/// are enforced here.
pub fn decode_entry(b: &[u8], hasher: &dyn Hasher) -> Result<Entry, Error> {
    let mut e = decode_entry_inner(b)?;
    e.id = entry_id(hasher, &encode_header(&e.header), &e.ciphertext);
    Ok(e)
}

fn decode_entry_inner(b: &[u8]) -> Result<Entry, Error> {
    let mut d = Dec::new(b);
    if d.array()? != 3 {
        return Err(Error::BadEncoding("entry must have 3 items"));
    }
    let header = read_header(&mut d)?;
    let ciphertext = d.bytes(MAX_SEALED)?.to_vec();
    if ciphertext.len() < NONCE_LEN + TAG_LEN {
        return Err(Error::BadEncoding("sealed payload too short"));
    }
    let signature = d.bytes_exact::<SIGNATURE_LEN>()?.to_vec();
    d.end()?;
    Ok(Entry {
        id: EntryId([0; 32]),
        header,
        ciphertext,
        signature,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sample_header() -> Header {
        Header {
            circle: CircleId([1; 32]),
            author: DeviceId([2; 32]),
            seq: 2,
            prev: Some(EntryId([3; 32])),
            epoch: Epoch(1),
            class: EntryClass::Data,
            hlc: Hlc {
                wall_ms: 1_700_000_000_000,
                counter: 3,
            },
            control_head: Some(EntryId([4; 32])),
            kind: "farm.milk_sale".into(),
            schema: 1,
        }
    }

    #[test]
    fn header_round_trips_with_and_without_nulls() {
        let h = sample_header();
        assert_eq!(decode_header(&encode_header(&h)).unwrap(), h);
        let first = Header {
            seq: 1,
            prev: None,
            control_head: None,
            ..h
        };
        assert_eq!(decode_header(&encode_header(&first)).unwrap(), first);
    }

    /// A stand-in hash for codec tests only. The real one is in `kibiina-crypto`.
    struct CountingHash;
    impl Hasher for CountingHash {
        fn hash(&self, _domain: &str, parts: &[&[u8]]) -> [u8; 32] {
            let mut out = [0u8; 32];
            for (i, p) in parts.iter().flat_map(|p| p.iter()).enumerate() {
                out[i % 32] = out[i % 32].wrapping_add(*p).wrapping_add(i as u8);
            }
            out
        }
    }

    #[test]
    fn entry_round_trips_and_derives_its_id() {
        let header = sample_header();
        let ciphertext = vec![7; NONCE_LEN + TAG_LEN + 5];
        let e = Entry {
            id: entry_id(&CountingHash, &encode_header(&header), &ciphertext),
            header,
            ciphertext,
            signature: vec![8; SIGNATURE_LEN],
        };
        assert_eq!(decode_entry(&encode_entry(&e), &CountingHash).unwrap(), e);
    }

    #[test]
    fn unknown_version_is_named() {
        let mut b = encode_header(&sample_header());
        // b[0] is the array head, b[1] the version.
        b[1] = 2;
        assert_eq!(decode_header(&b), Err(Error::UnknownVersion(2)));
        // Format 0 had no suite ids. No resident data exists, so it is not read.
        b[1] = 0;
        assert_eq!(decode_header(&b), Err(Error::UnknownVersion(0)));
    }

    #[test]
    fn non_canonical_header_is_rejected() {
        let mut b = encode_header(&sample_header());
        // Re-encode the array length 11 as the two-byte form 0x98 0x0b.
        b.splice(0..1, [0x98, 0x0b]);
        assert!(matches!(decode_header(&b), Err(Error::BadEncoding(_))));
    }

    #[test]
    fn oversize_kind_is_rejected() {
        let h = Header {
            kind: "k".repeat(MAX_KIND + 1),
            ..sample_header()
        };
        assert!(matches!(
            decode_header(&encode_header(&h)),
            Err(Error::BadEncoding("text too long"))
        ));
    }

    #[test]
    fn prev_must_be_null_exactly_at_seq_one() {
        let bad = Header {
            seq: 1,
            ..sample_header()
        };
        assert!(decode_header(&encode_header(&bad)).is_err());
        let bad = Header {
            prev: None,
            ..sample_header()
        };
        assert!(decode_header(&encode_header(&bad)).is_err());
        let bad = Header {
            seq: 0,
            prev: None,
            ..sample_header()
        };
        assert!(decode_header(&encode_header(&bad)).is_err());
    }

    #[test]
    fn trailing_bytes_and_short_payloads_are_rejected() {
        let mut b = encode_header(&sample_header());
        b.push(0);
        assert!(decode_header(&b).is_err());
        let e = Entry {
            id: EntryId([9; 32]),
            header: sample_header(),
            ciphertext: vec![7; 10],
            signature: vec![8; SIGNATURE_LEN],
        };
        assert!(decode_entry(&encode_entry(&e), &CountingHash).is_err());
    }
}
