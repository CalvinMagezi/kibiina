//! What the guard knows about one app on one browser, and what it decides.
//!
//! The service worker keeps four small things between runs: the state text
//! (the same words the native installer writes), the trial text (did the new
//! version start), and the signed bytes of the releases it may run. It loads
//! them into a [`Book`], asks a question, and writes back what changed. Every
//! rule comes from `kibiina-release`, so a browser and a phone running the
//! native installer judge a release the same way.

use kibiina_core::hex;
use kibiina_release::check_app_name;
use kibiina_release::release::{Carried, Opened, SignedRelease};
use kibiina_release::rules::{Refusal, State};
use kibiina_release::trial::{Opening, Trial, Verdict, count_opening, started, unproven};

/// A release the guard holds: its checked manifest and the bytes to keep.
#[derive(Debug, Clone)]
pub struct Held {
    pub opened: Opened,
    pub signed: Vec<u8>,
}

impl Held {
    /// Read stored bytes, checking both signatures again. `None` for anything
    /// that does not check out, so a swapped copy in storage is not served.
    pub fn read(signed: &[u8]) -> Option<Self> {
        let opened = SignedRelease::decode(signed).ok()?.open().ok()??;
        Some(Self {
            opened,
            signed: signed.to_vec(),
        })
    }
}

/// What a feed from the host amounts to.
#[derive(Debug)]
pub enum Offer {
    /// Newer, signed by the pinned publisher: fetch its files.
    Take(Box<Held>),
    Refused(Refusal),
}

/// The answer to a feed, and whether the key changes in it moved the pin (in
/// which case the state must be written whatever else happened).
#[derive(Debug)]
pub struct Offered {
    pub offer: Offer,
    pub moved: bool,
    pub forked: bool,
}

pub struct Book {
    app: String,
    state: State,
    trial: Option<Trial>,
    held: Vec<Held>,
}

