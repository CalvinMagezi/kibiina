//! Keeping a folder of files in a circle (BRIEF-04 phase B, consumer 0).
//!
//! One entry per changed file. The entry says which path, and where its bytes
//! are (a blob, spec 07). The protocol reads none of it (ADR-0004): this is an
//! app layer, and the text format below belongs to it.
//!
//! ```text
//! keep.file   keep/1 / path <p> / size <n> / epoch <n> / content <hex> / chunk <hex> ...
//! keep.gone   keep/1 / path <p>
//! ```
//!
//! Rules that keep a hostile writer from doing harm. Entries are untrusted
//! input, since any writer may add one:
//!
//! - A path is relative, slash separated, with no `..`, no empty part, no
//!   control character, no `\` or `:`, and no part that starts with a dot. That
//!   last rule also keeps `.git` and `.ssh` out of anywhere we write.
//! - Nothing is written through a symbolic link, and none is followed on keep.
//! - A size field is checked against the chunk list before anything is read,
//!   so a small entry cannot make us allocate a large buffer.
//! - Fetch never overwrites a local file whose bytes were not kept first.
//!   Nothing a person typed is lost by running it.
//!
//! The newest entry for a path, in replay order, is the file as the circle
//! sees it. Two devices that change one file between syncs both stay in the
//! history, and one wins. No conflict is shown yet (G-057).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use kibiina_backup::Waiting;
use kibiina_core::entry::EntryClass;
use kibiina_core::error::Error;
use kibiina_core::hex;
use kibiina_core::ids::{DeviceId, Epoch};
use kibiina_crypto::Suite;
use kibiina_sync::BlindStore;

use crate::blob::{BlobRef, CHUNK_BYTES, MAX_BLOB_BYTES, chunk_size, content_hash};
use crate::keep_big::{self, BigRef, KIND_BIG, MAX_BIG_BYTES};
use crate::profile::{Profile, io};

pub const KIND_FILE: &str = "keep.file";
pub const KIND_GONE: &str = "keep.gone";
const MAGIC: &str = "keep/1";
const MAX_PATH_BYTES: usize = 240;
const MAX_PART_BYTES: usize = 120;

/// A file as the circle holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub path: String,
    pub author: DeviceId,
    pub seq: u64,
    /// A file that fits one blob. `None` when the newest entry says the file
    /// was removed, or holds a big file (see `big`).
    pub file: Option<BlobRef>,
    /// A file over one blob (ADR-0036): its parts are listed in a manifest.
    pub big: Option<BigRef>,
}

impl Kept {
    /// Is the file there, small or big?
    pub fn is_there(&self) -> bool {
        self.file.is_some() || self.big.is_some()
    }

    /// What identifies these bytes: a blob's content hash, or a big file's identity.
    pub fn identity(&self) -> Option<[u8; 32]> {
        self.file
            .as_ref()
            .map(|f| f.content)
            .or(self.big.as_ref().map(|b| b.identity))
    }
}

/// What the circle holds now, and every version it has ever held per path.
#[derive(Debug, Default)]
pub struct KeepView {
    pub latest: BTreeMap<String, Kept>,
    pub history: BTreeMap<String, BTreeSet<[u8; 32]>>,
    /// Entries with a payload we refused to read (not valid keep text).
    pub unreadable: usize,
}

/// The kept-file entries of the log, as read by [`Profile::keep_log`].
#[derive(Debug, Default)]
pub(crate) struct KeepLog {
    /// Each entry with the wall time it was written (milliseconds).
    pub entries: Vec<(Kept, u64)>,
    /// Entries with a payload we refused to read.
    pub unreadable: usize,
    /// Entries whose key this device does not hold.
    pub unseen: usize,
}

/// What `keep` did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct KeepReport {
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
    pub unchanged: usize,
    pub bytes_sealed: u64,
    /// `(path, why)` for files left out.
    pub skipped: Vec<(String, String)>,
}

