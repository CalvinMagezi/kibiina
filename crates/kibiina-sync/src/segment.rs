//! Segment names. A segment is an immutable run of one author's entries.
//! Layout and reasons: `spec/05-segments-and-blind-stores.md`.

use kibiina_core::cbor::{Dec, Enc};
use kibiina_core::codec::{MAX_KIND, NONCE_LEN, SIGNATURE_LEN};
use kibiina_core::crypto::{Aead, Entropy, Hasher};
use kibiina_core::entry::{Entry, EntryClass, Header, Hlc};
use kibiina_core::error::Error;
use kibiina_core::ids::{CircleId, DeviceId, EntryId, Epoch};
use kibiina_core::membership::KIND_CREATE;
use kibiina_core::seal::{encode_header_for_id, entry_id};

use crate::blind::StoreError;

/// Domain label for segment name tags (spec 01).
pub const LABEL_SEGMENT_TAG: &str = "circle/v0/segment-tag";
/// Most entries in one segment.
pub const MAX_SEGMENT_ENTRIES: u64 = 500;
/// About how many bytes one segment should hold. A segment is one request to
/// send and one to fetch, and neither can resume part way, so on a link that
/// drops every few tens of kilobytes it must be small enough to finish between
/// two drops. Writers cut here. Readers accept any size up to the limit below.
pub const TARGET_SEGMENT_BYTES: usize = 32 * 1024;
/// Largest segment we will read, in bytes, after opening.
const MAX_SEGMENT_BYTES: usize = 8 << 20;

/// `<circle_tag>/<author_tag>/<first>-<last>.seg`
///
/// Tags are 16 lowercase hex characters derived from keys, so a store cannot
/// link a name to a circle or a person. `first` and `last` are 16-digit hex
/// sequence numbers, so names sort in log order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentName {
    pub circle_tag: String,
    pub author_tag: String,
    pub first_seq: u64,
    pub last_seq: u64,
}

fn is_tag(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl SegmentName {
    pub fn format(&self) -> String {
        format!(
            "{}/{}/{:016x}-{:016x}.seg",
            self.circle_tag, self.author_tag, self.first_seq, self.last_seq
        )
    }

    pub fn parse(name: &str) -> Result<Self, StoreError> {
        let bad = || StoreError::BadName(name.to_string());
        let parts: Vec<&str> = name.split('/').collect();
        let [circle_tag, author_tag, file] = parts[..] else {
            return Err(bad());
        };
        if !is_tag(circle_tag) || !is_tag(author_tag) {
            return Err(bad());
        }
        let stem = file.strip_suffix(".seg").ok_or_else(bad)?;
        let (first, last) = stem.split_once('-').ok_or_else(bad)?;
        // Sixteen lowercase hex digits, exactly as `format` writes them. Without this
        // `from_str_radix` also takes capitals and a leading plus, which would give one
        // segment several names.
        if !is_tag(first) || !is_tag(last) {
            return Err(bad());
        }
        let first_seq = u64::from_str_radix(first, 16).map_err(|_| bad())?;
        let last_seq = u64::from_str_radix(last, 16).map_err(|_| bad())?;
        if first_seq == 0 || first_seq > last_seq {
            return Err(bad());
        }
        Ok(Self {
            circle_tag: circle_tag.to_string(),
            author_tag: author_tag.to_string(),
            first_seq,
            last_seq,
        })
    }
}

fn hex_tag(hash: [u8; 32]) -> String {
    kibiina_core::hex::encode(&hash[..8])
}

/// The first directory name: derived from the epoch key and the circle id, so
/// only members can compute it and a store cannot link it to anything.
pub fn circle_tag(hasher: &dyn Hasher, epoch_key: &[u8; 32], circle: &CircleId) -> String {
    hex_tag(hasher.hash(LABEL_SEGMENT_TAG, &[b"circle", epoch_key, &circle.0]))
}

/// The second directory name, one per author per epoch key.
pub fn author_tag(hasher: &dyn Hasher, epoch_key: &[u8; 32], author: &DeviceId) -> String {
    hex_tag(hasher.hash(LABEL_SEGMENT_TAG, &[b"author", epoch_key, &author.0]))
}

/// One author's run of entries, with what a segment drops put back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub circle: CircleId,
    pub author: DeviceId,
    pub first_seq: u64,
    /// Id of the entry before the first one. Later `prev` values follow from order.
    pub first_prev: Option<EntryId>,
    pub entries: Vec<Entry>,
}

