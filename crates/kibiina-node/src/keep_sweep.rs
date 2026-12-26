//! Retiring old versions of kept files from a store this device owns (ADR-0037).
//!
//! Nothing is ever deleted through the protocol, so a backup circle grows by a
//! whole backup a night. The keeper, a member that holds the keys and owns the
//! folder a store lives in, can decide what that folder holds. This reads the
//! log, works out which pieces the versions it keeps still need, and removes the
//! pieces that only older versions needed, with ordinary file deletion. The
//! entries stay in the log. No store, spec or protocol rule changes.
//!
//! What it never does:
//!
//! - It never names a piece it has no key for. A stranger with a copy of the
//!   folder cannot tell one piece from another, so it deletes nothing.
//! - It only removes pieces that a retired version of a kept file names. A piece
//!   nothing in the log names (a photo of a record, say, or a piece that arrived
//!   before its entry) is left alone.
//! - It never retires a tip, a version nothing has replaced (ADR-0042).
//! - It keeps the newest `keep_versions` of every path, counted twice: back
//!   from the version in use along what replaced what, and by each device that
//!   wrote it, so a phone with a wrong date cannot push another device's
//!   versions out (G-396, ADR-0049).
//! - It keeps every version written in the last `keep_days`, by the writer's
//!   date or by when its pieces reached this store. A date more than a day
//!   ahead is not believed, and only the store's time counts.
//! - It never touches a piece younger than `min_piece_age`.
//! - If it cannot read what a kept version needs, or the log holds entries it
//!   cannot judge, it removes nothing and says why.
//! - Unless asked to apply, it removes nothing at all and only counts. When it
//!   does remove, it notes which versions in the log, so another device asked
//!   for one says it is retired instead of waiting for it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::Duration;

use kibiina_core::entry::Hlc;
use kibiina_core::error::Error;
use kibiina_core::hex;
use kibiina_core::hlc::is_clock_suspect;
use kibiina_sync::{BlindStore, DirBlindStore};

use crate::blob::BlobRef;
use crate::keep::Kept;
use crate::keep_big;
use crate::keep_history::VersionId;
use crate::keep_links;
use crate::listed::ListedStore;
use crate::profile::{Profile, io, now_ms};

const DAY_MS: u64 = 86_400_000;

/// How much history to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SweepOptions {
    /// Newest versions of each path to keep, at least one.
    pub keep_versions: usize,
    /// Every version written in the last this many days is kept too.
    pub keep_days: u64,
    /// A piece younger than this is never touched.
    pub min_piece_age: Duration,
    /// Remove the pieces. Without it, only count them.
    pub apply: bool,
}

impl Default for SweepOptions {
    fn default() -> Self {
        Self {
            keep_versions: 3,
            keep_days: 14,
            min_piece_age: Duration::from_secs(7 * 86_400),
            apply: false,
        }
    }
}

/// What a sweep found, or did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SweepReport {
    /// Versions of files kept, and versions retired.
    pub versions_kept: usize,
    pub versions_retired: usize,
    /// Pieces only retired versions need, and the bytes they hold. With `apply`
    /// these are the ones removed.
    pub pieces: usize,
    pub bytes: u64,
    /// Pieces left because they are younger than the age asked for.
    pub too_new: usize,
    /// Retired versions whose list of parts could not be read (already retired
    /// before, or not arrived here yet): nothing of theirs is touched.
    pub unlisted: usize,
    /// Why nothing was removed, when something stopped the sweep.
    pub blocked: Vec<String>,
    /// Whether the pieces were removed.
    pub applied: bool,
    /// Versions dated more than a day ahead: some device's date is wrong.
    pub future_dated: usize,
    /// Why the removal could not be noted in the log, when it could not.
    pub not_noted: Option<String>,
}

/// The pieces a version needs, as names in the store, and which are the
/// manifest's (removed last).
#[derive(Default)]
struct Needs {
    parts: BTreeSet<String>,
    manifest: BTreeSet<String>,
    /// Whether the list of parts could be read.
    complete: bool,
}

/// How long ago a piece reached this store, by the clock of the disk it is on.
fn age_of(store_dir: &Path, name: &str) -> Option<Duration> {
    let meta = fs::symlink_metadata(store_dir.join(name)).ok()?;
    Some(meta.modified().ok()?.elapsed().unwrap_or_default())
}

/// Whether the piece at `path` in a store is one of the `named`.
fn is_named(named: &BTreeSet<String>, path: &str) -> bool {
    named.contains(path.rsplit('/').next().unwrap_or(path))
}

impl Profile {
    /// Piece names for one blob: `blobs/<dir>/<hash>`.
    fn sweep_names(&self, blob: &BlobRef) -> Result<Vec<String>, Error> {
        let dir = self.blob_dir(blob.epoch)?;
        Ok(blob
            .chunks
            .iter()
            .map(|c| format!("{dir}{}", hex::encode(c)))
            .collect())
    }

