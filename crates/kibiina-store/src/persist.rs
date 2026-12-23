//! What a device needs to remember between runs, as one trait, so the device
//! logic is the same on a laptop (SQLite) and in a browser (IndexedDB, driven
//! from JavaScript through a journal).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use kibiina_core::{DeviceId, Entry, Error, Heads};

use crate::{Appended, MemoryStore, Store};

/// The log of record plus small named values and the names of segments dealt with.
pub trait Persist: Store {
    /// Append entries in order. A store that can keep them all or none does:
    /// the SQLite one, where it also saves a wait on the disk for each.
    fn append_all(&mut self, entries: Vec<Entry>) -> Result<(), Error> {
        for e in entries {
            self.append(e)?;
        }
        Ok(())
    }
    fn kv_get(&self, key: &str) -> Result<Option<Vec<u8>>, Error>;
    fn kv_set(&self, key: &str, value: &[u8]) -> Result<(), Error>;
    /// Every key that starts with `prefix`, sorted.
    fn kv_prefix(&self, prefix: &str) -> Result<Vec<(String, Vec<u8>)>, Error>;
    fn seen_all(&self) -> Result<Vec<String>, Error>;
    fn seen_add(&self, names: &[String]) -> Result<(), Error>;
    /// Every stored entry, authors in order and each author's log in seq order.
    fn all_entries(&self) -> Result<Vec<Entry>, Error>;
    /// Make the stored form complete on its own (before copying a file).
    fn flush(&self) -> Result<(), Error>;
}

/// One thing a browser must write to its own database after a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JournalOp {
    Kv {
        key: String,
        value: Vec<u8>,
    },
    Entry {
        author: DeviceId,
        seq: u64,
        id: [u8; 32],
        bytes: Vec<u8>,
    },
    Seen {
        names: Vec<String>,
    },
}

/// Everything in memory, with an optional journal of what changed. A browser
/// build loads this from IndexedDB, works in memory, and writes the journal
/// back in one transaction after each call: a crash between the two loses the
/// whole call and never half of it.
#[derive(Default)]
pub struct MemPersist {
    log: RefCell<MemoryStore>,
    kv: RefCell<BTreeMap<String, Vec<u8>>>,
    seen: RefCell<BTreeSet<String>>,
    journal: RefCell<Option<Vec<JournalOp>>>,
}

impl MemPersist {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start recording changes. Call [`MemPersist::take_journal`] to drain them.
    pub fn with_journal(self) -> Self {
        *self.journal.borrow_mut() = Some(Vec::new());
        self
    }

    /// Load what was stored earlier. Nothing is journaled for these.
    pub fn from_parts(
        kv: Vec<(String, Vec<u8>)>,
        entries: Vec<Entry>,
        seen: Vec<String>,
    ) -> Result<Self, Error> {
        let mut p = Self::new();
        for (k, v) in kv {
            p.kv.get_mut().insert(k, v);
        }
        for e in entries {
            p.log.get_mut().append(e)?;
        }
        p.seen.get_mut().extend(seen);
        Ok(p)
    }

    /// What changed since the last call. Empty if no journal was asked for.
    pub fn take_journal(&self) -> Vec<JournalOp> {
        self.journal
            .borrow_mut()
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    fn note(&self, op: impl FnOnce() -> JournalOp) {
        if let Some(j) = self.journal.borrow_mut().as_mut() {
            j.push(op());
        }
    }
}

impl MemPersist {
    fn append_shared(&self, entry: Entry) -> Result<Appended, Error> {
        let op = JournalOp::Entry {
            author: entry.header.author,
            seq: entry.header.seq,
            id: entry.id.0,
            bytes: kibiina_core::codec::encode_entry(&entry),
        };
        let outcome = self.log.borrow_mut().append(entry)?;
        if outcome == Appended::Added {
            self.note(|| op);
        }
        Ok(outcome)
    }
}

impl Store for MemPersist {
    fn append(&mut self, entry: Entry) -> Result<Appended, Error> {
        self.append_shared(entry)
    }

    fn range(&self, author: &DeviceId, first_seq: u64, last_seq: u64) -> Vec<Entry> {
        self.log.borrow().range(author, first_seq, last_seq)
    }

    fn heads(&self) -> Heads {
        self.log.borrow().heads()
    }
}

/// A shared handle, so the owner of the profile and the code that drains the
/// journal can both hold the same memory store (one thread, as in a browser).
impl Store for std::rc::Rc<MemPersist> {
    fn append(&mut self, entry: Entry) -> Result<Appended, Error> {
        self.append_shared(entry)
    }

