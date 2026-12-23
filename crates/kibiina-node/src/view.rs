//! Records as an app shows them, and what still waits to leave this device.

use kibiina_core::entry::{Entry, EntryClass};
use kibiina_core::error::Error;
use kibiina_core::ids::{DeviceId, EntryId};

use crate::profile::Profile;

/// A record a person wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub id: EntryId,
    pub author: DeviceId,
    pub ms: u64,
    pub kind: String,
    /// `None` when this device does not hold the key yet.
    pub text: Option<String>,
}

/// What to show.
#[derive(Debug, Clone, Default)]
pub struct NoteFilter {
    /// Only records older than this one.
    pub before: Option<EntryId>,
    /// Only records whose text holds this, whatever the capitals.
    pub query: Option<String>,
    pub author: Option<DeviceId>,
}

/// A page of records, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notes {
    pub notes: Vec<Note>,
    /// How many records match, over all pages.
    pub total: usize,
    /// Whether there are older ones to ask for.
    pub more: bool,
}

/// A kept file as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptFile {
    pub path: String,
    pub bytes: u64,
    pub ms: u64,
    /// Changed on two devices apart, and no version has been chosen since.
    pub changed_twice: bool,
    pub author: DeviceId,
    pub seq: u64,
}

/// Entries an app keeps for itself, which are not records a person wrote.
fn is_note(e: &Entry) -> bool {
    e.header.class == EntryClass::Data
        && !e.header.kind.starts_with("kibiina.")
        && !e.header.kind.starts_with("app.")
}

impl Profile {
    /// Up to `limit` records that match, newest first. Kept files and the app's
    /// own entries are not records.
    pub fn notes(&self, filter: &NoteFilter, limit: usize) -> Result<Notes, Error> {
        let c = self.need_circle()?;
        let query = filter.query.as_ref().map(|q| q.to_lowercase());
        let text_of = |id: &EntryId| {
            c.log()
                .payload(id)
                .map(|p| String::from_utf8_lossy(p).into_owned())
        };
        let (total, entries) = c.newest_valid(usize::MAX, |e| {
            is_note(e)
                && filter.author.is_none_or(|a| a == e.header.author)
                && c.log()
                    .payload(&e.id)
                    .is_none_or(|p| crate::keep_history::record(&e.header.kind, p).is_none())
                && query.as_ref().is_none_or(|q| {
                    text_of(&e.id).is_some_and(|t| t.to_lowercase().contains(q.as_str()))
                })
        });
        // `entries` runs oldest first. A page ends before `before`.
        let end = match filter.before {
            Some(id) => entries.iter().position(|e| e.id == id).unwrap_or(0),
            None => entries.len(),
        };
        let start = end.saturating_sub(limit);
        let notes = entries[start..end]
            .iter()
            .rev()
            .map(|e| Note {
                id: e.id,
                author: e.header.author,
                ms: e.header.hlc.wall_ms,
                kind: e.header.kind.clone(),
                text: text_of(&e.id),
            })
            .collect();
        Ok(Notes {
            notes,
            total,
            more: start > 0,
        })
    }

    /// The kept files that are there now, by path.
    pub fn kept_files(&self) -> Result<Vec<KeptFile>, Error> {
        let c = self.need_circle()?;
        let log = self.keep_log()?;
        let view = crate::keep::view_of(&log);
        Ok(view
            .latest
            .values()
            .filter_map(|k| {
                Some(KeptFile {
                    path: k.path.clone(),
                    bytes: k.size()?,
                    ms: c.log().get(&k.id).map_or(0, |e| e.header.hlc.wall_ms),
                    changed_twice: !crate::keep_history::rivals(&log, k).is_empty(),
                    author: k.author,
                    seq: k.seq,
                })
            })
            .collect())
    }

    /// Records this device wrote that no shared place holds yet. Worked out
    /// from what each place was last sent, so a sync run by another command
    /// counts too. A new hub or folder makes them all wait again.
    pub fn unsent(&self) -> Result<u64, Error> {
        let c = self.need_circle()?;
        let through = self.sent_through()?;
        let waiting = c
            .log()
            .chain(&self.device_id())
            .iter()
            .filter(|e| e.header.seq > through && is_note(e))
            .count();
        Ok(waiting as u64)
    }

    /// The sequence number up to which some shared place holds this device's
    /// own log. Zero when none does.
    pub fn sent_through(&self) -> Result<u64, Error> {
        Ok(self
            .store
            .kv_prefix("pushed_through/")?
            .into_iter()
            .filter_map(|(_, v)| v.get(..8)?.try_into().ok().map(u64::from_be_bytes))
            .max()
            .unwrap_or(0))
    }

    /// When this device last finished a sync, by its own clock.
    pub fn last_sync_ms(&self) -> Result<Option<u64>, Error> {
        Ok(self
            .store
            .kv_get("last_sync")?
            .and_then(|v| v.get(..8)?.try_into().ok())
            .map(u64::from_be_bytes))
    }
}