    /// A blob's bytes from this device's own pieces or from the store, without
    /// keeping a copy. `None` when a piece is not there.
    fn sweep_read(&self, blob: &BlobRef, store: &dyn BlindStore) -> Result<Option<Vec<u8>>, Error> {
        let stash = self.stash_dir(blob.epoch);
        let dir = self.blob_dir(blob.epoch)?;
        let mut sealed = Vec::with_capacity(blob.chunks.len());
        for want in &blob.chunks {
            let name = hex::encode(want);
            let bytes = match fs::read(stash.join(&name)) {
                Ok(b) => b,
                Err(_) => match store
                    .get(&format!("{dir}{name}"))
                    .map_err(|x| Error::Storage(x.to_string()))?
                {
                    Some(b) => b,
                    None => return Ok(None),
                },
            };
            sealed.push(bytes);
        }
        self.blob_open(blob, &sealed).map(Some)
    }

    fn sweep_needs(&self, k: &Kept, store: &dyn BlindStore) -> Result<Needs, Error> {
        let mut n = Needs {
            complete: true,
            ..Needs::default()
        };
        if let Some(f) = &k.file {
            n.parts.extend(self.sweep_names(f)?);
        }
        if let Some(big) = &k.big {
            n.manifest.extend(self.sweep_names(&big.manifest)?);
            let listed = match self.sweep_read(&big.manifest, store) {
                Ok(Some(bytes)) => keep_big::decode_manifest(&bytes, big).ok(),
                _ => None,
            };
            match listed {
                Some(parts) => {
                    for p in &parts {
                        n.parts.extend(self.sweep_names(p)?);
                    }
                }
                None => n.complete = false,
            }
        }
        Ok(n)
    }

