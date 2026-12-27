//! Devices of one circle do not all update on the same day (ADR-0066). A build
//! used to skip a record it could not read and say nothing, so a person saw an
//! older version of a file and trusted it (G-282). Now it says which device
//! wrote what it cannot read.

use kibiina_core::cbor::Dec;
use kibiina_core::circle::Circle;
use kibiina_core::entry::{Entry, EntryClass};
use kibiina_core::error::Error;
use kibiina_core::membership::{Control, Status};
use kibiina_core::role::{KIND_HEARTBEAT, Role};

use crate::profile::Profile;
use crate::road::KIND_HUB_SECRET;

/// Kinds that start with these belong to Kibiina. A new kind of record from
/// Kibiina takes one of them, so that older builds can tell (spec 03).
const OURS: [&str; 3] = ["kibiina.", "keep.", "app."];

/// Every kind of record Kibiina writes. Spelled out here, not taken from the
/// modules that write them: the browser build leaves those out, and it must
/// still not call their records newer. A test keeps the two lists the same.
const KNOWN: [&str; 13] = [
    "keep.file",
    "keep.gone",
    "keep.big",
    "keep.over",
    "keep.retired",
    KIND_RELEASE,
    "app.key",
    "app.pin",
    "app.choice",
    "kibiina.name",
    "kibiina.place",
    "kibiina.db.home",
    "kibiina.db.snapshot",
];
const KIND_RELEASE: &str = "app.release";

/// The newest record layout each family of kinds is read as.
const KEEP_LAYOUT: u32 = 2;

fn known(kind: &str) -> bool {
    KNOWN.contains(&kind) || [KIND_HEARTBEAT, KIND_HUB_SECRET].contains(&kind)
}

/// Whether `kind` is one an app may not take for its own records.
pub(crate) fn reserved(kind: &str) -> bool {
    OURS.iter().any(|p| kind.starts_with(p)) && !known(kind)
}

/// Whether a data record was written in a way this build does not know.
fn newer_record(kind: &str, payload: &[u8]) -> bool {
    if reserved(kind) {
        return true;
    }
    if kind.starts_with("keep.") {
        return payload
            .strip_prefix(b"keep/")
            .and_then(|rest| rest.split(|b| *b == b'\n').next())
            .and_then(|n| std::str::from_utf8(n).ok()?.parse::<u32>().ok())
            .is_some_and(|n| n > KEEP_LAYOUT);
    }
    if kind == KIND_RELEASE {
        let mut d = Dec::new(payload);
        return d.array().is_ok()
            && d.text(64)
                .is_ok_and(|m| m.starts_with("kibiina-app-entry/") && m != "kibiina-app-entry/1");
    }
    false
}

/// Whether this build cannot read an entry that another could have written.
fn unreadable_here(c: &Circle, e: &Entry) -> bool {
    let h = &e.header;
    let Some(payload) = c.log().payload(&e.id) else {
        return false; // no key yet, which is said elsewhere
    };
    match h.class {
        // Only an admin's: anyone else's control entry never counts anyway.
        EntryClass::Control => {
            c.state()
                .members
                .get(&h.author)
                .is_some_and(|m| m.current_role() == Role::Admin)
                && Control::decode(&h.kind, payload).is_err()
        }
        EntryClass::Data => {
            (reserved(&h.kind) || h.kind.starts_with("keep.") || h.kind == KIND_RELEASE)
                && c.status(&e.id) == Some(Status::Valid)
                && newer_record(&h.kind, payload)
        }
    }
}

/// Refuses a kind that belongs to Kibiina, when an app writes its own record.
pub(crate) fn own_kind(kind: &str) -> Result<(), Error> {
    if reserved(kind) {
        return Err(Error::Refused(
            "kinds that start with kibiina., keep. or app. belong to Kibiina: pick another, such as farm.note",
        ));
    }
    Ok(())
}

impl Profile {
    /// The names of the devices that wrote something this build cannot read,
    /// which in practice means they run a newer one.
    pub fn newer_writers(&self) -> Result<Vec<String>, Error> {
        let c = self.need_circle()?;
        let me = self.device_id();
        let mut names = Vec::new();
        for author in c.log().authors().filter(|a| **a != me) {
            if c.log().chain(author).iter().any(|e| unreadable_here(c, e)) {
                names.push(
                    c.state()
                        .members
                        .get(author)
                        .map_or_else(|| "an unknown device".to_string(), |m| m.label.clone()),
                );
            }
        }
        names.sort();
        Ok(names)
    }

    /// The sentence to show a person, when there is one to say.
    pub fn newer_note(&self) -> Result<Option<String>, Error> {
        let names = self.newer_writers()?;
        Ok((!names.is_empty()).then(|| {
            format!(
                "{} wrote with a newer Kibiina than this one, so some of it is not shown here. Update Kibiina on this device.",
                names.join(", ")
            )
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_a_newer_build_would_write_is_called_newer() {
        for (kind, payload) in [
            ("keep.file", &b"keep/3\npath a\n"[..]),
            ("keep.big", b"keep/17\n"),
            ("keep.folder", b""),
            ("app.permissions", b"x"),
            ("kibiina.presence", b""),
        ] {
            assert!(newer_record(kind, payload), "{kind}");
        }
        for (kind, payload) in [
            ("keep.file", &b"keep/2\npath a\n"[..]),
            ("keep.gone", b"keep/1\npath a\n"),
            // Damaged is not newer.
            ("keep.file", b"nonsense"),
            ("keep.over", b"keep/1\n"),
            ("farm.note", b"keep/9\n"),
            ("kibiina.heartbeat", b""),
            ("app.release", b"nonsense"),
        ] {
            assert!(!newer_record(kind, payload), "{kind}");
        }
    }

    #[cfg(all(feature = "native", feature = "pq-checkpoint"))]
    #[test]
    fn every_kind_this_build_writes_is_one_it_knows() {
        use crate::app::{KIND_CHOICE, KIND_KEY_CHANGE, KIND_PIN, KIND_RELEASE as RELEASE};
        use crate::db::{KIND_HOME, KIND_SNAPSHOT};
        use crate::keep::{KIND_FILE, KIND_GONE};
        use crate::keep_big::KIND_BIG;
        use crate::keep_history::{KIND_OVER, KIND_RETIRED};
        use crate::people::{KIND_NAME, KIND_PLACE};
        for kind in [
            KIND_NAME,
            KIND_PLACE,
            KIND_FILE,
            KIND_GONE,
            KIND_BIG,
            KIND_OVER,
            KIND_RETIRED,
            RELEASE,
            KIND_KEY_CHANGE,
            KIND_PIN,
            KIND_CHOICE,
            KIND_HOME,
            KIND_SNAPSHOT,
        ] {
            assert!(known(kind), "{kind}");
        }
    }
}