/// What `keep_free_sent` did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FreeReport {
    /// Sealed pieces removed from this device, and the bytes they held.
    pub freed: usize,
    pub bytes: u64,
    /// Pieces left because a shared place does not hold them yet.
    pub unsent: usize,
    /// Pieces left because they are newer than the age asked for.
    pub too_new: usize,
}

/// What `fetch` did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FetchReport {
    pub written: usize,
    pub removed: usize,
    pub unchanged: usize,
    /// Files whose pieces have not reached this device or the folder yet.
    pub waiting: Vec<String>,
    /// `(path, why)` for files left alone.
    pub skipped: Vec<(String, String)>,
}

/// What a fetch would still have to read from the store that costs money: what
/// is not on this device and not in a free store (G-310).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Needed {
    /// Files that need at least one piece from it.
    pub files: usize,
    /// About how many bytes of file, not counting the road's own overhead.
    pub bytes: u64,
}

/// A file `fetch` has decided to write, and where.
enum Write<'a> {
    Small(&'a BlobRef),
    Big(&'a BigRef),
}

/// Check a path from an entry or from the disk.
pub fn check_path(p: &str) -> Result<(), &'static str> {
    if p.is_empty() || p.len() > MAX_PATH_BYTES {
        return Err("the path is empty or too long");
    }
    for part in p.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err("the path has an empty part or goes up a folder");
        }
        if part.starts_with('.') {
            return Err("hidden names are not kept");
        }
        if part.len() > MAX_PART_BYTES {
            return Err("a name in the path is too long");
        }
        if part
            .chars()
            .any(|c| c.is_control() || c == '\\' || c == ':')
        {
            return Err("the name has a character that is not allowed");
        }
        if part.ends_with(' ') || part.ends_with('.') {
            return Err("a name ends with a space or a dot");
        }
    }
    Ok(())
}

fn encode_file(path: &str, r: &BlobRef) -> Vec<u8> {
    let mut s = format!(
        "{MAGIC}\npath {path}\nsize {}\nepoch {}\ncontent {}\n",
        r.size,
        r.epoch.0,
        hex::encode(&r.content)
    );
    for c in &r.chunks {
        s.push_str(&format!("chunk {}\n", hex::encode(c)));
    }
    s.into_bytes()
}

fn encode_gone(path: &str) -> Vec<u8> {
    format!("{MAGIC}\npath {path}\n").into_bytes()
}

fn field<'a>(line: Option<&'a str>, name: &str) -> Result<&'a str, Error> {
    line.and_then(|l| l.strip_prefix(name))
        .and_then(|l| l.strip_prefix(' '))
        .ok_or(Error::BadEncoding("a kept file's record is not valid"))
}

/// The `chunk` lines of a record, checked against the size they cover. The
/// writer picks the piece size from the file size (`chunk_size`), and a record
/// made when every piece was 64 KB is still read.
pub(crate) fn read_chunks<'a>(
    lines: impl Iterator<Item = &'a str>,
    size: u64,
    bad: impl Fn() -> Error,
) -> Result<Vec<[u8; 32]>, Error> {
    let now = (size as usize).div_ceil(chunk_size(size as usize));
    let before = (size as usize).div_ceil(CHUNK_BYTES);
    let most = now.max(before);
    let mut chunks = Vec::with_capacity(most);
    for l in lines {
        if chunks.len() == most {
            return Err(bad());
        }
        chunks.push(hex::decode_array::<32>(field(Some(l), "chunk")?)?);
    }
    if chunks.len() != now && chunks.len() != before {
        return Err(bad());
    }
    Ok(chunks)
}

