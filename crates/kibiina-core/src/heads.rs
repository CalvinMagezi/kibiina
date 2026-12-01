//! Heads: the newest entry a replica holds for each author. Sync compares
//! heads to learn what to ask for. See `spec/04-sync.md`.

use std::collections::BTreeMap;

use crate::ids::{DeviceId, EntryId};

/// A range of one author's log that the other side has and we lack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Want {
    pub author: DeviceId,
    pub first_seq: u64,
    pub last_seq: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Heads(BTreeMap<DeviceId, (u64, EntryId)>);

impl Heads {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record that we hold `author`'s log up to `seq`, whose head is `id`.
    /// Ignores a lower or equal seq, so it is safe to call out of order.
    pub fn observe(&mut self, author: DeviceId, seq: u64, id: EntryId) {
        let current = self.0.get(&author).map_or(0, |(s, _)| *s);
        if seq > current {
            self.0.insert(author, (seq, id));
        }
    }

    pub fn get(&self, author: &DeviceId) -> Option<(u64, EntryId)> {
        self.0.get(author).copied()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&DeviceId, &(u64, EntryId))> {
        self.0.iter()
    }

    /// What `other` has that we do not, as ranges to request. Authors come
    /// out in key order, so the answer is deterministic.
    pub fn wants_from(&self, other: &Heads) -> Vec<Want> {
        let mut out = Vec::new();
        for (author, (their_seq, _)) in other.0.iter() {
            let ours = self.0.get(author).map_or(0, |(s, _)| *s);
            if *their_seq > ours {
                out.push(Want {
                    author: *author,
                    first_seq: ours + 1,
                    last_seq: *their_seq,
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(n: u8) -> DeviceId {
        DeviceId([n; 32])
    }
    fn e(n: u8) -> EntryId {
        EntryId([n; 32])
    }

    #[test]
    fn observe_only_moves_forward() {
        let mut h = Heads::new();
        h.observe(d(1), 5, e(5));
        h.observe(d(1), 3, e(3));
        assert_eq!(h.get(&d(1)), Some((5, e(5))));
    }

    #[test]
    fn wants_cover_gaps_and_new_authors() {
        let mut ours = Heads::new();
        ours.observe(d(1), 2, e(2));
        let mut theirs = Heads::new();
        theirs.observe(d(1), 5, e(5));
        theirs.observe(d(2), 3, e(30));
        let wants = ours.wants_from(&theirs);
        assert_eq!(
            wants,
            vec![
                Want {
                    author: d(1),
                    first_seq: 3,
                    last_seq: 5
                },
                Want {
                    author: d(2),
                    first_seq: 1,
                    last_seq: 3
                },
            ]
        );
    }

    #[test]
    fn nothing_wanted_when_equal_or_ahead() {
        let mut ours = Heads::new();
        ours.observe(d(1), 5, e(5));
        let mut theirs = Heads::new();
        theirs.observe(d(1), 5, e(5));
        assert!(ours.wants_from(&theirs).is_empty());
        assert!(Heads::new().wants_from(&Heads::new()).is_empty());
    }
}
