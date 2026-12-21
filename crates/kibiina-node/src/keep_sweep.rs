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
//! - It keeps the newest `keep_versions` of every path and every version newer
//!   than `keep_days`, and never touches a piece younger than `min_piece_age`.
//! - If it cannot read what a kept version needs, or the log holds entries it
//!   cannot judge, it removes nothing and says why.
//! - Unless asked to apply, it removes nothing at all and only counts.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::Duration;

use kibiina_core::error::Error;
use kibiina_core::hex;
use kibiina_sync::{BlindStore, DirBlindStore};

use crate::blob::BlobRef;
use crate::keep::Kept;
use crate::keep_big;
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
    pub fn keep_sweep(&self, store_dir: &Path, opts: &SweepOptions) -> Result<SweepReport, Error> {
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
        let newest = opts.keep_versions.max(1);

        let mut keep = BTreeSet::new();
        let mut retired: Vec<&Kept> = Vec::new();
        for (path, versions) in &by_path {
            let first_kept = versions.len().saturating_sub(newest);
            for (i, (k, ms)) in versions.iter().enumerate() {
                if i < first_kept && now.saturating_sub(*ms) >= window {
                    r.versions_retired += 1;
                    retired.push(k);
                    continue;
                }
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
            }
        }
        if !r.blocked.is_empty() {
            return Ok(r); // a sweep that cannot be sure removes nothing
        }

        // One retired version at a time, so memory stays near one version's
        // pieces. Parts go before the manifest, so a cut sweep never leaves
        // parts that no list names.
        let mut seen = BTreeSet::new();
        for k in retired {
            let n = match self.sweep_needs(k, &store) {
                Ok(n) if n.complete => n,
                _ => {
                    r.unlisted += 1;
                    continue;
                }
            };
            for name in n.parts.into_iter().chain(n.manifest) {
                if keep.contains(&name) {
                    continue; // a kept version shares this piece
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
                        Ok(()) => {}
                        Err(x) if x.kind() == std::io::ErrorKind::NotFound => {}
                        Err(x) => return Err(io(x)),
                    }
                }
            }
        }
        r.applied = opts.apply;
        Ok(r)
    }
}
