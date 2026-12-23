//! What the circle remembers about a kept file besides its newest bytes
//! (ADR-0049): which version each one was made from, which old versions a sweep
//! removed, and the way back to any of them.
//!
//! ```text
//! keep.over      keep/1 / (over <new seq> <author hex> <seq>)* or (over <new seq> none)*
//! keep.retired   keep/1 / (gone <author hex> <seq>)*
//! ```
//!
//! A version made from several (a save that settles two) has a line for each.
//! A `keep/2` record says itself what it was made from and what it replaces
//! (`keep_links`, ADR-0042), so `keep.over` is no longer written. It is still
//! read, for the `keep/1` records it speaks of. It speaks only for its own
//! author's versions, so no writer can say what another writer's version was
//! made from. A build that does not know these kinds skips them.
//!
//! Two versions made from the same one, apart, are two devices changing a file.
//! Each folder says so once. A save made after being told settles it: the new
//! version is made from both.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use kibiina_core::error::Error;
use kibiina_core::hex;
use kibiina_core::ids::DeviceId;

use crate::keep::{KeepLog, Kept, write_atomic};
use crate::profile::{Profile, io};

pub const KIND_OVER: &str = "keep.over";
pub const KIND_RETIRED: &str = "keep.retired";
const MAGIC: &str = "keep/1";
/// Lines in one record, so it stays far under the entry limit.
const LINES: usize = 400;

/// One version: who wrote it and where in their log.
pub type VersionId = (DeviceId, u64);

/// A version as a person names it: the start of the device's id and the number.
pub fn version_name(id: &VersionId) -> String {
    format!("{}-{}", &id.0.to_hex()[..8], id.1)
}

/// One version of a kept file, for listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub name: String,
    pub author: DeviceId,
    /// When the writer's clock said it was written, in milliseconds.
    pub wall_ms: u64,
    /// Bytes in the file. `None` for the record that removed it.
    pub size: Option<u64>,
    /// This is what `fetch` writes. A wrong date can make it not the first
    /// by date.
    pub current: bool,
    /// When a sweep said it removed this version's pieces.
    pub retired_ms: Option<u64>,
}

/// Another version of a file that was changed apart from the newest one, or one
/// that outranks what was just saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rival {
    pub path: String,
    pub name: String,
    pub author: DeviceId,
    pub removed: bool,
}

impl Rival {
    pub(crate) fn of(k: &Kept) -> Self {
        Rival {
            path: k.path.clone(),
            name: version_name(&(k.author, k.seq)),
            author: k.author,
            removed: !k.is_there(),
        }
    }
}

/// Each version to versions before it. In `KeepLog::parents`, an empty list is
/// "from nothing" and a version with no entry says nothing of where it is from.
pub(crate) type Parents = BTreeMap<VersionId, Vec<VersionId>>;

fn bad() -> Error {
    Error::BadEncoding("a kept file's record is not valid")
}

fn lines(payload: &[u8]) -> Result<std::str::Split<'_, char>, Error> {
    let text = std::str::from_utf8(payload).map_err(|_| bad())?;
    let mut lines = text.strip_suffix('\n').ok_or_else(bad)?.split('\n');
    if lines.next() != Some(MAGIC) {
        return Err(bad());
    }
    Ok(lines)
}

fn id_of(author: &str, seq: &str) -> Result<VersionId, Error> {
    Ok((
        DeviceId(hex::decode_array::<32>(author)?),
        seq.parse().map_err(|_| bad())?,
    ))
}

/// The `(new seq, made from)` lines of a `keep.over` record.
pub(crate) fn decode_over(payload: &[u8]) -> Result<Vec<(u64, Option<VersionId>)>, Error> {
    lines(payload)?
        .map(|l| {
            let f: Vec<&str> = l.split(' ').collect();
            match f.as_slice() {
                ["over", new, "none"] => Ok((new.parse().map_err(|_| bad())?, None)),
                ["over", new, author, seq] => {
                    Ok((new.parse().map_err(|_| bad())?, Some(id_of(author, seq)?)))
                }
                _ => Err(bad()),
            }
        })
        .collect()
}

pub(crate) fn decode_retired(payload: &[u8]) -> Result<Vec<VersionId>, Error> {
    lines(payload)?
        .map(|l| {
            let f: Vec<&str> = l.split(' ').collect();
            match f.as_slice() {
                ["gone", author, seq] => id_of(author, seq),
                _ => Err(bad()),
            }
        })
        .collect()
}

