//! Which version of a kept file is in use, decided by what each writer had
//! seen and not by any date (ADR-0042).
//!
//! A `keep/2` record names earlier versions by entry id:
//!
//! - `from`: what it was made from, the version the folder held (several after
//!   a person was told of a change made apart). This finds such changes.
//! - `over`: other tips the writer could see and is replacing without having
//!   had them in the folder.
//!
//! An entry id is a hash of the sealed entry, so nobody can name a version that
//! does not exist yet. A number in a device's log could be guessed, and one
//! record could then replace everything that device will ever write.
//!
//! A version nothing replaces is a tip. The version in use is the tip that comes
//! last in replay order, so saving again always wins over what the device can
//! see, however it is dated. Replay order itself is unchanged.
//!
//! `keep/1` records have no links. One with a `keep.over` note was made from
//! what the note says. One without was written when the last one in replay
//! order won, so it replaces the earlier `keep/1` versions, and nothing newer:
//! the build that wrote it could not read `keep/2`.

use std::collections::{BTreeMap, BTreeSet};
use std::iter::Peekable;

use kibiina_core::error::Error;
use kibiina_core::hex;
use kibiina_core::ids::EntryId;

use crate::keep::{KeepLog, Kept, check_path};
use crate::keep_history::VersionId;

const MAGIC: &str = "keep/2";
/// Records from before the links. Read, never written.
const MAGIC_1: &str = "keep/1";
/// Ids of one sort in one record. Far more than the tips a file ever has, and
/// far under the entry limit (about 70 bytes each).
const MAX_IDS: usize = 1000;

/// What a record says of the versions before it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Links {
    pub from: Vec<EntryId>,
    pub over: Vec<EntryId>,
}

impl Links {
    /// For a new version of `path` made from `from`: it replaces those, and
    /// every other tip this device holds.
    pub(crate) fn of(log: &KeepLog, path: &str, from: &[VersionId]) -> Self {
        let mut links = Links::default();
        // Newest first, so that if the cap is ever met the ones left out are
        // the ones that could not win anyway.
        for (k, _) in log.entries.iter().rev().filter(|(k, _)| k.path == path) {
            let v = (k.author, k.seq);
            let into = if from.contains(&v) {
                &mut links.from
            } else if !log.replaced.contains(&v) {
                &mut links.over
            } else {
                continue;
            };
            if into.len() < MAX_IDS {
                into.push(k.id);
            }
        }
        links
    }
}

/// The first lines of a new record: the format, the path and the links.
pub(crate) fn head(path: &str, links: &Links) -> String {
    let mut s = format!("{MAGIC}\npath {path}\n");
    for (word, ids) in [("from", &links.from), ("over", &links.over)] {
        for id in ids {
            s.push_str(&format!("{word} {}\n", hex::encode(&id.0)));
        }
    }
    s
}

/// Read what [`head`] writes, or the two lines of a `keep/1` record, and leave
/// the rest. Strict: anything unexpected is refused.
pub(crate) fn read_head<'a>(
    lines: &mut Peekable<impl Iterator<Item = &'a str>>,
) -> Result<(String, Option<Links>), Error> {
    let bad = || Error::BadEncoding("a kept file's record is not valid");
    let magic = lines.next().ok_or_else(bad)?;
    if magic != MAGIC && magic != MAGIC_1 {
        return Err(bad());
    }
    let path = lines
        .next()
        .and_then(|l| l.strip_prefix("path "))
        .ok_or_else(bad)?
        .to_string();
    check_path(&path).map_err(|_| bad())?;
    if magic == MAGIC_1 {
        return Ok((path, None));
    }
    let mut links = Links::default();
    for (word, ids) in [("from ", &mut links.from), ("over ", &mut links.over)] {
        while let Some(line) = lines.next_if(|l| l.starts_with(word)) {
            if ids.len() == MAX_IDS {
                return Err(bad());
            }
            ids.push(EntryId(hex::decode_array::<32>(&line[word.len()..])?));
        }
    }
    Ok((path, Some(links)))
}

/// What is gathered while the log is read. A record may sort before the one it
/// names, when that one is dated ahead, so links are worked out at the end.
#[derive(Default)]
pub(crate) struct Pending {
    /// One for each of `KeepLog::entries`, in the same order.
    pub links: Vec<Option<Links>>,
    /// What `keep.over` notes say, for `keep/1` records.
    notes: BTreeMap<VersionId, Vec<VersionId>>,
}

impl Pending {
    pub(crate) fn note(&mut self, version: VersionId, from: Option<VersionId>) {
        self.notes.entry(version).or_default().extend(from);
    }

