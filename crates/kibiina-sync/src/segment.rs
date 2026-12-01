//! Segment names. A segment is an immutable run of one author's entries.
//! Layout and reasons: `spec/05-segments-and-blind-stores.md`.

use crate::blind::StoreError;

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
        if first.len() != 16 || last.len() != 16 {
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
