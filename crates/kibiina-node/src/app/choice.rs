//! What the circle's admin says about circle apps (ADR-0058).
//!
//! ```text
//! app.choice  [ "kibiina-app-choice/1", app name,
//!               publisher fingerprint | null (withdrawn),
//!               [ stopped version ... ] ]
//! ```
//!
//! An admin vouches for a publisher so that one person compares a fingerprint
//! and nobody else has to, stops a version that broke, or withdraws an app. It
//! is an entry like any other: the protocol does not read it (ADR-0004), and
//! it counts here only when its author was an admin when they wrote it.
//!
//! It never replaces a publisher a device already pinned (ADR-0033 point 4).

use std::collections::{BTreeMap, BTreeSet};

use kibiina_core::cbor::{Dec, Enc};
use kibiina_core::entry::EntryClass;
use kibiina_core::error::Error;
use kibiina_core::ids::DeviceId;
use kibiina_core::role::Role;

use super::circle::CirclePin;
use crate::profile::Profile;
use kibiina_release::check_app_name;

pub const KIND_CHOICE: &str = "app.choice";
const MAGIC: &str = "kibiina-app-choice/1";
/// Versions one entry may stop. A publisher ships far fewer broken ones.
const MAX_STOPPED: usize = 64;

/// One thing an admin said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub app: String,
    /// The publisher to take releases from, or `None` to withdraw the app.
    pub publisher: Option<[u8; 32]>,
    /// Versions nobody in the circle should run.
    pub stopped: BTreeSet<u64>,
}

/// Where the circle stands on one app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    /// The newest word on the publisher. `None`: withdrawn.
    pub publisher: Option<[u8; 32]>,
    /// Every version any admin stopped. A stop is never undone.
    pub stopped: BTreeSet<u64>,
    /// The admin who wrote the newest word.
    pub by: DeviceId,
}

impl Choice {
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::new();
        e.array(4).text(MAGIC).text(&self.app);
        match &self.publisher {
            Some(p) => e.bytes(p),
            None => e.null(),
        };
        e.array(self.stopped.len() as u64);
        for v in &self.stopped {
            e.uint(*v);
        }
        e.finish()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let bad = |why| Error::BadEncoding(why);
        let mut d = Dec::new(bytes);
        if d.array()? != 4 || d.text(32)? != MAGIC {
            return Err(bad("not an app choice this version reads"));
        }
        let app = d.text(64)?.to_string();
        check_app_name(&app).map_err(bad)?;
        let publisher = if d.null() {
            None
        } else {
            Some(d.bytes_exact::<32>()?)
        };
        let n = d.array()?;
        if n > MAX_STOPPED as u64 {
            return Err(bad("too many stopped versions"));
        }
        let mut stopped = BTreeSet::new();
        for _ in 0..n {
            let v = d.uint()?;
            // In order and once each, so that one choice has one byte string.
            if stopped.last().is_some_and(|last| v <= *last) {
                return Err(bad("stopped versions out of order"));
            }
            stopped.insert(v);
        }
        d.end()?;
        Ok(Self {
            app,
            publisher,
            stopped,
        })
    }
}

impl Profile {
    /// Say something about an app, as an admin.
    pub fn app_choose(&mut self, choice: &Choice) -> Result<(), Error> {
        check_app_name(&choice.app).map_err(Error::BadEncoding)?;
        if choice.stopped.len() > MAX_STOPPED {
            return Err(Error::Refused("too many stopped versions"));
        }
        if !self.is_admin() {
            return Err(Error::NotPermitted);
        }
        self.write_entry(EntryClass::Data, KIND_CHOICE, &choice.encode())?;
        Ok(())
    }

    /// The publisher an admin of this circle named for `app`: with `chosen`,
    /// or with no choice written, with `app.pin` (ADR-0067). `None` when no
    /// admin has, when admins disagree, or when the app was withdrawn.
    pub fn app_named_publisher(
        &self,
        app: &str,
        chosen: Option<&Chosen>,
    ) -> Result<Option<[u8; 32]>, Error> {
        if let Some(chosen) = chosen {
            return Ok(chosen.publisher);
        }
        Ok(match self.app_circle_pin(app, &self.app_changes()?)? {
            CirclePin::Is(publisher) => Some(publisher),
            CirclePin::None | CirclePin::Differ => None,
        })
    }

    /// Where the circle stands on every app an admin has spoken about.
    pub fn app_choices(&self) -> Result<BTreeMap<String, Chosen>, Error> {
        let c = self.need_circle()?;
        let members = &c.state().members;
        let mut out: BTreeMap<String, Chosen> = BTreeMap::new();
        for e in c.valid_replay() {
            if e.header.class != EntryClass::Data || e.header.kind != KIND_CHOICE {
                continue;
            }
            let admin = members
                .get(&e.header.author)
                .and_then(|m| m.role_at(e.header.seq))
                == Some(Role::Admin);
            if !admin {
                continue;
            }
            let Some(choice) = c.log().payload(&e.id).and_then(|p| Choice::decode(p).ok()) else {
                continue;
            };
            let at = out.entry(choice.app).or_insert_with(|| Chosen {
                publisher: None,
                stopped: BTreeSet::new(),
                by: e.header.author,
            });
            at.publisher = choice.publisher;
            at.by = e.header.author;
            at.stopped.extend(choice.stopped);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_reads_back_and_junk_does_not() {
        for publisher in [None, Some([7u8; 32])] {
            let c = Choice {
                app: "dairy".into(),
                publisher,
                stopped: [3, 9].into(),
            };
            assert_eq!(Choice::decode(&c.encode()).unwrap(), c);
        }
        let good = Choice {
            app: "dairy".into(),
            publisher: None,
            stopped: BTreeSet::new(),
        }
        .encode();
        for cut in 0..good.len() {
            assert!(Choice::decode(&good[..cut]).is_err(), "{cut}");
        }
        let mut long = good.clone();
        long.push(0);
        assert!(Choice::decode(&long).is_err());
        let mut e = Enc::new();
        e.array(4).text(MAGIC).text("../x").null().array(0);
        assert!(Choice::decode(&e.finish()).is_err());
    }
}