impl Book {
    /// `state` and `trial` are what was stored before (empty on a new device),
    /// `held` the signed bytes of every release still stored. `pin` is the
    /// fingerprint built into the guard: it counts only until something is
    /// stored, so a changed guard cannot move a browser to another publisher.
    pub fn open(
        app: &str,
        pin: [u8; 32],
        state: &str,
        trial: &str,
        held: &[Vec<u8>],
    ) -> Result<Self, &'static str> {
        check_app_name(app)?;
        let mut state = if state.is_empty() {
            State::default()
        } else {
            State::decode(state).ok_or("the guard's stored state is not valid")?
        };
        // Pinned from the start, so a browser that is new after a key change
        // follows the change the same way an old one does.
        if state.pin.is_none() {
            state.pin = Some(pin);
        }
        Ok(Self {
            app: app.to_string(),
            state,
            // A damaged record is no record: it neither confirms nor condemns.
            trial: Trial::decode(trial),
            held: held.iter().filter_map(|b| Held::read(b)).collect(),
        })
    }

    pub fn state_text(&self) -> String {
        self.state.encode()
    }

    pub fn trial_text(&self) -> String {
        self.trial.map_or(String::new(), |t| t.encode())
    }

    /// A stored release the current state still lets run.
    fn load(&self, s: &State, id: Option<[u8; 32]>) -> Option<&Held> {
        let id = id?;
        self.held.iter().find(|h| {
            h.opened.id == id
                && s.trusts(h.opened.identity.fingerprint(), h.opened.manifest.version)
        })
    }

    /// The state as it stands: a version that did not start is put aside and
    /// the one before runs (ADR-0048).
    fn effective(&self) -> State {
        let mut s = self.state.clone();
        if let Some(t) = self
            .trial
            .filter(|t| t.verdict == Verdict::Failed && s.current == Some(t.release))
        {
            if self.load(&s, s.previous).is_some() {
                s.go_back(t.version);
            }
        }
        s
    }

    /// The release to serve, if any.
    pub fn running(&self) -> Option<&Held> {
        let s = self.effective();
        self.load(&s, s.current)
    }

    /// The release to go back to, if any.
    pub fn before(&self) -> Option<&Held> {
        let s = self.effective();
        self.load(&s, s.previous)
    }

    /// The version a failed start or a key change took out, while nothing
    /// newer has taken its place.
    pub fn taken_out(&self) -> Option<u64> {
        let s = self.effective();
        let now = self.running().map_or(0, |h| h.opened.manifest.version);
        s.taken_out.or_else(|| {
            self.trial
                .filter(|t| t.verdict == Verdict::Failed && now < t.version)
                .map(|t| t.version)
        })
    }

    /// Judge what the host offers: `feed` is a carried file with no files in
    /// it (the signed release and the publisher's key changes).
    pub fn offer(&mut self, feed: &[u8]) -> Offered {
        let feed = match Carried::decode(feed) {
            Ok(f) => f,
            Err(e) => {
                return Offered {
                    offer: Offer::Refused(Refusal::Damaged(format!("{e:?}"))),
                    moved: false,
                    forked: false,
                };
            }
        };
        let held: Vec<Opened> = self.held.iter().map(|h| h.opened.clone()).collect();
        let applied = self.state.apply_changes(&self.app, &feed.changes, |id| {
            held.iter().find(|o| o.id == *id).cloned()
        });
        let offer = match feed.release.open() {
            Err(e) => Offer::Refused(Refusal::Damaged(format!("{e:?}"))),
            Ok(None) => Offer::Refused(Refusal::Damaged("a signature does not verify".into())),
            Ok(Some(opened)) => match self.effective().judge(&self.app, &opened, None) {
                Ok(_) => Offer::Take(Box::new(Held {
                    opened,
                    signed: feed.release.encode(),
                })),
                Err(r) => Offer::Refused(r),
            },
        };
        Offered {
            offer,
            moved: applied.moved.is_some(),
            forked: applied.forked,
        }
    }

    /// Make `signed` the running version. The caller has stored every file of
    /// it and checked each one. `current_asks` and `previous_asks` say whether
    /// the first page of the running version and of the one before promise to
    /// say they started (ADR-0048).
    pub fn switch(
        &mut self,
        signed: &[u8],
        current_asks: bool,
        previous_asks: bool,
    ) -> Result<u64, Refusal> {
        let held = Held::read(signed)
            .ok_or_else(|| Refusal::Damaged("a signature does not verify".into()))?;
        let mut s = self.effective();
        s.judge(&self.app, &held.opened, None)?;
        // A version that never showed it starts does not replace one that did.
        let keep_older = match (s.current, s.previous) {
            (Some(cur), Some(_)) => unproven(self.trial.as_ref(), cur, current_asks, previous_asks),
            _ => false,
        };
        s.switch_to(&held.opened, false, keep_older);
        self.state = s;
        let version = held.opened.manifest.version;
        self.held.retain(|h| h.opened.id != held.opened.id);
        self.held.push(held);
        Ok(version)
    }

    /// Go back to the version before. The one left is put aside, so it does not
    /// come straight back, but a newer one is taken.
    pub fn rollback(&mut self) -> Result<u64, Refusal> {
        let s = self.effective();
        let back = self
            .load(&s, s.previous)
            .map(|h| h.opened.manifest.version)
            .ok_or(Refusal::NothingBefore)?;
        let left = self
            .load(&s, s.current)
            .map_or(0, |h| h.opened.manifest.version);
        let mut s = s;
        s.go_back(left);
        self.state = s;
        Ok(back)
    }

    /// The app's first page is being opened.
    pub fn opening(&mut self, now_ms: u64, current_asks: bool, previous_asks: bool) -> Opening {
        let s = self.effective();
        let (Some(cur), Some(_)) = (s.current, s.previous) else {
            return Opening::NotWatched;
        };
        if !unproven(self.trial.as_ref(), cur, current_asks, previous_asks) {
            return Opening::NotWatched;
        }
        let version = self
            .load(&s, Some(cur))
            .map_or(0, |h| h.opened.manifest.version);
        let (record, what) = count_opening(self.trial, cur, version, now_ms);
        if record.is_some() {
            self.trial = record;
        }
        what
    }

    /// The page of release `id` (hex) says it started. A late word from a
    /// version already put aside brings it back, because it did start.
    pub fn started(&mut self, id: &str) -> bool {
        let Ok(id) = hex::decode_array::<32>(id) else {
            return false;
        };
        if self.state.current != Some(id) {
            return false;
        }
        let version = self
            .held
            .iter()
            .find(|h| h.opened.id == id)
            .map_or(0, |h| h.opened.manifest.version);
        if let Some(t) = started(self.trial, id, version) {
            self.trial = Some(t);
        }
        true
    }
}