    fn range(&self, author: &DeviceId, first_seq: u64, last_seq: u64) -> Vec<Entry> {
        (**self).range(author, first_seq, last_seq)
    }

    fn heads(&self) -> Heads {
        (**self).heads()
    }
}

impl Persist for std::rc::Rc<MemPersist> {
    fn kv_get(&self, key: &str) -> Result<Option<Vec<u8>>, Error> {
        (**self).kv_get(key)
    }
    fn kv_set(&self, key: &str, value: &[u8]) -> Result<(), Error> {
        (**self).kv_set(key, value)
    }
    fn kv_prefix(&self, prefix: &str) -> Result<Vec<(String, Vec<u8>)>, Error> {
        (**self).kv_prefix(prefix)
    }
    fn seen_all(&self) -> Result<Vec<String>, Error> {
        (**self).seen_all()
    }
    fn seen_add(&self, names: &[String]) -> Result<(), Error> {
        (**self).seen_add(names)
    }
    fn all_entries(&self) -> Result<Vec<Entry>, Error> {
        (**self).all_entries()
    }
    fn flush(&self) -> Result<(), Error> {
        Ok(())
    }
}

impl Persist for MemPersist {
    fn kv_get(&self, key: &str) -> Result<Option<Vec<u8>>, Error> {
        Ok(self.kv.borrow().get(key).cloned())
    }

    fn kv_set(&self, key: &str, value: &[u8]) -> Result<(), Error> {
        self.kv.borrow_mut().insert(key.to_string(), value.to_vec());
        self.note(|| JournalOp::Kv {
            key: key.to_string(),
            value: value.to_vec(),
        });
        Ok(())
    }

    fn kv_prefix(&self, prefix: &str) -> Result<Vec<(String, Vec<u8>)>, Error> {
        Ok(self
            .kv
            .borrow()
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect())
    }

    fn seen_all(&self) -> Result<Vec<String>, Error> {
        Ok(self.seen.borrow().iter().cloned().collect())
    }

    fn seen_add(&self, names: &[String]) -> Result<(), Error> {
        let fresh: Vec<String> = names
            .iter()
            .filter(|n| self.seen.borrow_mut().insert((*n).clone()))
            .cloned()
            .collect();
        if !fresh.is_empty() {
            self.note(|| JournalOp::Seen { names: fresh });
        }
        Ok(())
    }

    fn all_entries(&self) -> Result<Vec<Entry>, Error> {
        let log = self.log.borrow();
        let heads = log.heads();
        Ok(heads
            .iter()
            .flat_map(|(a, (seq, _))| log.range(a, 1, *seq))
            .collect())
    }

    fn flush(&self) -> Result<(), Error> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kibiina_core::{CircleId, EntryClass, EntryId, Epoch, Header, Hlc};

    fn entry(seq: u64, id: u8) -> Entry {
        Entry {
            id: EntryId([id; 32]),
            header: Header {
                circle: CircleId([9; 32]),
                author: DeviceId([1; 32]),
                seq,
                prev: if seq == 1 {
                    None
                } else {
                    Some(EntryId([0; 32]))
                },
                epoch: Epoch(0),
                class: EntryClass::Data,
                hlc: Hlc {
                    wall_ms: 1,
                    counter: 0,
                },
                control_head: None,
                kind: "t.e".into(),
                schema: 1,
            },
            ciphertext: vec![5; 40],
            signature: vec![6; 64],
        }
    }

    #[test]
    fn the_journal_records_each_change_once_and_loading_records_nothing() {
        let mut p = MemPersist::new().with_journal();
        p.append(entry(1, 1)).unwrap();
        p.append(entry(1, 1)).unwrap(); // a duplicate changes nothing
        p.kv_set("circle", b"x").unwrap();
        p.seen_add(&["a".into(), "b".into()]).unwrap();
        p.seen_add(&["a".into()]).unwrap();
        let j = p.take_journal();
        assert_eq!(j.len(), 3);
        assert!(matches!(j[0], JournalOp::Entry { seq: 1, .. }));
        assert!(p.take_journal().is_empty());

        let loaded = MemPersist::from_parts(
            vec![("circle".into(), b"x".to_vec())],
            vec![entry(1, 1)],
            vec!["a".into()],
        )
        .unwrap()
        .with_journal();
        assert!(loaded.take_journal().is_empty());
        assert_eq!(loaded.all_entries().unwrap().len(), 1);
        assert_eq!(loaded.kv_get("circle").unwrap().unwrap(), b"x");
        assert_eq!(loaded.kv_prefix("cir").unwrap().len(), 1);
    }
}