/// Seal a segment whole. The name is the associated data, so a segment cannot
/// be passed off under another name.
///
/// Inside, the circle and author appear once. Each entry drops `seq` and `prev`,
/// which follow from order and are checked again when the entries are ingested.
pub fn encode_segment(
    seg: &Segment,
    name: &SegmentName,
    epoch_key: &[u8; 32],
    aead: &dyn Aead,
    entropy: &dyn Entropy,
) -> Vec<u8> {
    let mut e = Enc::new();
    e.array(4).bytes(&seg.circle.0).bytes(&seg.author.0);
    match &seg.first_prev {
        Some(p) => e.bytes(&p.0),
        None => e.null(),
    };
    e.array(seg.entries.len() as u64);
    let mut last_head: Option<EntryId> = None;
    for en in &seg.entries {
        let h = &en.header;
        e.array(9)
            .uint(u64::from(h.epoch.0))
            .uint(if h.class == EntryClass::Control { 0 } else { 1 })
            .uint(h.hlc.wall_ms)
            .uint(u64::from(h.hlc.counter));
        // The control head rarely changes, so say "same as before" in one byte.
        match &h.control_head {
            Some(c) if Some(*c) == last_head => e.uint(0),
            Some(c) => e.bytes(&c.0),
            None => e.null(),
        };
        last_head = h.control_head.or(last_head);
        e.text(&h.kind)
            .uint(u64::from(h.schema))
            .bytes(&en.ciphertext)
            .bytes(&en.signature);
    }
    let mut nonce = [0u8; NONCE_LEN];
    entropy.fill(&mut nonce);
    let mut out = nonce.to_vec();
    out.extend(aead.seal(epoch_key, &nonce, name.format().as_bytes(), &e.finish()));
    out
}

/// Open and strictly decode a segment. Any failure is an error, never a panic.
pub fn decode_segment(
    bytes: &[u8],
    name: &SegmentName,
    epoch_key: &[u8; 32],
    aead: &dyn Aead,
    hasher: &dyn Hasher,
) -> Result<Segment, Error> {
    let (nonce, ct) = bytes
        .split_at_checked(NONCE_LEN)
        .ok_or(Error::BadEncoding("segment too short"))?;
    let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| Error::OpenFailed)?;
    let plain = aead
        .open(epoch_key, &nonce, name.format().as_bytes(), ct)
        .ok_or(Error::OpenFailed)?;
    parse_segment(&plain, name, hasher)
}

