//! A circle as one replica sees it: the log plus what the control log means.
//!
//! [`Circle`] stores entries with the ingest checks, keeps the membership state
//! up to date, and answers which entries count. Check 6 is a verdict, not a
//! refusal: an entry that fails it is kept as evidence and never counted. Refusing
//! at the door looks safe but is not. Whether a removal is itself valid can
//! depend on a control entry that has not arrived yet (two admins removing each
//! other, S19), so a replica that refused early could end with a different
//! circle from one that heard the same entries in another order.

use std::collections::BTreeMap;

use crate::crypto::{Aead, Hasher};
use crate::entry::{Entry, EntryClass};
use crate::error::Error;
use crate::ids::{CircleId, DeviceId, EntryId, Epoch};
use crate::log::{AllowAll, Crypto, Ingested, LABEL_STATE_HASH, Log};
use crate::membership::{ControlState, Status, Weight, evaluate_control};

/// What a replica keeps of entries that do not count (G-022, ADR-0022).
///
/// Per author: heartbeats from a role that may write nothing else, and entries
/// by a removed, demoted or wrongly-roled member (a year of daily heartbeats
/// is 365). For authors that no `member.add` has named yet, one limit for all
/// of them together: a new device's entries can reach a replica before the
/// entry that adds it, so that one is generous (about a year of the farm's
/// history). Entries an author may write are never limited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    pub uncounted_entries: u64,
    pub uncounted_bytes: u64,
    pub unknown_entries: u64,
    pub unknown_bytes: u64,
}

impl Default for Quota {
    fn default() -> Self {
        Self {
            uncounted_entries: 4_096,
            uncounted_bytes: 2 << 20,
            unknown_entries: 20_000,
            unknown_bytes: 16 << 20,
        }
    }
}

/// How much one author's stored entries add up to, for `status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AuthorUse {
    pub entries: u64,
    pub bytes: u64,
    /// The part that does not count: not allowed, or only a heartbeat.
    pub uncounted_entries: u64,
    pub uncounted_bytes: u64,
    /// Entries refused since this replica started because of the limit.
    pub refused: u64,
}

/// A rough size on the wire: sealed payload, signature, and the header.
fn weight_bytes(e: &Entry) -> u64 {
    (e.ciphertext.len() + e.signature.len() + e.header.kind.len() + 128) as u64
}

pub struct Circle {
    log: Log,
    state: ControlState,
    /// Uncounted weight held per author, and for authors not yet added.
    uncounted: BTreeMap<DeviceId, (u64, u64)>,
    unknown: (u64, u64),
    refused: BTreeMap<DeviceId, u64>,
    quota: Quota,
    /// The control state changed since `uncounted` was worked out.
    usage_stale: bool,
    /// Greater than zero inside [`Circle::batch`]: control entries are counted
    /// but the state is rebuilt once at the end.
    batching: u32,
    stale: bool,
    rebuilds: u64,
}

impl Circle {
    pub fn new(circle: CircleId) -> Self {
        let log = Log::new(circle);
        let state = evaluate_control(&log);
        Self {
            log,
            state,
            uncounted: BTreeMap::new(),
            unknown: (0, 0),
            refused: BTreeMap::new(),
            quota: Quota::default(),
            usage_stale: false,
            batching: 0,
            stale: false,
            rebuilds: 0,
        }
    }

    /// Change what this replica keeps of entries that do not count. Tests use
    /// it to hit the limits quickly.
    pub fn set_quota(&mut self, quota: Quota) {
        self.quota = quota;
    }

    /// How many times the membership state was rebuilt. For tests and
    /// measurements: a batch should cost one.
    pub fn rebuilds(&self) -> u64 {
        self.rebuilds
    }