    /// Fill `parents`, `past` and `replaced`. A link to an entry that is not
    /// here, or is another file's, says nothing.
    pub(crate) fn resolve(mut self, log: &mut KeepLog) {
        let ids: BTreeMap<EntryId, usize> = log
            .entries
            .iter()
            .enumerate()
            .map(|(i, (k, _))| (k.id, i))
            .collect();
        let paths: BTreeMap<VersionId, &str> = log
            .entries
            .iter()
            .map(|(k, _)| ((k.author, k.seq), k.path.as_str()))
            .collect();
        // Per path, the `keep/1` versions no later `keep/1` one has replaced.
        let mut old_tips: BTreeMap<&str, BTreeSet<VersionId>> = BTreeMap::new();
        for ((k, _), links) in log.entries.iter().zip(self.links) {
            let v = (k.author, k.seq);
            let path = k.path.as_str();
            let same = |p: &VersionId| *p != v && paths.get(p) == Some(&path);
            let named = |list: &[EntryId]| -> Vec<VersionId> {
                list.iter()
                    .filter_map(|id| ids.get(id))
                    .map(|&i| (log.entries[i].0.author, log.entries[i].0.seq))
                    .filter(same)
                    .collect()
            };
            let (from, over) = match links {
                Some(links) => (Some(named(&links.from)), named(&links.over)),
                None => {
                    let tips = old_tips.entry(path).or_default();
                    let from = self.notes.remove(&v).map(|mut list| {
                        list.retain(same);
                        list
                    });
                    let over = match &from {
                        Some(from) => {
                            for p in from {
                                tips.remove(p);
                            }
                            Vec::new()
                        }
                        None => std::mem::take(tips).into_iter().collect(),
                    };
                    tips.insert(v);
                    (from, over)
                }
            };
            let mut past = over;
            if let Some(from) = from {
                past.extend(&from);
                log.parents.insert(v, from);
            }
            log.replaced.extend(&past);
            log.past.insert(v, past);
        }
    }
}

/// The version in use of each path: the last tip in replay order. If links ever
/// ran in a circle and left no tip (only old notes could), the last of all.
pub(crate) fn current(log: &KeepLog) -> BTreeMap<&str, &Kept> {
    let mut out: BTreeMap<&str, (bool, &Kept)> = BTreeMap::new();
    for (k, _) in &log.entries {
        let tip = !log.replaced.contains(&(k.author, k.seq));
        let best = out.entry(k.path.as_str()).or_insert((tip, k));
        if tip || !best.0 {
            *best = (tip, k);
        }
    }
    out.into_iter().map(|(p, (_, k))| (p, k)).collect()
}