/// Records of at most [`LINES`] lines each.
fn records(lines: &[String]) -> impl Iterator<Item = Vec<u8>> + '_ {
    lines.chunks(LINES).map(|part| {
        let mut s = format!("{MAGIC}\n");
        for l in part {
            s.push_str(l);
            s.push('\n');
        }
        s.into_bytes()
    })
}

/// A `keep.over` record, as builds before `keep/2` wrote it.
#[cfg(test)]
pub(crate) fn over_records(made: &[(u64, Vec<VersionId>)]) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    for (new, from) in made {
        if from.is_empty() {
            lines.push(format!("over {new} none"));
        }
        for (a, seq) in from {
            lines.push(format!("over {new} {} {seq}", a.to_hex()));
        }
    }
    records(&lines).collect()
}

pub(crate) fn retired_records(gone: &[VersionId]) -> Vec<Vec<u8>> {
    let lines: Vec<String> = gone
        .iter()
        .map(|(a, seq)| format!("gone {} {seq}", a.to_hex()))
        .collect();
    records(&lines).collect()
}

/// A kept-file record, read for showing to a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Saved {
        path: String,
        size: u64,
    },
    Removed {
        path: String,
    },
    /// A sweep removed this many old versions.
    Retired(usize),
    /// What a version was made from: nothing to show.
    Note,
}

/// `None` for a record of another kind, or one that cannot be read.
pub fn record(kind: &str, payload: &[u8]) -> Option<Record> {
    match kind {
        KIND_OVER => decode_over(payload).ok().map(|_| Record::Note),
        KIND_RETIRED => decode_retired(payload)
            .ok()
            .map(|g| Record::Retired(g.len())),
        crate::keep_big::KIND_BIG => crate::keep_big::decode(payload)
            .ok()
            .map(|d| Record::Saved {
                path: d.path,
                size: d.big.total,
            }),
        crate::keep::KIND_FILE | crate::keep::KIND_GONE => crate::keep::decode(kind, payload)
            .ok()
            .map(|d| match d.file {
                Some(f) => Record::Saved {
                    path: d.path,
                    size: f.size,
                },
                None => Record::Removed { path: d.path },
            }),
        _ => None,
    }
}

/// The versions of `path` that were changed apart from `latest`: newest ends of
/// their own line, that share its start and are not part of its past. Versions
/// no note speaks of (written before notes) are never counted.
pub(crate) fn rivals<'a>(log: &'a KeepLog, latest: &Kept) -> Vec<&'a Kept> {
    let versions: BTreeMap<VersionId, &Kept> = log
        .entries
        .iter()
        .filter(|(k, _)| k.path == latest.path)
        .map(|(k, _)| ((k.author, k.seq), k))
        .collect();
    let top = (latest.author, latest.seq);
    if !log.parents.contains_key(&top) {
        return Vec::new();
    }
    let parents = |v: &VersionId| {
        let list = log.parents.get(v).map(Vec::as_slice).unwrap_or_default();
        list.iter().filter(|p| versions.contains_key(p))
    };
    let mut past = BTreeSet::new();
    let mut todo = vec![top];
    while let Some(v) = todo.pop() {
        if past.insert(v) {
            todo.extend(parents(&v));
        }
    }
    let followed: BTreeSet<VersionId> = versions.keys().flat_map(|v| parents(v)).copied().collect();
    let shares_start = |from: VersionId| {
        let mut seen = BTreeSet::new();
        let mut todo = vec![from];
        while let Some(v) = todo.pop() {
            if !seen.insert(v) {
                continue;
            }
            match log.parents.get(&v) {
                Some(list) if list.is_empty() => return true,
                Some(list) if list.iter().any(|p| past.contains(p)) => return true,
                _ => todo.extend(parents(&v)),
            }
        }
        false
    };
    versions
        .iter()
        .filter(|(id, k)| {
            !past.contains(id)
                && !followed.contains(id)
                && k.identity() != latest.identity()
                && shares_start(**id)
        })
        .map(|(_, k)| *k)
        .collect()
}

/// What one folder on this device last held of each path, and which rivals a
/// person here has been told of. Two small files under the device's home.
pub(crate) struct Seen {
    root: String,
    base_file: std::path::PathBuf,
    told_file: std::path::PathBuf,
    /// Lines of every folder, keyed `(folder, path)`.
    base: BTreeMap<(String, String), VersionId>,
    told: BTreeSet<(String, VersionId)>,
    /// No folder on this device has been recorded yet.
    pub(crate) first_time: bool,
    changed: bool,
}

