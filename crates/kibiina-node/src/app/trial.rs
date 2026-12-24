//! Did the new version start? (ADR-0048, G-233.)
//!
//! A release whose first page carries the marker below promises to say when it
//! has started. After an update the server counts the times that page is
//! opened. If two openings pass and the page never said it started, the next
//! opening puts that version aside and runs the one before, with no signal and
//! nobody to call.
//!
//! The record is one small file, `<app>/trial`, written only by the server.
//! The `state` file keeps its format: a version that failed is applied on top
//! of it at every read, and written into it by the next install.

use std::fs;

pub use kibiina_release::trial::{
    Opening, START_GAP_MS, START_PROMISE, START_SCRIPT, STARTS_ALLOWED, promises_to_confirm,
};
use kibiina_release::trial::{Trial, Verdict, count_opening, started, unproven};

use super::install::{Installed, Installer, Refusal};
use crate::keep::write_atomic;

impl Installer {
    /// A damaged record is no record: it can then neither confirm nor condemn.
    pub(super) fn trial(&self) -> Option<Trial> {
        Trial::decode(&fs::read_to_string(self.dir().join("trial")).ok()?)
    }

    fn save_trial(&self, t: &Trial) -> Result<(), Refusal> {
        write_atomic(&self.dir().join("trial"), t.encode().as_bytes())
            .map_err(|e| Refusal::Disk(format!("{e:?}")))
    }

    fn asks(&self, inst: &Installed) -> bool {
        // The sealed shell says "started" itself when the app first shows a
        // screen, so every sealed version is held to it (ADR-0068).
        if inst.opened.manifest.sealed() {
            return true;
        }
        matches!(
            self.read(inst, &inst.opened.manifest.entry),
            Ok(Some(page)) if promises_to_confirm(&page)
        )
    }

    /// The current version still has to show that it starts (see [`unproven`]).
    pub(super) fn unproven(&self, cur: [u8; 32], prev: [u8; 32]) -> bool {
        let (Some(c), Some(p)) = (self.load(Some(cur)), self.load(Some(prev))) else {
            return false;
        };
        unproven(self.trial().as_ref(), cur, self.asks(&c), self.asks(&p))
    }

    /// The first page is being opened. `now_ms` is the device's clock.
    pub fn note_opening(&self, now_ms: u64) -> Result<Opening, Refusal> {
        let s = self.state()?;
        let (Some(cur), Some(prev)) = (s.current, s.previous) else {
            return Ok(Opening::NotWatched);
        };
        if !self.unproven(cur, prev) {
            return Ok(Opening::NotWatched);
        }
        let version = self
            .load(Some(cur))
            .map_or(0, |i| i.opened.manifest.version);
        let (record, what) = count_opening(self.trial(), cur, version, now_ms);
        if let Some(t) = record {
            self.save_trial(&t)?;
        }
        Ok(what)
    }

    /// The page of release `id` says it started. False if that release is not
    /// the one installed. A late word from a version already put aside brings
    /// it back, because it did start.
    pub fn note_started(&self, id: [u8; 32]) -> Result<bool, Refusal> {
        if self.state_on_disk()?.current != Some(id) {
            return Ok(false);
        }
        let version = self.load(Some(id)).map_or(0, |i| i.opened.manifest.version);
        if let Some(t) = started(self.trial(), id, version) {
            self.save_trial(&t)?;
        }
        Ok(true)
    }

    /// True when this device is running an older version than one it put
    /// aside, so the worker of the bad one should be replaced at once.
    pub(super) fn went_back(&self, inst: &Installed) -> Result<bool, Refusal> {
        let s = self.state()?;
        // A version a key change took out is bad in the same way.
        Ok(s.taken_out.is_some() || s.aside_above(inst.opened.manifest.version))
    }

    /// The version that did not start on this device, while nothing newer has
    /// taken its place.
    pub fn failed_to_start(&self) -> Result<Option<u64>, Refusal> {
        let Some(t) = self.trial().filter(|t| t.verdict == Verdict::Failed) else {
            return Ok(None);
        };
        let now = self.current()?.map_or(0, |i| i.opened.manifest.version);
        Ok((now < t.version).then_some(t.version))
    }
}