/// Read a payload. Strict: anything unexpected is refused.
pub(crate) fn decode(kind: &str, payload: &[u8]) -> Result<(String, Option<BlobRef>), Error> {
    let bad = || Error::BadEncoding("a kept file's record is not valid");
    let text = std::str::from_utf8(payload).map_err(|_| bad())?;
    let mut lines = text.strip_suffix('\n').ok_or_else(bad)?.split('\n');
    if lines.next() != Some(MAGIC) {
        return Err(bad());
    }
    let path = field(lines.next(), "path")?.to_string();
    check_path(&path).map_err(|_| bad())?;
    if kind == KIND_GONE {
        return if lines.next().is_none() {
            Ok((path, None))
        } else {
            Err(bad())
        };
    }
    let size: u64 = field(lines.next(), "size")?.parse().map_err(|_| bad())?;
    let epoch: u32 = field(lines.next(), "epoch")?.parse().map_err(|_| bad())?;
    let content = hex::decode_array::<32>(field(lines.next(), "content")?)?;
    if size > MAX_BLOB_BYTES as u64 {
        return Err(bad());
    }
    let chunks = read_chunks(lines, size, bad)?;
    Ok((
        path,
        Some(BlobRef {
            epoch: Epoch(epoch),
            size,
            content,
            chunks,
        }),
    ))
}

/// Files found as `(path, full path)`, and `(path, why)` for those left out.
type Walked = (Vec<(String, PathBuf)>, Vec<(String, String)>);

/// Every regular, non-hidden file under `root`, as `(path, full path)`, and
/// what was left out. Links are never followed.
pub(crate) fn walk(root: &Path) -> Result<Walked, Error> {
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        for item in fs::read_dir(&dir).map_err(io)? {
            let item = item.map_err(io)?;
            let name = item.file_name().to_string_lossy().into_owned();
            let path = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if name.starts_with('.') {
                continue; // hidden: .git, .DS_Store and friends, left alone without a word
            }
            let meta = fs::symlink_metadata(item.path()).map_err(io)?;
            if meta.file_type().is_symlink() {
                skipped.push((path, "a link, not followed".into()));
            } else if meta.is_dir() {
                stack.push((item.path(), path));
            } else if meta.is_file() {
                match check_path(&path) {
                    Ok(()) => files.push((path, item.path())),
                    Err(why) => skipped.push((path, why.into())),
                }
            } else {
                skipped.push((path, "not an ordinary file".into()));
            }
        }
    }
    files.sort();
    skipped.sort();
    Ok((files, skipped))
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    write_atomic_with(path, |f| {
        use std::io::Write;
        f.write_all(bytes)
    })
}

/// Make `path` appear whole or not at all: `fill` writes a fresh file next to
/// it, which is flushed and renamed over `path`. Used with a closure for files
/// too big to hold in memory.
pub(crate) fn write_atomic_with(
    path: &Path,
    fill: impl FnOnce(&mut fs::File) -> std::io::Result<()>,
) -> Result<(), Error> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    // A name nobody can have planted: made fresh, and never through a link (G-133).
    let (tmp, mut file) = loop {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_file_name(format!(".kibiina-tmp-{}-{n}", std::process::id()));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(f) => break (tmp, f),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(io(e)),
        }
    };
    let done = fill(&mut file).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = done {
        let _ = fs::remove_file(&tmp);
        return Err(io(e));
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        io(e)
    })
}

/// Can `rel` under `root` be written? No part that exists may be a link, every
/// folder on the way must be a folder, and the file itself, if it exists, must
/// be an ordinary file.
fn safe_to_write(root: &Path, rel: &str) -> Result<(), &'static str> {
    let parts: Vec<&str> = rel.split('/').collect();
    let mut at = root.to_path_buf();
    for (i, part) in parts.iter().enumerate() {
        at.push(part);
        let meta = match fs::symlink_metadata(&at) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err("could not look at it"),
        };
        if meta.file_type().is_symlink() {
            return Err("a link is in the way");
        }
        let last = i + 1 == parts.len();
        if (last && !meta.is_file()) || (!last && !meta.is_dir()) {
            return Err("something else is in the way");
        }
    }
    Ok(())
}

impl Profile {
    pub(crate) fn stash_dir(&self, epoch: Epoch) -> PathBuf {
        self.dir.join("chunks").join(epoch.0.to_string())
    }