/// Strictly decode the inside of a segment, once it is opened. Separate so it
/// can be fuzzed without a key.
pub fn parse_segment(
    plain: &[u8],
    name: &SegmentName,
    hasher: &dyn Hasher,
) -> Result<Segment, Error> {
    if plain.len() > MAX_SEGMENT_BYTES {
        return Err(Error::BadEncoding("segment too large"));
    }
    let mut d = Dec::new(plain);
    if d.array()? != 4 {
        return Err(Error::BadEncoding("segment shape"));
    }
    let circle = CircleId(d.bytes_exact::<32>()?);
    let author = DeviceId(d.bytes_exact::<32>()?);
    let first_prev = if d.null() {
        None
    } else {
        Some(EntryId(d.bytes_exact::<32>()?))
    };
    let count = d.array()?;
    if count != name.last_seq - name.first_seq + 1 || count > MAX_SEGMENT_ENTRIES {
        return Err(Error::BadEncoding("entry count does not match the name"));
    }
    if (name.first_seq == 1) != first_prev.is_none() {
        return Err(Error::BadEncoding("first prev is null only at seq 1"));
    }
    let mut entries: Vec<Entry> = Vec::with_capacity(count as usize);
    let mut prev = first_prev;
    let mut last_head: Option<EntryId> = None;
    for i in 0..count {
        if d.array()? != 9 {
            return Err(Error::BadEncoding("segment entry shape"));
        }
        let small = |v: u64| u32::try_from(v).map_err(|_| Error::BadEncoding("number too large"));
        let epoch = Epoch(small(d.uint()?)?);
        let class = match d.uint()? {
            0 => EntryClass::Control,
            1 => EntryClass::Data,
            _ => return Err(Error::BadEncoding("unknown class")),
        };
        let hlc = Hlc {
            wall_ms: d.uint()?,
            counter: small(d.uint()?)?,
        };
        let control_head = if d.null() {
            None
        } else if d.same_as_before() {
            Some(last_head.ok_or(Error::BadEncoding("no earlier control head to repeat"))?)
        } else {
            Some(EntryId(d.bytes_exact::<32>()?))
        };
        last_head = control_head.or(last_head);
        let kind = d.text(MAX_KIND)?.to_string();
        let schema = small(d.uint()?)?;
        let ciphertext = d.bytes(kibiina_core::codec::MAX_SEALED)?.to_vec();
        if ciphertext.len() < NONCE_LEN + kibiina_core::codec::TAG_LEN {
            return Err(Error::BadEncoding("sealed payload too short"));
        }
        let signature = d.bytes_exact::<SIGNATURE_LEN>()?.to_vec();
        let seq = name.first_seq + i;
        // The genesis names its circle by its own hash, so it carries zeros.
        let genesis = seq == 1 && class == EntryClass::Control && kind == KIND_CREATE;
        let header = Header {
            circle: if genesis { CircleId([0; 32]) } else { circle },
            author,
            seq,
            prev,
            epoch,
            class,
            hlc,
            control_head,
            kind,
            schema,
        };
        let id = entry_id(hasher, &encode_header_for_id(&header), &ciphertext);
        prev = Some(id);
        entries.push(Entry {
            id,
            header,
            ciphertext,
            signature,
        });
    }
    d.end()?;
    Ok(Segment {
        circle,
        author,
        first_seq: name.first_seq,
        first_prev,
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SegmentName {
        SegmentName {
            circle_tag: "0123456789abcdef".into(),
            author_tag: "fedcba9876543210".into(),
            first_seq: 1,
            last_seq: 40,
        }
    }

    #[test]
    fn round_trip() {
        let n = sample();
        let s = n.format();
        assert_eq!(
            s,
            "0123456789abcdef/fedcba9876543210/0000000000000001-0000000000000028.seg"
        );
        assert_eq!(SegmentName::parse(&s).unwrap(), n);
        assert!(crate::blind::validate_name(&s).is_ok());
    }

    /// G-171: capitals and a plus sign are read by `from_str_radix`, so one
    /// segment had several spellings. Found by the segment_name fuzz target.
    #[test]
    fn a_segment_has_one_spelling() {
        let name = |first: &str, last: &str| {
            format!("0123456789abcdef/fedcba9876543210/{first}-{last}.seg")
        };
        let (one, hi) = ("0000000000000001", "00000000000a0001");
        assert!(SegmentName::parse(&name(one, hi)).is_ok());
        let signed = one.replacen('0', "+", 1);
        let spaced = one.replacen('0', " ", 1);
        for (first, last) in [
            (one, hi.to_uppercase().as_str()),
            (signed.as_str(), one),
            (one, signed.as_str()),
            (spaced.as_str(), one),
        ] {
            let n = name(first, last);
            assert!(SegmentName::parse(&n).is_err(), "{n}");
        }
    }

    #[test]
    fn names_sort_in_log_order() {
        let a = SegmentName {
            first_seq: 9,
            last_seq: 9,
            ..sample()
        }
        .format();
        let b = SegmentName {
            first_seq: 10,
            last_seq: 10,
            ..sample()
        }
        .format();
        assert!(a < b);
    }

    #[test]
    fn rejects_malformed_names() {
        for bad in [
            "",
            "a/b/c",
            "0123456789abcdef/fedcba9876543210/1-2.seg",
            "0123456789abcdef/fedcba9876543210/0000000000000000-0000000000000001.seg",
            "0123456789abcdef/fedcba9876543210/0000000000000005-0000000000000001.seg",
            "0123456789ABCDEF/fedcba9876543210/0000000000000001-0000000000000002.seg",
            "0123456789abcdef/fedcba9876543210/0000000000000001-0000000000000002.bin",
            "0123456789abcdef/0000000000000001-0000000000000002.seg",
        ] {
            assert!(SegmentName::parse(bad).is_err(), "{bad}");
        }
    }
}