impl Seen {
    pub(crate) fn open(home: &Path, root: &Path) -> Self {
        let real = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let hash = crate::blob::content_hash(
            &kibiina_crypto::Suite::default().hasher,
            real.to_string_lossy().as_bytes(),
        );
        let base_file = home.join("kept-base");
        let told_file = home.join("kept-told");
        let mut s = Seen {
            root: hex::encode(&hash[..8]),
            base: BTreeMap::new(),
            told: BTreeSet::new(),
            first_time: !base_file.exists(),
            changed: false,
            base_file,
            told_file,
        };
        // A line that cannot be read is skipped: these only decide warnings.
        for l in fs::read_to_string(&s.base_file).unwrap_or_default().lines() {
            let mut f = l.splitn(4, ' ');
            if let (Some(root), Some(a), Some(n), Some(path)) =
                (f.next(), f.next(), f.next(), f.next())
                && let Ok(id) = id_of(a, n)
            {
                s.base.insert((root.to_string(), path.to_string()), id);
            }
        }
        for l in fs::read_to_string(&s.told_file).unwrap_or_default().lines() {
            let mut f = l.split(' ');
            if let (Some(root), Some(a), Some(n)) = (f.next(), f.next(), f.next())
                && let Ok(id) = id_of(a, n)
            {
                s.told.insert((root.to_string(), id));
            }
        }
        s
    }

    pub(crate) fn base(&self, path: &str) -> Option<VersionId> {
        self.base
            .get(&(self.root.clone(), path.to_string()))
            .copied()
    }

    pub(crate) fn hold(&mut self, path: &str, id: VersionId) {
        let key = (self.root.clone(), path.to_string());
        if self.base.insert(key, id) != Some(id) {
            self.changed = true;
        }
    }

    pub(crate) fn was_told(&self, id: VersionId) -> bool {
        self.told.contains(&(self.root.clone(), id))
    }

    /// `true` the first time this folder is told of this version.
    pub(crate) fn tell(&mut self, id: VersionId) -> bool {
        let new = self.told.insert((self.root.clone(), id));
        self.changed |= new;
        new
    }

    pub(crate) fn save(&self) -> Result<(), Error> {
        if !self.changed {
            return Ok(());
        }
        let base: String = self
            .base
            .iter()
            .map(|((root, path), (a, n))| format!("{root} {} {n} {path}\n", a.to_hex()))
            .collect();
        write_atomic(&self.base_file, base.as_bytes())?;
        let told: String = self
            .told
            .iter()
            .map(|(root, (a, n))| format!("{root} {} {n}\n", a.to_hex()))
            .collect();
        write_atomic(&self.told_file, told.as_bytes())
    }
}

impl Profile {
    /// Every version of one kept file, oldest first in replay order.
    pub fn keep_versions(&self, path: &str) -> Result<Vec<Version>, Error> {
        let log = self.keep_log()?;
        let current = crate::keep_links::current(&log).get(path).map(|k| k.id);
        let out: Vec<Version> = log
            .entries
            .iter()
            .filter(|(k, _)| k.path == path)
            .map(|(k, ms)| Version {
                name: version_name(&(k.author, k.seq)),
                author: k.author,
                wall_ms: *ms,
                size: k.size(),
                current: current == Some(k.id),
                retired_ms: log.retired.get(&(k.author, k.seq)).map(|(ms, _)| *ms),
            })
            .collect();
        Ok(out)
    }

    /// Write one old version to `dest`, which must not exist yet: nothing is
    /// ever written over. `ask` is told what the paid store would have to give,
    /// as in [`Profile::keep_fetch_asking`].
    pub fn keep_bring_back(
        &self,
        path: &str,
        name: &str,
        dest: &Path,
        roads: &crate::keep::Roads<'_>,
        ask: &mut dyn FnMut(&crate::keep::Needed) -> bool,
    ) -> Result<Brought, Error> {
        let log = self.keep_log()?;
        let Some((k, _)) = log
            .entries
            .iter()
            .find(|(k, _)| k.path == path && version_name(&(k.author, k.seq)) == name)
        else {
            return Err(Error::Storage(format!(
                "there is no version {name} of {path}: `kibiina versions {path}` lists them"
            )));
        };
        if !k.is_there() {
            return Err(Error::Storage(format!(
                "{name} is where {path} was removed: pick one from before it"
            )));
        }
        if fs::symlink_metadata(dest).is_ok() {
            return Err(Error::Storage(format!(
                "{} is already there, and nothing is written over: give a new name",
                dest.display()
            )));
        }
        let got = self.keep_write_one(k, dest, roads, ask)?;
        Ok(match got {
            Brought::NotHere => match log.retired.get(&(k.author, k.seq)) {
                Some((ms, _)) => Brought::Retired(*ms),
                None => Brought::NotHere,
            },
            other => other,
        })
    }

