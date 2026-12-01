//! The shape of an entry. See `spec/03-entry-format.md`.

use crate::ids::{CircleId, DeviceId, EntryId, Epoch};

/// Control entries change membership and keys. Data entries carry app payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryClass {
    Control,
    Data,
}

/// Hybrid logical clock. Orders by wall time, then counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Hlc {
    pub wall_ms: u64,
    pub counter: u32,
}

/// The signed, authenticated part of an entry. The payload stays encrypted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub circle: CircleId,
    pub author: DeviceId,
    /// Starts at 1 and has no gaps.
    pub seq: u64,
    /// Id of this author's previous entry. `None` only when `seq == 1`.
    pub prev: Option<EntryId>,
    pub epoch: Epoch,
    pub class: EntryClass,
    pub hlc: Hlc,
    /// Newest control entry the author had seen. Membership is judged here.
    pub control_head: Option<EntryId>,
    /// App-defined name such as `farm.milk_sale`. Opaque to the protocol.
    pub kind: String,
    /// App-defined schema version for the payload.
    pub schema: u32,
}

/// A sealed entry as stored and sent. `id` is derived from header and
/// ciphertext and is re-derived and checked on every ingest (M1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: EntryId,
    pub header: Header,
    pub ciphertext: Vec<u8>,
    pub signature: Vec<u8>,
}

impl Entry {
    /// Deterministic display and replay order: clock, then author, then seq.
    /// Every replica holding the same set of entries sorts them identically.
    pub fn order_key(&self) -> (Hlc, DeviceId, u64) {
        (self.header.hlc, self.header.author, self.header.seq)
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    pub fn entry(author: u8, seq: u64, id: u8, wall_ms: u64) -> Entry {
        Entry {
            id: EntryId([id; 32]),
            header: Header {
                circle: CircleId([9u8; 32]),
                author: DeviceId([author; 32]),
                seq,
                prev: None,
                epoch: Epoch(0),
                class: EntryClass::Data,
                hlc: Hlc {
                    wall_ms,
                    counter: 0,
                },
                control_head: None,
                kind: "test.event".to_string(),
                schema: 1,
            },
            ciphertext: Vec::new(),
            signature: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::entry;
    use super::*;

    #[test]
    fn order_is_clock_then_author_then_seq() {
        let mut v = [
            entry(2, 1, 1, 100),
            entry(1, 2, 2, 100),
            entry(1, 1, 3, 100),
            entry(3, 1, 4, 50),
        ];
        v.sort_by_key(Entry::order_key);
        let got: Vec<(u8, u64)> = v
            .iter()
            .map(|e| (e.header.author.0[0], e.header.seq))
            .collect();
        assert_eq!(got, vec![(3, 1), (1, 1), (1, 2), (2, 1)]);
    }

    #[test]
    fn hlc_counter_breaks_ties() {
        let a = Hlc {
            wall_ms: 5,
            counter: 1,
        };
        let b = Hlc {
            wall_ms: 5,
            counter: 2,
        };
        assert!(a < b);
    }
}