    /// Work out, and with `opts.apply` remove, the pieces in `store_dir` that
    /// only retired versions of kept files need. `store_dir` is a folder this
    /// device owns: a hub's store, or the shared folder.
    pub fn keep_sweep(
        &mut self,
        store_dir: &Path,
        opts: &SweepOptions,
    ) -> Result<SweepReport, Error> {
        let mut r = SweepReport::default();
        if !store_dir.is_dir() {
            return Err(Error::Storage(format!(
                "{} is not a folder",
                store_dir.display()
            )));
        }
        let store = DirBlindStore::new(store_dir.to_path_buf());
        let log = self.keep_log()?;
        if log.unreadable > 0 {
            r.blocked.push(format!(
                "{} entries about kept files are in a form this build cannot read: update kibiina first",
                log.unreadable
            ));
        }
        if log.unseen > 0 {
            r.blocked.push(format!(
                "this device does not hold the key for {} entries about kept files, so it cannot say what they need",
                log.unseen
            ));
        }

        // Versions per path, oldest first. A removal does not count as a version.
        let mut by_path: BTreeMap<&str, Vec<(&Kept, u64)>> = BTreeMap::new();
        for (k, ms) in &log.entries {
            if k.is_there() {
                by_path.entry(k.path.as_str()).or_default().push((k, *ms));
            }
        }
        let now = now_ms();
        let window = opts.keep_days.saturating_mul(DAY_MS);
        let arrival_window = Duration::from_millis(window);
        let newest = opts.keep_versions.max(1);

        let mine = self.device_id();
        let current = keep_links::current(&log);
        let mut keep = BTreeSet::new();
        let mut retired: Vec<&Kept> = Vec::new();
        for (path, versions) in &by_path {
            let along = current
                .get(path)
                .map(|k| keep_links::newest_along(&log, k, newest))
                .unwrap_or_default();
            // Each device's own numbers only go up, whatever its clock says.
            let mut own: BTreeMap<_, BTreeSet<u64>> = BTreeMap::new();
            for (k, _) in versions {
                own.entry(k.author).or_default().insert(k.seq);
            }
            for (k, ms) in versions {
                let ahead = is_clock_suspect(
                    now,
                    Hlc {
                        wall_ms: *ms,
                        counter: 0,
                    },
                );
                r.future_dated += usize::from(ahead);
                let recent = !ahead && now.saturating_sub(*ms) < window;
                let v = (k.author, k.seq);
                if along.contains(&v) || !log.replaced.contains(&v) || recent {
                    r.versions_kept += 1;
                    match self.sweep_needs(k, &store) {
                        Ok(n) if n.complete => {
                            keep.extend(n.parts);
                            keep.extend(n.manifest);
                        }
                        _ => r
                            .blocked
                            .push(format!("cannot read what a kept version of {path} needs")),
                    }
                    continue;
                }
                // Kept for its writer's sake, or because it only just got here.
                let by_writer = own[&k.author].range(k.seq..).count() <= newest;
                let needs = self.sweep_needs(k, &store);
                // A piece of a version this device already retired can be sent
                // again by one that had not heard. That is not a new arrival.
                let by_me = log.retired.get(&(k.author, k.seq)).map(|r| r.1) == Some(mine);
                let arrived = !by_me
                    && needs.as_ref().is_ok_and(|n| {
                        n.parts
                            .iter()
                            .chain(&n.manifest)
                            .any(|name| age_of(store_dir, name).is_some_and(|a| a < arrival_window))
                    });
                if !by_writer && !arrived {
                    r.versions_retired += 1;
                    retired.push(k);
                    continue;
                }
                r.versions_kept += 1;
                match needs {
                    Ok(n) if n.complete => {
                        keep.extend(n.parts);
                        keep.extend(n.manifest);
                    }
                    // Its list of parts is gone from here: it was retired
                    // before, and there is nothing left of it to protect.
                    Ok(n) if n.manifest.iter().all(|m| age_of(store_dir, m).is_none()) => {
                        r.unlisted += 1;
                    }
                    _ => r
                        .blocked
                        .push(format!("cannot read what a kept version of {path} needs")),
                }
            }
        }
        if !r.blocked.is_empty() {
            return Ok(r); // a sweep that cannot be sure removes nothing
        }
        // A picture on a record can be the same bytes as an old kept file, and
        // so can a part of a kept database.
        let named = self.named_elsewhere();
        keep.extend(self.db_piece_names(&[&store])?);

        // One retired version at a time, so memory stays near one version's
        // pieces. Parts go before the manifest, so a cut sweep never leaves
        // parts that no list names.
        let mut seen = BTreeSet::new();
        let mut gone: Vec<VersionId> = Vec::new();
        for k in retired {
            let n = match self.sweep_needs(k, &store) {
                Ok(n) if n.complete => n,
                _ => {
                    r.unlisted += 1;
                    continue;
                }
            };
            let mut lost = false;
            for name in n.parts.into_iter().chain(n.manifest) {
                if keep.contains(&name) || is_named(&named, &name) {
                    continue; // a kept version or a record shares this piece
                }
                let at = store_dir.join(&name);
                let Ok(meta) = fs::symlink_metadata(&at) else {
                    continue; // already gone
                };
                if !meta.is_file() || !seen.insert(name) {
                    continue;
                }
                let old_enough = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age >= opts.min_piece_age);
                if !old_enough {
                    r.too_new += 1;
                    continue;
                }
                r.pieces += 1;
                r.bytes += meta.len();
                if opts.apply {
                    match fs::remove_file(&at) {
                        Ok(()) => lost = true,
                        Err(x) if x.kind() == std::io::ErrorKind::NotFound => {}
                        Err(x) => return Err(io(x)),
                    }
                }
            }
            if lost {
                gone.push((k.author, k.seq));
            }
        }
        r.applied = opts.apply;
        if !gone.is_empty() {
            // Said in the store that was swept, so a device reading it hears
            // before it would send the pieces back.
            let said = self
                .keep_note_retired(&gone)
                .and_then(|()| self.sync_with(&store).map(|_| ()));
            if let Err(e) = said {
                r.not_noted = Some(e.to_string());
            }
        }
        Ok(r)
    }

    /// Pieces only retired versions need, as far as this device can name them.
    /// A tip and the newest version of a path by each writer are never counted,
    /// whatever a note says, since a sweep never retires one.
    pub(crate) fn keep_retired_pieces(&self) -> Result<BTreeSet<String>, Error> {
        let mut gone = BTreeSet::new();
        if self.need_circle().is_err() {
            return Ok(gone); // not in a circle: nothing is retired
        }
        let log = self.keep_log()?;
        if log.retired.is_empty() {
            return Ok(gone);
        }
        let mut newest = BTreeMap::new();
        for (k, _) in log.entries.iter().filter(|(k, _)| k.is_there()) {
            let top = newest.entry((&k.path, k.author)).or_insert(k.seq);
            *top = (*top).max(k.seq);
        }
        let nowhere = ListedStore::new();
        let mut needed = BTreeSet::new();
        for (k, _) in &log.entries {
            // One record that cannot be worked out must not stop a sync.
            let Ok(n) = self.sweep_needs(k, &nowhere) else {
                continue;
            };
            let retired = log.retired.contains_key(&(k.author, k.seq))
                && log.replaced.contains(&(k.author, k.seq))
                && newest.get(&(&k.path, k.author)) != Some(&k.seq);
            let into = if retired { &mut gone } else { &mut needed };
            into.extend(n.parts);
            into.extend(n.manifest);
        }
        let named = self.named_elsewhere();
        if !gone.is_empty() {
            needed.extend(self.db_piece_names(&[])?);
        }
        gone.retain(|name| !needed.contains(name) && !is_named(&named, name));
        Ok(gone)
    }
}