    /// Every kept-file entry that counts, in replay order, with the wall time it
    /// was written, how many could not be read, and how many are sealed under a
    /// key this device does not hold.
    pub(crate) fn keep_log(&self) -> Result<KeepLog, Error> {
        let c = self.need_circle()?;
        let mut log = KeepLog::default();
        for e in c.valid_replay() {
            let kind = e.header.kind.as_str();
            if e.header.class != EntryClass::Data
                || (kind != KIND_FILE && kind != KIND_GONE && kind != KIND_BIG)
            {
                continue;
            }
            let Some(payload) = c.log().payload(&e.id) else {
                log.unseen += 1; // the key has not arrived: not ours to judge yet
                continue;
            };
            let read = if kind == KIND_BIG {
                keep_big::decode(payload).map(|(path, big)| (path, None, Some(big)))
            } else {
                decode(kind, payload).map(|(path, file)| (path, file, None))
            };
            match read {
                Ok((path, file, big)) => log.entries.push((
                    Kept {
                        path,
                        author: e.header.author,
                        seq: e.header.seq,
                        file,
                        big,
                    },
                    e.header.hlc.wall_ms,
                )),
                Err(_) => log.unreadable += 1,
            }
        }
        Ok(log)
    }

    /// What the circle holds now.
    pub fn keep_view(&self) -> Result<KeepView, Error> {
        let log = self.keep_log()?;
        let mut v = KeepView {
            unreadable: log.unreadable,
            ..KeepView::default()
        };
        for (kept, _) in log.entries {
            if let Some(h) = kept.identity() {
                v.history.entry(kept.path.clone()).or_default().insert(h);
            }
            v.latest.insert(kept.path.clone(), kept);
        }
        Ok(v)
    }

    /// Save every new or changed file under `root` as entries. With `prune`,
    /// files the circle holds that are gone from `root` are recorded as
    /// removed. Without it a wrong or empty folder can never erase anything.
    pub fn keep_folder(&mut self, root: &Path, prune: bool) -> Result<KeepReport, Error> {
        let suite = Suite::default();
        let view = self.keep_view()?;
        let (files, skipped) = walk(root)?;
        let mut r = KeepReport {
            skipped,
            ..KeepReport::default()
        };
        let mut on_disk = BTreeSet::new();
        for (path, full) in files {
            on_disk.insert(path.clone());
            let meta = fs::metadata(&full).map_err(io)?;
            if meta.len() > MAX_BIG_BYTES {
                r.skipped.push((path, "bigger than 16 GiB".into()));
                continue;
            }
            if meta.len() > MAX_BLOB_BYTES as u64 {
                let before = view.latest.get(&path).and_then(|k| k.identity());
                match self.keep_big_file(&path, &full, before)? {
                    keep_big::Kept::Unchanged => r.unchanged += 1,
                    keep_big::Kept::Skipped(why) => r.skipped.push((path, why)),
                    keep_big::Kept::Written(bytes) => {
                        r.bytes_sealed += bytes;
                        if view.latest.get(&path).is_some_and(Kept::is_there) {
                            r.changed += 1;
                        } else {
                            r.added += 1;
                        }
                    }
                }
                continue;
            }
            let bytes = fs::read(&full).map_err(io)?;
            let content = content_hash(&suite.hasher, &bytes);
            let before = view.latest.get(&path).filter(|k| k.is_there());
            if before.is_some_and(|b| b.identity() == Some(content)) {
                r.unchanged += 1;
                continue;
            }
            let blob = if bytes.is_empty() {
                BlobRef {
                    epoch: self.need_circle()?.state().epoch,
                    size: 0,
                    content,
                    chunks: Vec::new(),
                }
            } else {
                let (blob, chunks) = self.blob_seal(&bytes)?;
                let dir = self.stash_dir(blob.epoch);
                fs::create_dir_all(&dir).map_err(io)?;
                for (hash, sealed) in &chunks {
                    let at = dir.join(hex::encode(hash));
                    if !at.exists() {
                        write_atomic(&at, sealed)?;
                    }
                }
                blob
            };
            // The pieces are on this device before the entry that needs them.
            self.write_entry(EntryClass::Data, KIND_FILE, &encode_file(&path, &blob))?;
            r.bytes_sealed += bytes.len() as u64;
            if before.is_some() {
                r.changed += 1;
            } else {
                r.added += 1;
            }
        }
        if prune {
            for (path, k) in &view.latest {
                if k.is_there() && !on_disk.contains(path) {
                    self.write_entry(EntryClass::Data, KIND_GONE, &encode_gone(path))?;
                    r.removed += 1;
                }
            }
        }
        Ok(r)
    }