/// Up to `n` versions that hold a file, walking back from the one in use along
/// what replaced what, nearest first. A removal is passed through.
pub(crate) fn newest_along(log: &KeepLog, latest: &Kept, n: usize) -> BTreeSet<VersionId> {
    let at: BTreeMap<VersionId, (usize, bool)> = log
        .entries
        .iter()
        .enumerate()
        .filter(|(_, (k, _))| k.path == latest.path)
        .map(|(i, (k, _))| ((k.author, k.seq), (i, k.is_there())))
        .collect();
    let mut kept = BTreeSet::new();
    let start = (latest.author, latest.seq);
    let mut seen = BTreeSet::from([start]);
    let mut step = vec![start];
    while !step.is_empty() && kept.len() < n {
        // The same number of steps back: the later in replay order first.
        step.sort_by_key(|v| std::cmp::Reverse(at.get(v).map(|a| a.0)));
        let mut next = Vec::new();
        for v in step {
            if kept.len() < n && at.get(&v).is_some_and(|a| a.1) {
                kept.insert(v);
            }
            for p in log.past.get(&v).into_iter().flatten() {
                if seen.insert(*p) {
                    next.push(*p);
                }
            }
        }
        step = next;
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blob::BlobRef;
    use kibiina_core::ids::{DeviceId, Epoch};

    fn kept(author: u8, seq: u64) -> Kept {
        Kept {
            path: "a".into(),
            author: DeviceId([author; 32]),
            seq,
            id: eid(author, seq),
            file: Some(BlobRef {
                epoch: Epoch(0),
                size: 0,
                content: [seq as u8; 32],
                chunks: Vec::new(),
            }),
            big: None,
        }
    }

    fn eid(author: u8, seq: u64) -> EntryId {
        let mut id = [author; 32];
        id[0] = seq as u8;
        EntryId(id)
    }

    fn vid(author: u8, seq: u64) -> VersionId {
        (DeviceId([author; 32]), seq)
    }

    /// Versions in replay order, each with its links (`None` is `keep/1`).
    fn log(list: Vec<(u8, u64, Option<Links>)>) -> KeepLog {
        let mut log = KeepLog::default();
        let mut pending = Pending::default();
        for (a, seq, links) in list {
            log.entries.push((kept(a, seq), 0));
            pending.links.push(links);
        }
        pending.resolve(&mut log);
        log
    }

    fn links(from: &[(u8, u64)], over: &[(u8, u64)]) -> Option<Links> {
        let ids = |l: &[(u8, u64)]| l.iter().map(|&(a, s)| eid(a, s)).collect();
        Some(Links {
            from: ids(from),
            over: ids(over),
        })
    }

    fn in_use(log: &KeepLog) -> (u8, u64) {
        let k = current(log)["a"];
        (k.author.0[0], k.seq)
    }

    #[test]
    fn what_replaces_a_version_wins_however_it_sorts() {
        // 2.1 is replaced by 1.2, which sorts before it (2.1 is dated ahead).
        let l = log(vec![
            (1, 1, links(&[], &[])),
            (1, 2, links(&[(2, 1)], &[])),
            (2, 1, links(&[(1, 1)], &[])),
        ]);
        assert_eq!(in_use(&l), (1, 2));
        // Two tips: the later in replay order, until something replaces both.
        let l = log(vec![
            (1, 1, links(&[], &[])),
            (1, 2, links(&[(1, 1)], &[])),
            (2, 1, links(&[(1, 1)], &[])),
        ]);
        assert_eq!(in_use(&l), (2, 1));
        // A name that is not here says nothing.
        let l = log(vec![
            (1, 1, links(&[(9, 9)], &[(8, 8)])),
            (1, 2, links(&[], &[])),
        ]);
        assert_eq!(in_use(&l), (1, 2));
    }

    #[test]
    fn old_records_keep_their_meaning_and_can_be_replaced() {
        let l = log(vec![(1, 1, None), (2, 1, None)]);
        assert_eq!(in_use(&l), (2, 1));
        assert!(l.parents.is_empty(), "no claim of where either came from");
        // A new record that names the old one wins, though it sorts first.
        let l = log(vec![(1, 1, links(&[(2, 1)], &[])), (2, 1, None)]);
        assert_eq!(in_use(&l), (1, 1));
        // An old record never replaces a new one.
        let l = log(vec![(1, 1, links(&[], &[])), (2, 1, None)]);
        assert!(!l.replaced.contains(&vid(1, 1)));
    }

    #[test]
    fn newest_are_counted_along_the_chain_not_by_date() {
        // 2.1 and 2.2 sort last (dated ahead) but are far back in the chain.
        let l = log(vec![
            (1, 1, links(&[(2, 2)], &[])),
            (1, 2, links(&[(1, 1)], &[])),
            (2, 1, links(&[], &[])),
            (2, 2, links(&[(2, 1)], &[])),
        ]);
        let latest = current(&l)["a"].clone();
        assert_eq!(
            newest_along(&l, &latest, 2),
            BTreeSet::from([vid(1, 2), vid(1, 1)])
        );
        assert_eq!(newest_along(&l, &latest, 9).len(), 4);
    }

    #[test]
    fn a_new_record_names_what_it_was_made_from_and_the_other_tips() {
        let l = log(vec![
            (1, 1, links(&[], &[])),
            (1, 2, links(&[(1, 1)], &[])),
            (2, 1, links(&[(1, 1)], &[])),
        ]);
        let made = Links::of(&l, "a", &[vid(1, 2)]);
        assert_eq!(made.from, [eid(1, 2)]);
        assert_eq!(made.over, [eid(2, 1)]);
        assert_eq!(Links::of(&l, "b", &[]), Links::default());
    }

    #[test]
    fn heads_read_back_and_refuse_anything_else() {
        let read = |s: &str| {
            let mut lines = s.lines().peekable();
            read_head(&mut lines).map(|h| (h, lines.count()))
        };
        let both = links(&[(1, 1)], &[(2, 1), (2, 2)]).unwrap();
        assert_eq!(
            read(&head("a/b", &both)).unwrap(),
            (("a/b".to_string(), Some(both)), 0)
        );
        assert_eq!(
            read("keep/1\npath a\nsize 0\n").unwrap(),
            (("a".to_string(), None), 1)
        );
        let id = "ab".repeat(32);
        for junk in [
            "keep/3\npath a\n".to_string(),
            "keep/2\npath ../a\n".to_string(),
            "keep/2\npath a\nfrom ab\n".to_string(),
            "keep/2\npath a\nover \n".to_string(),
            format!(
                "keep/2\npath a\n{}",
                format!("over {id}\n").repeat(MAX_IDS + 1)
            ),
        ] {
            assert!(read(&junk).is_err(), "{junk:.60}");
        }
        // A line out of order is left for the caller, which refuses it.
        let late = format!("keep/2\npath a\nover {id}\nfrom {id}\n");
        assert_eq!(read(&late).unwrap().1, 1);
    }
}
