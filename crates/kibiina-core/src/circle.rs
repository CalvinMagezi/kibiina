//! A circle as one replica sees it: the log plus what the control log means.
//!
//! [`Circle`] stores entries with the ingest checks, keeps the membership state
//! up to date, and answers which entries count. Check 6 is a verdict, not a
//! refusal: an entry that fails it is kept as evidence and never counted. Refusing
//! at the door looks safe but is not. Whether a removal is itself valid can
//! depend on a control entry that has not arrived yet (two admins removing each
//! other, S19), so a replica that refused early could end with a different
//! circle from one that heard the same entries in another order.

use crate::crypto::{Aead, Hasher};
use crate::entry::{Entry, EntryClass};
use crate::error::Error;
use crate::ids::{CircleId, EntryId, Epoch};
use crate::log::{AllowAll, Crypto, Ingested, LABEL_STATE_HASH, Log};
use crate::membership::{ControlState, Status, evaluate_control};

pub struct Circle {
    log: Log,
    state: ControlState,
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
            batching: 0,
            stale: false,
            rebuilds: 0,
        }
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
    /// must not be read inside `f`.
    pub fn batch<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.batching += 1;
        let out = f(self);
        self.batching -= 1;
        if self.batching == 0 && self.stale {
            self.rebuild();
            self.stale = false;
        }
        out
    }

    /// Rebuild the state now, or note that it is due when a batch ends.
    fn rejudge(&mut self) {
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
        let outcome = self.log.ingest(crypto, &AllowAll, now_ms, entry)?;
        if control && outcome != Ingested::Duplicate {
            self.rejudge();
        }
        Ok(outcome)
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

    /// Hash over the ids of the entries that count. Two replicas with equal
    /// hashes agree on the history and on who was allowed to write it.
    pub fn state_hash(&self, hasher: &dyn Hasher) -> [u8; 32] {
        let valid = self.valid_replay();
        let parts: Vec<&[u8]> = valid.iter().map(|e| e.id.0.as_slice()).collect();
        hasher.hash(LABEL_STATE_HASH, &parts)
    }
}