    /// Send the pieces held on this device to the store. Safe to repeat and to
    /// cut off: a piece already there is left alone. Returns how many were sent.
    pub fn keep_send_chunks(&self, store: &dyn BlindStore) -> Result<usize, Error> {
        let root = self.dir.join("chunks");
        let Ok(epochs) = fs::read_dir(&root) else {
            return Ok(0); // nothing was ever kept here
        };
        let mut sent = 0;
        for e in epochs {
            let e = e.map_err(io)?;
            let Some(n) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
                continue;
            };
            let dir = self.blob_dir(Epoch(n))?;
            let have: BTreeSet<String> = store
                .list(&dir)
                .map_err(|x| Error::Storage(x.to_string()))?
                .into_iter()
                .collect();
            for f in fs::read_dir(e.path()).map_err(io)? {
                let f = f.map_err(io)?;
                let name = f.file_name().to_string_lossy().into_owned();
                if name.len() != 64 || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
                    continue; // a half written file or something else: not ours
                }
                if have.contains(&format!("{dir}{name}")) {
                    continue;
                }
                let bytes = fs::read(f.path()).map_err(io)?;
                if store
                    .put_if_absent(&format!("{dir}{name}"), &bytes)
                    .map_err(|x| Error::Storage(x.to_string()))?
                {
                    sent += 1;
                }
            }
        }
        Ok(sent)
    }

    /// Give back the space the sealed copies of kept files take on this device
    /// (G-280). Keeping a file seals a copy of it here so the entry is never ahead
    /// of its pieces, and fetching from a store caches the pieces it reads. Once
    /// every store this device uses holds a piece, and the piece is `min_age` old,
    /// the copy here is only a second copy and goes. A piece any store lacks is
    /// never removed, so this cannot make the circle's only copy of a file
    /// disappear. If a store is later lost, the device still has the file in
    /// its folder, and keeping it again makes the pieces afresh.
    pub fn keep_free_sent(
        &self,
        stores: &[&dyn BlindStore],
        min_age: std::time::Duration,
    ) -> Result<FreeReport, Error> {
        let mut r = FreeReport::default();
        if stores.is_empty() {
            return Ok(r); // nothing to be sure of
        }
        let root = self.dir.join("chunks");
        let Ok(epochs) = fs::read_dir(&root) else {
            return Ok(r);
        };
        for e in epochs {
            let e = e.map_err(io)?;
            let Some(n) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
                continue;
            };
            let dir = self.blob_dir(Epoch(n))?;
            let mut held: Vec<BTreeSet<String>> = Vec::new();
            for s in stores {
                held.push(
                    s.list(&dir)
                        .map_err(|x| Error::Storage(x.to_string()))?
                        .into_iter()
                        .collect(),
                );
            }
            for f in fs::read_dir(e.path()).map_err(io)? {
                let f = f.map_err(io)?;
                let name = f.file_name().to_string_lossy().into_owned();
                if name.len() != 64 || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
                    continue; // a half written file or something else: not ours
                }
                let full = format!("{dir}{name}");
                if !held.iter().all(|h| h.contains(&full)) {
                    r.unsent += 1;
                    continue;
                }
                let meta = f.metadata().map_err(io)?;
                let age = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .unwrap_or_default();
                if age < min_age {
                    r.too_new += 1;
                    continue;
                }
                match fs::remove_file(f.path()) {
                    Ok(()) => {
                        r.freed += 1;
                        r.bytes += meta.len();
                    }
                    Err(x) if x.kind() == std::io::ErrorKind::NotFound => {}
                    Err(x) => return Err(io(x)),
                }
            }
        }
        Ok(r)
    }

    /// How many pieces of kept files are on this device and not in the store,
    /// for `status` (G-044). Reads names and sizes, not the pieces.
    pub fn keep_waiting(&self, store: &dyn BlindStore) -> Result<Waiting, Error> {
        let mut w = Waiting::default();
        let root = self.dir.join("chunks");
        let Ok(epochs) = fs::read_dir(&root) else {
            return Ok(w);
        };
        for e in epochs {
            let e = e.map_err(io)?;
            let Some(n) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
                continue;
            };
            let dir = self.blob_dir(Epoch(n))?;
            let have: BTreeSet<String> = store
                .list(&dir)
                .map_err(|x| Error::Storage(x.to_string()))?
                .into_iter()
                .collect();
            for f in fs::read_dir(e.path()).map_err(io)? {
                let f = f.map_err(io)?;
                let name = f.file_name().to_string_lossy().into_owned();
                if name.len() != 64
                    || !name.bytes().all(|b| b.is_ascii_hexdigit())
                    || have.contains(&format!("{dir}{name}"))
                {
                    continue;
                }
                let meta = f.metadata().map_err(io)?;
                w.pieces += 1;
                w.bytes += meta.len();
                let made = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64);
                w.oldest_ms = match (w.oldest_ms, made) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
            }
        }
        Ok(w)
    }

    /// The pieces of one file, from this device or else from the stores, tried
    /// in the order given (cheapest first). `None` when some have not arrived.
    /// A piece from a store is checked before it is kept. A damaged one is
    /// passed over for the next store, and is an error, not a miss, only when
    /// no store has a good copy.
    pub(crate) fn keep_pieces(
        &self,
        blob: &BlobRef,
        stores: &[&dyn BlindStore],
    ) -> Result<Option<Vec<Vec<u8>>>, Error> {
        let stash = self.stash_dir(blob.epoch);
        let mut out = Vec::with_capacity(blob.chunks.len());
        for want in &blob.chunks {
            let name = hex::encode(want);
            let local = stash.join(&name);
            let bytes = if let Ok(b) = fs::read(&local) {
                b
            } else {
                if stores.is_empty() {
                    return Ok(None);
                }
                let dir = self.blob_dir(blob.epoch)?;
                let Some(b) = read_piece(stores, &format!("{dir}{name}"), want)? else {
                    return Ok(None);
                };
                fs::create_dir_all(&stash).map_err(io)?;
                write_atomic(&local, &b)?;
                b
            };
            out.push(bytes);
        }
        Ok(Some(out))
    }

    /// Write the circle's files into `root`. A local file is replaced only if
    /// its bytes were kept before, so nothing typed here is lost.
    pub fn keep_fetch(
        &self,
        root: &Path,
        store: Option<&dyn BlindStore>,
    ) -> Result<FetchReport, Error> {
        let r = self.keep_fetch_asking(root, &[], store, &mut |_| true)?;
        Ok(r.unwrap_or_default())
    }

    /// Like [`Self::keep_fetch`], reading each piece from this device first,
    /// then the `free` stores (a shared folder), then `paid` (a hub), so data
    /// is spent only on what nothing nearer has (G-312). Before reading any
    /// piece, `ask` is told what `paid` would have to give. `Ok(None)` when it
    /// says no: then nothing on the disk was changed.
    pub fn keep_fetch_asking(
        &self,
        root: &Path,
        free: &[&dyn BlindStore],
        paid: Option<&dyn BlindStore>,
        ask: &mut dyn FnMut(&Needed) -> bool,
    ) -> Result<Option<FetchReport>, Error> {
        let view = self.keep_view()?;
        fs::create_dir_all(root).map_err(io)?;
        let mut r = FetchReport::default();
        let mut removals = Vec::new();
        let mut writes = Vec::new();
        for (path, k) in &view.latest {
            if let Err(why) = safe_to_write(root, path) {
                r.skipped.push((path.clone(), why.into()));
                continue;
            }
            let dest = root.join(path);
            let local = if dest.exists() {
                Some(keep_big::identity_of_file(&dest)?)
            } else {
                None
            };
            let saved = |h: &[u8; 32]| view.history.get(path).is_some_and(|s| s.contains(h));
            let (write, want) = match (&k.file, &k.big) {
                (None, None) => {
                    match local {
                        None => {}
                        Some(h) if saved(&h) => removals.push(dest),
                        Some(_) => r.skipped.push((
                            path.clone(),
                            "removed elsewhere, but this copy has changes that were never kept"
                                .into(),
                        )),
                    }
                    continue;
                }
                (None, Some(big)) => (Write::Big(big), big.identity),
                (Some(blob), _) => (Write::Small(blob), blob.content),
            };
            if local == Some(want) {
                r.unchanged += 1;
            } else if local.is_some_and(|h| !saved(&h)) {
                r.skipped.push((
                    path.clone(),
                    "this copy has changes that were never kept: run keep first".into(),
                ));
            } else {
                writes.push((path, dest, write));
            }
        }

        if !ask(&self.keep_needed(&writes, free)?) {
            return Ok(None);
        }

        let mut stores = free.to_vec();
        stores.extend(paid);
        for dest in removals {
            fs::remove_file(&dest).map_err(io)?;
            r.removed += 1;
        }
        for (path, dest, write) in writes {
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(io)?;
            }
            let done = match write {
                Write::Big(big) => self.keep_big_fetch(big, &stores, &dest)?,
                Write::Small(blob) => {
                    let bytes = if blob.chunks.is_empty() {
                        Some(Vec::new())
                    } else {
                        match self.keep_pieces(blob, &stores)? {
                            Some(p) => Some(self.blob_open(blob, &p)?),
                            None => None,
                        }
                    };
                    match bytes {
                        Some(b) => {
                            write_atomic(&dest, &b)?;
                            true
                        }
                        None => false,
                    }
                }
            };
            if done {
                r.written += 1;
            } else {
                r.waiting.push(path.clone());
            }
        }
        Ok(Some(r))
    }

    /// What these writes lack here and in the free stores. Reads only this
    /// device and the free stores, never the one that costs money.
    fn keep_needed(
        &self,
        writes: &[(&String, PathBuf, Write<'_>)],
        free: &[&dyn BlindStore],
    ) -> Result<Needed, Error> {
        let mut held = BTreeMap::new();
        let mut counted = BTreeSet::new();
        let mut needed = Needed::default();
        for (_, _, write) in writes {
            let mut bytes = 0;
            match write {
                Write::Small(blob) => {
                    bytes = self.keep_missing(blob, free, &mut held, &mut counted)?;
                }
                Write::Big(big) => {
                    let manifest =
                        self.keep_missing(&big.manifest, free, &mut held, &mut counted)?;
                    let parts = if manifest == 0 {
                        self.keep_pieces(&big.manifest, free)?
                            .and_then(|p| self.blob_open(&big.manifest, &p).ok())
                            .and_then(|m| keep_big::decode_manifest(&m, big).ok())
                    } else {
                        None
                    };
                    match parts {
                        Some(parts) => {
                            for part in &parts {
                                bytes += self.keep_missing(part, free, &mut held, &mut counted)?;
                            }
                        }
                        // Without the list of parts, count the whole file.
                        None => bytes = manifest + big.total,
                    }
                }
            }
            if bytes > 0 {
                needed.files += 1;
                needed.bytes += bytes;
            }
        }
        Ok(needed)
    }

    /// About how many bytes of one blob are neither here nor in a free store.
    /// A piece two files share is counted once.
    fn keep_missing(
        &self,
        blob: &BlobRef,
        free: &[&dyn BlindStore],
        held: &mut BTreeMap<String, BTreeSet<String>>,
        counted: &mut BTreeSet<[u8; 32]>,
    ) -> Result<u64, Error> {
        if blob.chunks.is_empty() {
            return Ok(0);
        }
        let stash = self.stash_dir(blob.epoch);
        let dir = self.blob_dir(blob.epoch)?;
        let there = held.entry(dir.clone()).or_insert_with(|| {
            // A free store that cannot be listed holds nothing for us.
            free.iter()
                .filter_map(|s| s.list(&dir).ok())
                .flatten()
                .collect()
        });
        let missing = blob
            .chunks
            .iter()
            .filter(|c| {
                let name = hex::encode(*c);
                !stash.join(&name).exists()
                    && !there.contains(&format!("{dir}{name}"))
                    && counted.insert(**c)
            })
            .count() as u64;
        Ok((blob.size * missing).div_ceil(blob.chunks.len() as u64))
    }
}

/// One piece by name from the first store that has a good copy.
fn read_piece(
    stores: &[&dyn BlindStore],
    name: &str,
    want: &[u8; 32],
) -> Result<Option<Vec<u8>>, Error> {
    use kibiina_core::crypto::Hasher;
    let hasher = Suite::default().hasher;
    let mut trouble = None;
    for store in stores {
        match store.get(name) {
            Ok(Some(b)) if hasher.hash(crate::blob::LABEL_BLOB_CHUNK, &[&b]) == *want => {
                return Ok(Some(b));
            }
            Ok(Some(_)) => {
                trouble = Some(Error::BadEncoding(
                    "a piece of a file was damaged on the way",
                ));
            }
            Ok(None) => {}
            Err(x) => trouble = Some(Error::Storage(x.to_string())),
        }
    }
    trouble.map_or(Ok(None), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(size: u64, chunks: usize) -> Vec<u8> {
        let mut s = format!(
            "keep/1\npath a.txt\nsize {size}\nepoch 0\ncontent {}\n",
            "ab".repeat(32)
        );
        for _ in 0..chunks {
            s.push_str(&format!("chunk {}\n", "cd".repeat(32)));
        }
        s.into_bytes()
    }

    #[test]
    fn a_record_must_agree_with_itself() {
        assert!(decode(KIND_FILE, &file(100, 1)).is_ok());
        assert!(decode(KIND_FILE, &file(0, 0)).is_ok());
        assert!(decode(KIND_FILE, &file(CHUNK_BYTES as u64 + 1, 2)).is_ok());
        // Small files are cut in 16 KB pieces now. Records made with 64 KB pieces
        // are still read, and a count that fits neither is refused.
        assert!(decode(KIND_FILE, &file(CHUNK_BYTES as u64 + 1, 5)).is_ok());
        assert!(decode(KIND_FILE, &file(CHUNK_BYTES as u64 + 1, 3)).is_err());
        // Too few or too many pieces for the size, a size past the limit.
        assert!(decode(KIND_FILE, &file(100, 0)).is_err());
        assert!(decode(KIND_FILE, &file(100, 2)).is_err());
        assert!(decode(KIND_FILE, &file(MAX_BLOB_BYTES as u64 + 1, 513)).is_err());
        // Extra lines, a missing newline, wrong order, another version.
        let mut extra = file(100, 1);
        extra.extend_from_slice(b"x y\n");
        assert!(decode(KIND_FILE, &extra).is_err());
        assert!(decode(KIND_FILE, &file(100, 1)[..file(100, 1).len() - 1]).is_err());
        assert!(decode(KIND_FILE, b"keep/2\npath a\n").is_err());
        assert!(decode(KIND_GONE, b"keep/1\npath a.txt\nsize 1\n").is_err());
        assert!(decode(KIND_GONE, b"keep/1\npath a.txt\n").is_ok());
    }

    #[test]
    fn paths_are_checked_the_same_way_in_both_directions() {
        for ok in ["a", "a b.txt", "dir/file.tar.gz", "ünï.txt"] {
            assert!(check_path(ok).is_ok(), "{ok}");
        }
        for bad in [
            "", "/a", "a/", "a/./b", "a/../b", ".a", "a/.b", "a\\b", "a:b", "a\nb", "a ", "a.",
        ] {
            assert!(check_path(bad).is_err(), "{bad:?}");
        }
        assert!(check_path(&"x".repeat(MAX_PATH_BYTES + 1)).is_err());
    }
}