    /// Ingest many entries and rebuild the state once at the end, not after
    /// every control entry. Rebuilding is not cheap (it replays the whole
    /// control log), so a flood of control entries from throwaway keys made
    /// every sync and every start cost more than the last (G-173). The state
    /// must not be read inside `f`. The per-author limit is not applied inside
    /// a batch (the state it needs is out of date); the counts are worked out
    /// again from the log afterwards.
    pub fn batch<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.batching += 1;
        let out = f(self);
        self.batching -= 1;
        if self.batching == 0 && self.stale {
            self.rebuild();
            self.stale = false;
            self.usage_stale = true;
        }
        out
    }

    /// Rebuild the state now, or note that it is due when a batch ends.
    fn rejudge(&mut self) {
        self.usage_stale = true;
        if self.batching > 0 {
            self.stale = true;
        } else {
            self.rebuild();
        }
    }

    fn rebuild(&mut self) {
        self.state = evaluate_control(&self.log);
        self.rebuilds += 1;
    }

    pub fn id(&self) -> CircleId {
        self.log.circle()
    }

    pub fn log(&self) -> &Log {
        &self.log
    }

    pub fn state(&self) -> &ControlState {
        &self.state
    }

    pub fn ingest_bytes(
        &mut self,
        crypto: &Crypto,
        now_ms: u64,
        bytes: &[u8],
    ) -> Result<Ingested, Error> {
        let entry = crate::codec::decode_entry(bytes, crypto.hasher)?;
        self.ingest(crypto, now_ms, entry)
    }

    pub fn ingest(
        &mut self,
        crypto: &Crypto,
        now_ms: u64,
        entry: Entry,
    ) -> Result<Ingested, Error> {
        // A data entry matters here too when a control entry names it as its
        // head: the control entry is then invalid, not waiting (found by fuzzing).
        let control =
            entry.header.class == EntryClass::Control || self.state.awaited.contains(&entry.id);
        self.within_quota(&entry)?;
        let (weight, bytes, author) = (
            self.state.weight(&entry.header),
            weight_bytes(&entry),
            entry.header.author,
        );
        let outcome = self.log.ingest(crypto, &AllowAll, now_ms, entry)?;
        if outcome != Ingested::Duplicate {
            if control {
                self.rejudge();
            } else if self.batching > 0 {
                self.usage_stale = true;
            } else if !self.usage_stale {
                self.add_weight(weight, author, bytes);
            }
        }
        Ok(outcome)
    }

    fn add_weight(&mut self, weight: Weight, author: DeviceId, bytes: u64) {
        let slot = match weight {
            Weight::Counts => return,
            Weight::Unknown => &mut self.unknown,
            Weight::Light | Weight::Dead => self.uncounted.entry(author).or_default(),
        };
        slot.0 += 1;
        slot.1 += bytes;
    }

    /// Work out what each author's entries that do not count add up to, from
    /// the entries held and the control state now.
    fn recount(&mut self) {
        self.uncounted.clear();
        self.unknown = (0, 0);
        let authors: Vec<DeviceId> = self.log.authors().copied().collect();
        for a in authors {
            for e in self.log.chain(&a) {
                let w = self.state.weight(&e.header);
                let slot = match w {
                    Weight::Counts => continue,
                    Weight::Unknown => &mut self.unknown,
                    Weight::Light | Weight::Dead => self.uncounted.entry(a).or_default(),
                };
                slot.0 += 1;
                slot.1 += weight_bytes(e);
            }
        }
        self.usage_stale = false;
    }

    /// Refuse a new entry whose author has used up what this replica keeps of
    /// entries that do not count (G-022). Never applied to entries the author
    /// may write, so an honest circle never meets it. An entry already held is
    /// let through to the usual duplicate and fork checks.
    fn within_quota(&mut self, entry: &Entry) -> Result<(), Error> {
        let h = &entry.header;
        if h.seq <= self.log.head_seq(&h.author) {
            return Ok(());
        }
        if self.batching > 0 {
            return Ok(());
        }
        if self.usage_stale {
            self.recount();
        }
        let (used, max_entries, max_bytes) = match self.state.weight(h) {
            Weight::Counts => return Ok(()),
            Weight::Unknown => (
                self.unknown,
                self.quota.unknown_entries,
                self.quota.unknown_bytes,
            ),
            Weight::Light | Weight::Dead => (
                self.uncounted.get(&h.author).copied().unwrap_or_default(),
                self.quota.uncounted_entries,
                self.quota.uncounted_bytes,
            ),
        };
        if used.0 >= max_entries || used.1 + weight_bytes(entry) > max_bytes {
            *self.refused.entry(h.author).or_default() += 1;
            return Err(Error::OverQuota { author: h.author });
        }
        Ok(())
    }

    /// What each author's stored entries add up to. Worked out fresh, so it is
    /// for `status`, not for every ingest.
    pub fn storage_report(&self) -> BTreeMap<DeviceId, AuthorUse> {
        let mut out = BTreeMap::new();
        for a in self.log.authors() {
            let mut u = AuthorUse::default();
            for e in self.log.chain(a) {
                let b = weight_bytes(e);
                u.entries += 1;
                u.bytes += b;
                if self.state.weight(&e.header) != Weight::Counts {
                    u.uncounted_entries += 1;
                    u.uncounted_bytes += b;
                }
            }
            u.refused = self.refused.get(a).copied().unwrap_or(0);
            out.insert(*a, u);
        }
        out
    }

    /// Learn an epoch key. Pending payloads open, and control entries among
    /// them change the state.
    pub fn add_epoch_key(&mut self, aead: &dyn Aead, epoch: Epoch, key: [u8; 32]) -> Vec<EntryId> {
        let opened = self.log.add_epoch_key(aead, epoch, key);
        if !opened.is_empty() {
            self.rejudge();
        }
        opened
    }

    /// How an entry stands. None if we do not hold it.
    pub fn status(&self, id: &EntryId) -> Option<Status> {
        let e = self.log.get(id)?;
        Some(self.status_of(e))
    }

    fn status_of(&self, e: &Entry) -> Status {
        match e.header.class {
            EntryClass::Control => self
                .state
                .status
                .get(&e.id)
                .copied()
                .unwrap_or(Status::Pending("not judged yet")),
            EntryClass::Data => self.state.judge(&e.header),
        }
    }

    /// The history that counts, in replay order.
    pub fn valid_replay(&self) -> Vec<&Entry> {
        self.log
            .replay()
            .into_iter()
            .filter(|e| self.status_of(e) == Status::Valid)
            .collect()
    }

    /// The last `n` entries of [`Circle::valid_replay`] that `keep` accepts, and
    /// how many it accepts in all. A list view shows a screenful, so it should
    /// not put the whole history in order to get it (G-090).
    pub fn newest_valid(&self, n: usize, keep: impl Fn(&Entry) -> bool) -> (usize, Vec<&Entry>) {
        let mut all: Vec<&Entry> = self
            .log
            .authors()
            .flat_map(|a| self.log.chain(a))
            .filter(|e| keep(e) && self.status_of(e) == Status::Valid)
            .collect();
        let total = all.len();
        if n < total {
            if n > 0 {
                all.select_nth_unstable_by_key(total - n, |e| e.order_key());
            }
            all.drain(..total - n);
        }
        all.sort_by_key(|e| e.order_key());
        (total, all)
    }

    /// Hash over the ids of the entries that count. Two replicas with equal
    /// hashes agree on the history and on who was allowed to write it.
    pub fn state_hash(&self, hasher: &dyn Hasher) -> [u8; 32] {
        let valid = self.valid_replay();
        let parts: Vec<&[u8]> = valid.iter().map(|e| e.id.0.as_slice()).collect();
        hasher.hash(LABEL_STATE_HASH, &parts)
    }
}
