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

use kibiina_core::hex;

use super::install::{Installed, Installer, Refusal};
use crate::keep::write_atomic;

/// Both words must be in the first page: the script that lets it say it
/// started, and the attribute that asks to be held to it.
pub const START_SCRIPT: &str = "kibiina-start.js";
pub const START_PROMISE: &str = "data-confirms-start";
/// Openings a new version gets to say it started.
pub const STARTS_ALLOWED: u32 = 2;
/// Openings closer together than this count once, so a slow phone and a quick
/// finger on reload do not use up both.
pub const START_GAP_MS: u64 = 20_000;

/// True when this first page promises to say it has started.
pub fn promises_to_confirm(page: &[u8]) -> bool {
    let has = |w: &str| page.windows(w.len()).any(|x| x == w.as_bytes());
    has(START_SCRIPT) && has(START_PROMISE)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    Waiting,
    Started,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Trial {
    pub release: [u8; 32],
    pub version: u64,
    pub starts: u32,
    pub last_ms: u64,
    pub verdict: Verdict,
}

impl Trial {
    fn encode(&self) -> String {
        format!(
            "release {}\nversion {}\nstarts {}\nlast {}\nresult {}\n",
            hex::encode(&self.release),
            self.version,
            self.starts,
            self.last_ms,
            match self.verdict {
                Verdict::Waiting => "waiting",
                Verdict::Started => "started",
                Verdict::Failed => "failed",
            }
        )
    }

    fn decode(text: &str) -> Option<Self> {
        let mut lines = text.strip_suffix('\n')?.split('\n');
        let mut field = |name: &str| lines.next()?.strip_prefix(name)?.strip_prefix(' ');
        let release = hex::decode_array::<32>(field("release")?).ok()?;
        let version = field("version")?.parse().ok()?;
        let starts = field("starts")?.parse().ok()?;
        let last_ms = field("last")?.parse().ok()?;
        let verdict = match field("result")? {
            "waiting" => Verdict::Waiting,
            "started" => Verdict::Started,
            "failed" => Verdict::Failed,
            _ => return None,
        };
        lines.next().is_none().then_some(Self {
            release,
            version,
            starts,
            last_ms,
            verdict,
        })
    }
}

/// What one opening of the first page did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opening {
    /// Nothing to watch: no promise, no earlier version, or it already started.
    NotWatched,
    /// Counted, or too close to the last one to count.
    Watched,
    /// This version used up its openings. The one before runs now.
    WentBack,
}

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
        matches!(
            self.read(inst, &inst.opened.manifest.entry),
            Ok(Some(page)) if promises_to_confirm(&page)
        )
    }

    /// The current version still has to show that it starts. A release is held
    /// to that if it promises, or if the one before it did (a release whose
    /// page is too broken to carry the promise must not escape it).
    pub(super) fn unproven(&self, cur: [u8; 32], prev: [u8; 32]) -> bool {
        let (Some(c), Some(p)) = (self.load(Some(cur)), self.load(Some(prev))) else {
            return false;
        };
        let started = self
            .trial()
            .is_some_and(|t| t.release == cur && t.verdict == Verdict::Started);
        !started && (self.asks(&c) || self.asks(&p))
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
        let mut t = match self.trial() {
            Some(t) if t.release == cur => t,
            _ => Trial {
                release: cur,
                version: self
                    .load(Some(cur))
                    .map_or(0, |i| i.opened.manifest.version),
                starts: 0,
                last_ms: 0,
                verdict: Verdict::Waiting,
            },
        };
        // Either way round: a phone's clock can jump back.
        if t.starts > 0 && now_ms.abs_diff(t.last_ms) < START_GAP_MS {
            return Ok(Opening::Watched);
        }
        if t.starts >= STARTS_ALLOWED {
            t.verdict = Verdict::Failed;
            self.save_trial(&t)?;
            return Ok(Opening::WentBack);
        }
        t.starts += 1;
        t.last_ms = now_ms;
        self.save_trial(&t)?;
        Ok(Opening::Watched)
    }

    /// The page of release `id` says it started. False if that release is not
    /// the one installed. A late word from a version already put aside brings
    /// it back, because it did start.
    pub fn note_started(&self, id: [u8; 32]) -> Result<bool, Refusal> {
        if self.state_on_disk()?.current != Some(id) {
            return Ok(false);
        }
        let version = self.load(Some(id)).map_or(0, |i| i.opened.manifest.version);
        let t = self.trial().filter(|t| t.release == id);
        if t.is_some_and(|t| t.verdict == Verdict::Started) {
            return Ok(true);
        }
        self.save_trial(&Trial {
            release: id,
            version,
            starts: t.map_or(0, |t| t.starts),
            last_ms: t.map_or(0, |t| t.last_ms),
            verdict: Verdict::Started,
        })?;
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