    /// Note in the log which versions a sweep removed, so every device can say
    /// so instead of waiting for pieces that will not come.
    pub(crate) fn keep_note_retired(&mut self, gone: &[VersionId]) -> Result<(), Error> {
        for record in retired_records(gone) {
            self.write_entry(kibiina_core::entry::EntryClass::Data, KIND_RETIRED, &record)?;
        }
        Ok(())
    }

    /// Make sure the folder for kept-file state exists before it is written.
    pub(crate) fn keep_seen(&self, root: &Path) -> Result<Seen, Error> {
        fs::create_dir_all(&self.dir).map_err(io)?;
        Ok(Seen::open(&self.dir, root))
    }
}

/// What came of asking for an old version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Brought {
    Written,
    /// Some pieces are not on this device or in any store it was given.
    NotHere,
    /// Not there, and a sweep noted that it removed them.
    Retired(u64),
    /// Not enough free space: what it needs and what is free.
    NoRoom(u64, u64),
    /// The person said no to the data it would use.
    Declined,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blob::BlobRef;
    use kibiina_core::ids::Epoch;

    fn v(author: u8, seq: u64, content: u8) -> (Kept, u64) {
        let file = BlobRef {
            epoch: Epoch(0),
            size: 1,
            content: [content; 32],
            chunks: vec![[content; 32]],
        };
        let k = Kept {
            path: "a".into(),
            author: DeviceId([author; 32]),
            seq,
            id: kibiina_core::ids::EntryId([content; 32]),
            file: Some(file),
            big: None,
        };
        (k, 0)
    }

    fn id(author: u8, seq: u64) -> VersionId {
        (DeviceId([author; 32]), seq)
    }

    fn names(log: &KeepLog) -> Vec<(u8, u64)> {
        let latest = &log.entries.last().unwrap().0;
        rivals(log, latest)
            .iter()
            .map(|k| (k.author.0[0], k.seq))
            .collect()
    }

    #[test]
    fn only_changes_made_apart_are_rivals() {
        let mut log = KeepLog {
            entries: vec![v(1, 1, 1), v(1, 2, 2), v(2, 1, 3)],
            ..KeepLog::default()
        };
        // No notes: nothing is claimed.
        assert!(names(&log).is_empty());
        // A straight line: 1.1, then 1.2 from it, then 2.1 from that.
        log.parents = [(id(1, 2), vec![id(1, 1)]), (id(2, 1), vec![id(1, 2)])].into();
        assert!(names(&log).is_empty());
        // 2.1 was made from 1.1, apart from 1.2.
        log.parents.insert(id(2, 1), vec![id(1, 1)]);
        assert_eq!(names(&log), [(1, 2)]);
        // A later save made from both settles it.
        log.parents.insert(id(2, 1), vec![id(1, 1), id(1, 2)]);
        assert!(names(&log).is_empty());
        // Both made from nothing: two files with one name.
        log.parents = [(id(1, 2), vec![]), (id(2, 1), vec![])].into();
        assert_eq!(names(&log), [(1, 2)]);
        // A record that names itself or a loop ends.
        log.parents = [(id(1, 2), vec![id(1, 2)]), (id(2, 1), vec![id(2, 1)])].into();
        assert!(names(&log).is_empty());
    }

    #[test]
    fn records_read_back_and_refuse_anything_else() {
        let r = over_records(&[(7, vec![id(3, 4), id(5, 6)]), (8, vec![])]);
        assert_eq!(
            decode_over(&r[0]).unwrap(),
            [(7, Some(id(3, 4))), (7, Some(id(5, 6))), (8, None)]
        );
        let gone = vec![id(3, 4); LINES + 1];
        let r = retired_records(&gone);
        assert_eq!(r.len(), 2);
        assert_eq!(decode_retired(&r[1]).unwrap(), [id(3, 4)]);
        for junk in [
            &b"keep/1\nover 1\n"[..],
            b"keep/1\nover 1 none extra\n",
            b"keep/1\ngone ab 1\n",
            b"keep/2\n",
            b"keep/1",
        ] {
            assert!(decode_over(junk).is_err() && decode_retired(junk).is_err());
        }
    }
}
