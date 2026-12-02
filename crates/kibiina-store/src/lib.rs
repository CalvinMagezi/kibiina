//! kibiina-store: where a device keeps its copy of the logs.
//!
//! One trait, [`Store`], so the same rules run over memory in tests, SQLite
//! on a laptop and IndexedDB in a browser. The in-memory store and the SQLite
//! store exist. The browser store is milestone M5.
//!
//! A store enforces the log's shape: no gaps, no silent forks. It does not
//! check signatures. That is the job of the ingest path in `kibiina-core`
//! (M1), which calls the store only with entries it has verified.

pub mod persist;
#[cfg(feature = "sqlite")]
pub mod sqlite;

pub use persist::{JournalOp, MemPersist, Persist};
#[cfg(feature = "sqlite")]
pub use sqlite::SqliteStore;

use std::collections::BTreeMap;

use kibiina_core::{DeviceId, Entry, Error, Heads};

/// What happened when an entry was offered to a store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appended {
    /// New entry, stored.
    Added,
    /// Already held, identical. Safe to ignore. Sync can deliver twice.
    Duplicate,
}

pub trait Store {
    /// Append the next entry of an author's log. Out of order is an error,
    /// a different entry at a known (author, seq) is a fork.
    fn append(&mut self, entry: Entry) -> Result<Appended, Error>;

    /// Entries of one author with `first_seq <= seq <= last_seq`, in order.
    fn range(&self, author: &DeviceId, first_seq: u64, last_seq: u64) -> Vec<Entry>;

    /// Newest entry held per author.
    fn heads(&self) -> Heads;
}

/// Everything in memory. For tests, the simulator and the browser before
/// persistence lands.
#[derive(Debug, Default)]
pub struct MemoryStore {
    logs: BTreeMap<DeviceId, Vec<Entry>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.logs.values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Store for MemoryStore {
    fn append(&mut self, entry: Entry) -> Result<Appended, Error> {
        let author = entry.header.author;
        let seq = entry.header.seq;
        if seq == 0 {
            return Err(Error::NonContiguous {
                author,
                expected: 1,
                got: 0,
            });
        }
        let log = self.logs.entry(author).or_default();
        let held = log.len() as u64;
        if seq <= held {
            let existing = &log[(seq - 1) as usize];
            return if existing.id == entry.id {
                Ok(Appended::Duplicate)
            } else {
                Err(Error::Fork { author, seq })
            };
        }
        if seq != held + 1 {
            return Err(Error::NonContiguous {
                author,
                expected: held + 1,
                got: seq,
            });
        }
        log.push(entry);
        Ok(Appended::Added)
    }

    fn range(&self, author: &DeviceId, first_seq: u64, last_seq: u64) -> Vec<Entry> {
        let Some(log) = self.logs.get(author) else {
            return Vec::new();
        };
        let first = first_seq.max(1);
        log.iter()
            .skip((first - 1) as usize)
            .take_while(|e| e.header.seq <= last_seq)
            .cloned()
            .collect()
    }

    fn heads(&self) -> Heads {
        let mut heads = Heads::new();
        for (author, log) in &self.logs {
            if let Some(last) = log.last() {
                heads.observe(*author, last.header.seq, last.id);
            }
        }
        heads
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kibiina_core::{CircleId, EntryClass, EntryId, Epoch, Header, Hlc};

    fn entry(author: u8, seq: u64, id: u8) -> Entry {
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
                    wall_ms: seq,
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

    #[test]
    fn appends_in_order_and_reports_heads() {
        let mut s = MemoryStore::new();
        assert_eq!(s.append(entry(1, 1, 11)), Ok(Appended::Added));
        assert_eq!(s.append(entry(1, 2, 12)), Ok(Appended::Added));
        assert_eq!(s.append(entry(2, 1, 21)), Ok(Appended::Added));
        assert_eq!(s.len(), 3);
        let heads = s.heads();
        assert_eq!(heads.get(&DeviceId([1; 32])), Some((2, EntryId([12; 32]))));
        assert_eq!(heads.get(&DeviceId([2; 32])), Some((1, EntryId([21; 32]))));
    }

    #[test]
    fn duplicate_is_harmless_and_fork_is_loud() {
        let mut s = MemoryStore::new();
        s.append(entry(1, 1, 11)).unwrap();
        assert_eq!(s.append(entry(1, 1, 11)), Ok(Appended::Duplicate));
        assert_eq!(
            s.append(entry(1, 1, 99)),
            Err(Error::Fork {
                author: DeviceId([1; 32]),
                seq: 1
            })
        );
        assert_eq!(s.len(), 1, "the fork was not stored");
    }

    #[test]
    fn gaps_and_seq_zero_are_refused() {
        let mut s = MemoryStore::new();
        assert!(matches!(
            s.append(entry(1, 2, 12)),
            Err(Error::NonContiguous {
                expected: 1,
                got: 2,
                ..
            })
        ));
        assert!(matches!(
            s.append(entry(1, 0, 10)),
            Err(Error::NonContiguous {
                expected: 1,
                got: 0,
                ..
            })
        ));
        assert!(s.is_empty());
    }

    #[test]
    fn range_is_inclusive_and_ordered() {
        let mut s = MemoryStore::new();
        for n in 1..=5u8 {
            s.append(entry(1, u64::from(n), n)).unwrap();
        }
        let got: Vec<u64> = s
            .range(&DeviceId([1; 32]), 2, 4)
            .iter()
            .map(|e| e.header.seq)
            .collect();
        assert_eq!(got, vec![2, 3, 4]);
        assert!(s.range(&DeviceId([7; 32]), 1, 10).is_empty());
        assert_eq!(
            s.range(&DeviceId([1; 32]), 0, 2).len(),
            2,
            "0 is treated as 1"
        );
    }
}
