//! Keeping a folder of files in a circle (BRIEF-04 phase B, consumer 0).
//!
//! One entry per changed file. The entry says which path, and where its bytes
//! are (a blob, spec 07). The protocol reads none of it (ADR-0004): this is an
//! app layer, and the text format below belongs to it.
//!
//! ```text
//! keep.file   keep/2 / path <p> / links / size <n> / epoch <n> / content <hex> / chunk <hex> ...
//! keep.gone   keep/2 / path <p> / links
//! links       (from <entry id>)* (over <entry id>)*
//! ```
//!
//! `keep/1` records, which have no links, are still read (`keep_links`).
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
//! A phone's date does not decide which version is in use. Each record names
//! the versions it replaces, and a version nothing has replaced is a tip
//! (ADR-0042). With one tip, that is the file. With several, devices changed it
//! apart: replay order picks one, the others stay in the history, and each
//! device is told once, with the way to get them back (`keep_history`,
//! ADR-0049).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use kibiina_backup::Waiting;
use kibiina_core::entry::EntryClass;
use kibiina_core::entry::Hlc;
use kibiina_core::error::Error;
use kibiina_core::hex;
use kibiina_core::hlc::is_clock_suspect;
use kibiina_core::ids::{DeviceId, EntryId, Epoch};
use kibiina_crypto::Suite;
use kibiina_sync::{BlindStore, StoreError};

use crate::blob::{
    BlobRef, CHUNK_BYTES, MAX_BLOB_BYTES, SMALL_CHUNK_BYTES, chunk_size, content_hash,
};
use crate::keep_big::{self, BigRef, KIND_BIG, MAX_BIG_BYTES};
use crate::keep_history::{
    self, Brought, KIND_OVER, KIND_RETIRED, Parents, Rival, Seen, VersionId,
};
use crate::keep_links::{self, Links, Pending};
use crate::keep_named::put_under;
use crate::keep_names::{
    HELD_OPEN, cannot_hold, case_twins, folds_case, held_open, known_spelling, windows_own,
};
use crate::keep_space::{self, FreeSpace, NoRoom, Wants};
use crate::profile::{Profile, io, now_ms};

pub use kibiina_release::check_path;

pub const KIND_FILE: &str = "keep.file";
pub const KIND_GONE: &str = "keep.gone";
/// What sealing adds to a piece.
const SEAL_BYTES: usize = 16;

/// A file as the circle holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub path: String,
    pub author: DeviceId,
    pub seq: u64,
    /// The entry that says so: what a later version names to replace it.
    pub id: EntryId,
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

    /// Bytes in the file. `None` for a removal.
    pub fn size(&self) -> Option<u64> {
        self.file
            .as_ref()
            .map(|f| f.size)
            .or(self.big.as_ref().map(|b| b.total))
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
    /// Each entry with the wall time it was written (milliseconds), in replay
    /// order.
    pub entries: Vec<(Kept, u64)>,
    /// Entries with a payload we refused to read.
    pub unreadable: usize,
    /// Entries whose key this device does not hold.
    pub unseen: usize,
    /// What each version was made from, where its writer said. This is what
    /// finds changes made apart.
    pub parents: Parents,
    /// What each version replaces: what it was made from, and the other tips
    /// its writer could see.
    pub past: Parents,
    /// Versions something replaces. The others are tips.
    pub replaced: BTreeSet<VersionId>,
    /// Versions a sweep noted as removed: when, and which device said so.
    pub retired: BTreeMap<VersionId, (u64, DeviceId)>,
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
    /// Another device changed these since this folder last had them. What was
    /// just saved replaces them, and they are still in the history.
    pub rivals: Vec<Rival>,
    /// Not touched here since this folder last had them, but changed elsewhere.
    /// Nothing was saved over the newer version: `fetch` brings it here.
    pub behind: Vec<String>,
    /// With `prune`: kept, not in this folder, and never was (G-859). Not
    /// taken as removed.
    pub never_here: Vec<String>,
    /// Replaced a version dated more than a day ahead: some device's date is
    /// wrong.
    pub misdated: Vec<Rival>,
}

/// What `keep_free_sent` did.
/// What [`Profile::keep_send_chunks`] did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SentPieces {
    pub sent: usize,
    /// Pieces the store had no room for. They stay here and go later.
    pub held_back: u64,
    pub why: Option<kibiina_sync::NoRoom>,
}

/// One more piece that waits on this device.
fn add_waiting(w: &mut Waiting, meta: &fs::Metadata) {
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
    /// Files left out because they do not fit on this disk.
    pub no_room: Vec<NoRoom>,
    /// Changed apart from what was written, said once.
    pub rivals: Vec<Rival>,
}

/// Where a fetch may read from and how much room it has.
#[derive(Clone, Copy, Default)]
pub struct Roads<'a> {
    /// Stores that cost nothing, such as a shared folder.
    pub free: &'a [&'a dyn BlindStore],
    /// A store that costs data: a hub. Read last.
    pub paid: Option<&'a dyn BlindStore>,
    /// Free disk space, checked before anything is read. `None` checks nothing.
    pub room: Option<FreeSpace<'a>>,
}

impl<'a> Roads<'a> {
    fn all(&self) -> Vec<&'a dyn BlindStore> {
        let mut stores = self.free.to_vec();
        stores.extend(self.paid);
        stores
    }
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

impl<'a> Write<'a> {
    fn of(k: &'a Kept) -> Option<Self> {
        match (&k.file, &k.big) {
            (Some(blob), _) => Some(Write::Small(blob)),
            (None, Some(big)) => Some(Write::Big(big)),
            (None, None) => None,
        }
    }
}

fn encode_file(path: &str, links: &Links, r: &BlobRef) -> Vec<u8> {
    let mut s = keep_links::head(path, links);
    s += &format!(
        "size {}\nepoch {}\ncontent {}\n",
        r.size,
        r.epoch.0,
        hex::encode(&r.content)
    );
    for c in &r.chunks {
        s.push_str(&format!("chunk {}\n", hex::encode(c)));
    }
    s.into_bytes()
}

fn encode_gone(path: &str, links: &Links) -> Vec<u8> {
    keep_links::head(path, links).into_bytes()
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

/// A `keep.file` or `keep.gone` record. `links` is `None` for `keep/1`.
#[derive(Debug)]
pub(crate) struct Decoded {
    pub path: String,
    pub links: Option<Links>,
    pub file: Option<BlobRef>,
}

/// Read a payload. Strict: anything unexpected is refused.
pub(crate) fn decode(kind: &str, payload: &[u8]) -> Result<Decoded, Error> {
    let bad = || Error::BadEncoding("a kept file's record is not valid");
    let text = std::str::from_utf8(payload).map_err(|_| bad())?;
    let mut lines = text
        .strip_suffix('\n')
        .ok_or_else(bad)?
        .split('\n')
        .peekable();
    let (path, links) = keep_links::read_head(&mut lines)?;
    if kind == KIND_GONE {
        return if lines.next().is_none() {
            Ok(Decoded {
                path,
                links,
                file: None,
            })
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
    Ok(Decoded {
        path,
        links,
        file: Some(BlobRef {
            epoch: Epoch(epoch),
            size,
            content,
            chunks,
        }),
    })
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
            if name.starts_with('.') || windows_own(&name, rel.is_empty()) {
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
    kibiina_sync::place::replace(&tmp, path).map_err(|e| {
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
        if let Some(why) = cannot_hold(part) {
            return Err(why);
        }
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
        let mut pending = Pending::default();
        for e in c.valid_replay() {
            let kind = e.header.kind.as_str();
            if e.header.class != EntryClass::Data {
                continue;
            }
            // Notes only explain. One that cannot be read is passed over, and
            // never stops a sweep.
            if kind == KIND_OVER || kind == KIND_RETIRED {
                let Some(payload) = c.log().payload(&e.id) else {
                    continue;
                };
                if kind == KIND_OVER {
                    for (seq, from) in keep_history::decode_over(payload).unwrap_or_default() {
                        pending.note((e.header.author, seq), from);
                    }
                } else {
                    for id in keep_history::decode_retired(payload).unwrap_or_default() {
                        log.retired
                            .entry(id)
                            .or_insert((e.header.hlc.wall_ms, e.header.author));
                    }
                }
                continue;
            }
            if kind != KIND_FILE && kind != KIND_GONE && kind != KIND_BIG {
                continue;
            }
            let Some(payload) = c.log().payload(&e.id) else {
                log.unseen += 1; // the key has not arrived: not ours to judge yet
                continue;
            };
            let read = if kind == KIND_BIG {
                keep_big::decode(payload).map(|d| (d.path, d.links, None, Some(d.big)))
            } else {
                decode(kind, payload).map(|d| (d.path, d.links, d.file, None))
            };
            match read {
                Ok((path, links, file, big)) => {
                    pending.links.push(links);
                    log.entries.push((
                        Kept {
                            path,
                            author: e.header.author,
                            seq: e.header.seq,
                            id: e.id,
                            file,
                            big,
                        },
                        e.header.hlc.wall_ms,
                    ));
                }
                Err(_) => log.unreadable += 1,
            }
        }
        pending.resolve(&mut log);
        Ok(log)
    }

    /// What the circle holds now.
    pub fn keep_view(&self) -> Result<KeepView, Error> {
        Ok(view_of(&self.keep_log()?))
    }

    /// Save every new or changed file under `root` as entries. With `prune`,
    /// files the circle holds that are gone from `root` are recorded as
    /// removed. Without it a wrong or empty folder can never erase anything.
    pub fn keep_folder(&mut self, root: &Path, prune: bool) -> Result<KeepReport, Error> {
        self.keep_folder_in(root, "", prune)
    }

    /// `under` is `""` for the whole circle, or `name/` (ADR-0074).
    pub(crate) fn keep_folder_in(
        &mut self,
        root: &Path,
        under: &str,
        prune: bool,
    ) -> Result<KeepReport, Error> {
        let suite = Suite::default();
        let log = self.keep_log()?;
        let view = view_of(&log);
        let mut seen = self.keep_seen(root)?;
        let mine = self.device_id();
        let wrote_before = log.entries.iter().any(|(k, _)| k.author == mine);
        let (mut files, mut skipped) = walk(root)?;
        put_under(under, &mut files, &mut skipped);
        known_spelling(&mut files, &view.latest, || folds_case(root));
        let mut r = KeepReport {
            skipped,
            ..KeepReport::default()
        };
        let mut on_disk = BTreeSet::new();
        for (path, full) in files {
            on_disk.insert(path.clone());
            if held_open(&full) && fs::File::open(&full).is_err() {
                r.skipped.push((path, HELD_OPEN.into()));
                continue;
            }
            let meta = fs::metadata(&full).map_err(io)?;
            if meta.len() > MAX_BIG_BYTES {
                r.skipped.push((path, "bigger than 16 GiB".into()));
                continue;
            }
            // A folder that has not fetched must not save its old copy over a
            // newer one just because the two differ.
            if let Some(was) = held_before(&seen, &log, &path, view.latest.get(&path))
                && keep_big::identity_of_file(&full)? == was
            {
                r.unchanged += 1;
                r.behind.push(path);
                continue;
            }
            if meta.len() > MAX_BLOB_BYTES as u64 {
                let latest = view.latest.get(&path);
                let before = latest.and_then(|k| k.identity());
                let from = made_from(&seen, &log, &path, latest, mine, wrote_before);
                let links = links_for(&log, &seen, &path, latest, from);
                match self.keep_big_file(&path, &full, before, &links)? {
                    keep_big::Kept::Unchanged => {
                        r.unchanged += 1;
                        if let Some(k) = view.latest.get(&path) {
                            seen.hold(&path, (k.author, k.seq));
                        }
                    }
                    keep_big::Kept::Skipped(why) => r.skipped.push((path, why)),
                    keep_big::Kept::Written(bytes, seq, identity) => {
                        r.bytes_sealed += bytes;
                        note_misdated(&log, latest, &mut r.misdated);
                        if let Some(k) = changed_apart(latest, from, mine, Some(identity)) {
                            r.rivals.push(Rival::of(k));
                            seen.tell((k.author, k.seq));
                        }
                        seen.hold(&path, (mine, seq));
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
            if let Some(b) = before.filter(|b| b.identity() == Some(content)) {
                r.unchanged += 1;
                seen.hold(&path, (b.author, b.seq));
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
            let latest = view.latest.get(&path);
            let from = made_from(&seen, &log, &path, latest, mine, wrote_before);
            let links = links_for(&log, &seen, &path, latest, from);
            let record = encode_file(&path, &links, &blob);
            let written = self.write_entry(EntryClass::Data, KIND_FILE, &record)?;
            let seq = written.header.seq;
            note_misdated(&log, latest, &mut r.misdated);
            if let Some(k) = changed_apart(latest, from, mine, Some(content)) {
                r.rivals.push(Rival::of(k));
                seen.tell((k.author, k.seq));
            }
            seen.hold(&path, (mine, seq));
            r.bytes_sealed += bytes.len() as u64;
            if before.is_some() {
                r.changed += 1;
            } else {
                r.added += 1;
            }
        }
        if prune {
            // What this folder could not have held is not gone from it: a name
            // this system cannot write, or the twin in capitals of a file that
            // is there.
            let folded: BTreeSet<String> = on_disk.iter().map(|p| p.to_lowercase()).collect();
            let twins_share = folds_case(root);
            for (path, k) in view.latest.iter().filter(|(p, _)| p.starts_with(under)) {
                let could_not_hold = cannot_hold(path).is_some()
                    || path.split('/').any(|n| windows_own(n, false))
                    || (twins_share && folded.contains(&path.to_lowercase()));
                if k.is_there() && !on_disk.contains(path) && !could_not_hold {
                    // Deleted here means it was here once (G-859).
                    if seen.base(path).is_none() {
                        r.never_here.push(path.clone());
                        continue;
                    }
                    let from = made_from(&seen, &log, path, Some(k), mine, wrote_before);
                    let links = links_for(&log, &seen, path, Some(k), from);
                    let record = encode_gone(path, &links);
                    let written = self.write_entry(EntryClass::Data, KIND_GONE, &record)?;
                    let seq = written.header.seq;
                    note_misdated(&log, Some(k), &mut r.misdated);
                    if let Some(other) = changed_apart(Some(k), from, mine, None) {
                        r.rivals.push(Rival::of(other));
                        seen.tell((other.author, other.seq));
                    }
                    seen.hold(path, (mine, seq));
                    r.removed += 1;
                }
            }
        }
        seen.save()?;
        Ok(r)
    }

    /// Send the pieces held on this device to the store. Safe to repeat and to
    /// cut off: a piece already there is left alone. A store with no room for a
    /// piece (ADR-0045) is not an error: the piece stays here, is counted, and
    /// goes in a later round.
    pub fn keep_send_chunks(&self, store: &dyn BlindStore) -> Result<SentPieces, Error> {
        let root = self.dir.join("chunks");
        let mut out = SentPieces::default();
        let Ok(epochs) = fs::read_dir(&root) else {
            return Ok(out); // nothing was ever kept here
        };
        // Sending a retired piece again would undo the sweep and cost data.
        let retired = self.keep_retired_pieces()?;
        let mut held = Waiting::default();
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
                let full = format!("{dir}{name}");
                if have.contains(&full) || retired.contains(&full) {
                    continue;
                }
                let bytes = fs::read(f.path()).map_err(io)?;
                match store.put_if_absent(&full, &bytes) {
                    Ok(true) => out.sent += 1,
                    Ok(false) => {}
                    Err(StoreError::NoRoom(why)) => {
                        out.why = Some(why);
                        let meta = f.metadata().map_err(io)?;
                        add_waiting(&mut held, &meta);
                    }
                    Err(x) => return Err(Error::Storage(x.to_string())),
                }
            }
        }
        out.held_back = held.pieces;
        self.note_held_back(&store.place(), &held)?;
        Ok(out)
    }

    /// What the last send to `place` had to leave here for want of room, for
    /// `status` on a device that has no folder to look in.
    pub fn keep_held_back(&self, place: &str) -> Result<Waiting, Error> {
        let mut w = Waiting::default();
        if let Some(v) = self.store.kv_get(&format!("held_back/{place}"))?
            && v.len() == 24
        {
            let at = |i: usize| u64::from_be_bytes(v[i..i + 8].try_into().unwrap_or_default());
            w.pieces = at(0);
            w.bytes = at(8);
            w.oldest_ms = (at(16) > 0).then(|| at(16));
        }
        Ok(w)
    }

    fn note_held_back(&self, place: &str, w: &Waiting) -> Result<(), Error> {
        let key = format!("held_back/{place}");
        if w.pieces == 0 && self.store.kv_get(&key)?.is_none() {
            return Ok(());
        }
        let mut v = Vec::with_capacity(24);
        for n in [w.pieces, w.bytes, w.oldest_ms.unwrap_or(0)] {
            v.extend_from_slice(&n.to_be_bytes());
        }
        self.store.kv_set(&key, &v)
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
        self.free_sent(stores, min_age, true)
    }

    /// What [`Self::keep_free_sent`] would give back, removing nothing.
    pub fn keep_free_plan(
        &self,
        stores: &[&dyn BlindStore],
        min_age: std::time::Duration,
    ) -> Result<FreeReport, Error> {
        self.free_sent(stores, min_age, false)
    }

    fn free_sent(
        &self,
        stores: &[&dyn BlindStore],
        min_age: std::time::Duration,
        remove: bool,
    ) -> Result<FreeReport, Error> {
        let mut r = FreeReport::default();
        if stores.is_empty() {
            return Ok(r); // nothing to be sure of
        }
        let root = self.dir.join("chunks");
        let Ok(epochs) = fs::read_dir(&root) else {
            return Ok(r);
        };
        let retired = self.keep_retired_pieces()?;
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
                if !retired.contains(&full) && !held.iter().all(|h| h.contains(&full)) {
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
                let gone = if remove {
                    fs::remove_file(f.path())
                } else {
                    Ok(())
                };
                match gone {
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
        let retired = self.keep_retired_pieces()?;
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
                    || retired.contains(&format!("{dir}{name}"))
                {
                    continue;
                }
                let meta = f.metadata().map_err(io)?;
                add_waiting(&mut w, &meta);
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
        // A writer's record says how big the file is. A store must not be able
        // to hand over more than that just because the hash fits (G-281).
        let large = blob.chunks.len() as u64 == blob.size.div_ceil(CHUNK_BYTES as u64);
        let most = SEAL_BYTES
            + if large {
                CHUNK_BYTES
            } else {
                SMALL_CHUNK_BYTES
            };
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
                let Some(b) = read_piece(stores, &format!("{dir}{name}"), want, most)? else {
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
        let roads = Roads {
            paid: store,
            ..Roads::default()
        };
        let r = self.keep_fetch_asking(root, &roads, &mut |_| true)?;
        Ok(r.unwrap_or_default())
    }

    /// Like [`Self::keep_fetch`], reading each piece from this device first,
    /// then the free stores (a shared folder), then the paid one (a hub), so
    /// data is spent only on what nothing nearer has (G-312). A file that does
    /// not fit on the disk is left out before anything is read for it (G-281).
    /// Then `ask` is told what the paid store would have to give. `Ok(None)`
    /// when it says no: then nothing on the disk was changed.
    pub fn keep_fetch_asking(
        &self,
        root: &Path,
        roads: &Roads<'_>,
        ask: &mut dyn FnMut(&Needed) -> bool,
    ) -> Result<Option<FetchReport>, Error> {
        self.keep_fetch_in(root, "", roads, ask)
    }

    /// `under` is `""` for the whole circle, or `name/` (ADR-0074).
    pub(crate) fn keep_fetch_in(
        &self,
        root: &Path,
        under: &str,
        roads: &Roads<'_>,
        ask: &mut dyn FnMut(&Needed) -> bool,
    ) -> Result<Option<FetchReport>, Error> {
        let log = self.keep_log()?;
        let view = view_of(&log);
        fs::create_dir_all(root).map_err(io)?;
        let mut seen = self.keep_seen(root)?;
        let mut r = FetchReport::default();
        let mut removals = Vec::new();
        let mut writes = Vec::new();
        // Paths this folder holds the newest of when this is done.
        let mut held: Vec<&Kept> = Vec::new();
        let there = view.latest.iter().filter(|(_, k)| k.is_there());
        let mut twins = case_twins(there.map(|(p, _)| p));
        if !twins.is_empty() && !folds_case(root) {
            twins.clear();
        }
        for (path, k) in &view.latest {
            let Some(here) = path.strip_prefix(under) else {
                continue;
            };
            if twins.contains(path) {
                r.skipped.push((
                    path.clone(),
                    "another file has this name but for capital letters, and this folder cannot hold both: rename one of them".into(),
                ));
                continue;
            }
            if let Err(why) = safe_to_write(root, here) {
                r.skipped.push((path.clone(), why.into()));
                continue;
            }
            let dest = root.join(here);
            let local = if dest.exists() {
                match keep_big::identity_of_file(&dest) {
                    Ok(h) => Some(h),
                    Err(_) if held_open(&dest) => {
                        r.skipped.push((path.clone(), HELD_OPEN.into()));
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            } else {
                None
            };
            let saved = |h: &[u8; 32]| view.history.get(path).is_some_and(|s| s.contains(h));
            let Some(want) = k.identity() else {
                match local {
                    None => held.push(k),
                    Some(h) if saved(&h) && held_open(&dest) => {
                        r.skipped.push((path.clone(), HELD_OPEN.into()));
                    }
                    Some(h) if saved(&h) => {
                        removals.push(dest);
                        held.push(k);
                    }
                    Some(_) => r.skipped.push((
                        path.clone(),
                        "removed elsewhere, but this copy has changes that were never kept".into(),
                    )),
                }
                continue;
            };
            if local == Some(want) {
                r.unchanged += 1;
                held.push(k);
            } else if local.is_some_and(|h| !saved(&h)) {
                r.skipped.push((
                    path.clone(),
                    "this copy has changes that were never kept: run keep first".into(),
                ));
            } else if local.is_some() && held_open(&dest) {
                r.skipped.push((path.clone(), HELD_OPEN.into()));
            } else if let Some(write) = Write::of(k) {
                writes.push((path, dest, write, k));
            }
        }

        // Leave out what cannot fit before anything is paid for.
        let wants: Vec<Wants> = writes
            .iter()
            .map(|(_, dest, write, _)| self.keep_wants(write, dest, roads.free))
            .collect();
        let (fits, too_big) = keep_space::fit(&wants, root, &self.dir, roads.room);
        for (i, need, free) in too_big {
            r.no_room.push(NoRoom {
                path: writes[i].0.clone(),
                need,
                free,
            });
        }
        let mut writes: Vec<Option<_>> = writes.into_iter().map(Some).collect();
        let writes: Vec<_> = fits.iter().filter_map(|&i| writes[i].take()).collect();

        let needed = self.keep_needed(writes.iter().map(|w| &w.2), roads.free)?;
        if !ask(&needed) {
            return Ok(None);
        }

        let stores = roads.all();
        for dest in removals {
            fs::remove_file(&dest).map_err(io)?;
            r.removed += 1;
        }
        for (path, dest, write, k) in writes {
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(io)?;
            }
            if self.keep_put(&write, &stores, &dest)? {
                r.written += 1;
                held.push(k);
            } else {
                r.waiting.push(path.clone());
            }
        }
        for k in held {
            seen.hold(&k.path, (k.author, k.seq));
            for other in keep_history::rivals(&log, k) {
                if seen.tell((other.author, other.seq)) {
                    r.rivals.push(Rival::of(other));
                }
            }
        }
        seen.save()?;
        Ok(Some(r))
    }

    /// Put one file at `dest`. `false` when some of it has not arrived.
    fn keep_put(
        &self,
        write: &Write<'_>,
        stores: &[&dyn BlindStore],
        dest: &Path,
    ) -> Result<bool, Error> {
        match write {
            Write::Big(big) => self.keep_big_fetch(big, stores, dest),
            Write::Small(blob) => {
                let bytes = if blob.chunks.is_empty() {
                    Vec::new()
                } else {
                    match self.keep_pieces(blob, stores)? {
                        Some(p) => self.blob_open(blob, &p)?,
                        None => return Ok(false),
                    }
                };
                write_atomic(dest, &bytes)?;
                Ok(true)
            }
        }
    }

    /// One version to one new file, for [`Profile::keep_bring_back`].
    pub(crate) fn keep_write_one(
        &self,
        k: &Kept,
        dest: &Path,
        roads: &Roads<'_>,
        ask: &mut dyn FnMut(&Needed) -> bool,
    ) -> Result<Brought, Error> {
        let Some(write) = Write::of(k) else {
            return Ok(Brought::NotHere);
        };
        let parent = match dest.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            _ => PathBuf::from("."),
        };
        fs::create_dir_all(&parent).map_err(io)?;
        let wants = [self.keep_wants(&write, dest, roads.free)];
        if let Some((_, need, free)) = keep_space::fit(&wants, &parent, &self.dir, roads.room)
            .1
            .first()
        {
            return Ok(Brought::NoRoom(*need, *free));
        }
        if !ask(&self.keep_needed(std::iter::once(&write), roads.free)?) {
            return Ok(Brought::Declined);
        }
        Ok(if self.keep_put(&write, &roads.all(), dest)? {
            Brought::Written
        } else {
            Brought::NotHere
        })
    }

    /// What writing one file takes on disk. Pieces already cached here cost
    /// nothing more.
    fn keep_wants(&self, write: &Write<'_>, dest: &Path, free: &[&dyn BlindStore]) -> Wants {
        let uncached = |blob: &BlobRef| {
            let stash = self.stash_dir(blob.epoch);
            let missing = blob
                .chunks
                .iter()
                .filter(|c| !stash.join(hex::encode(*c)).exists())
                .count() as u64;
            (blob.size * missing).div_ceil((blob.chunks.len() as u64).max(1))
        };
        let (plain, cache) = match write {
            Write::Small(blob) => (blob.size, uncached(blob)),
            Write::Big(big) => {
                let parts = self
                    .keep_pieces(&big.manifest, free)
                    .ok()
                    .flatten()
                    .and_then(|p| self.blob_open(&big.manifest, &p).ok())
                    .and_then(|m| keep_big::decode_manifest(&m, big).ok());
                let cache = match parts {
                    Some(parts) => parts.iter().map(uncached).sum(),
                    None => big.total,
                };
                (big.total, cache)
            }
        };
        Wants {
            plain,
            cache,
            replaces: fs::metadata(dest).map_or(0, |m| m.len()),
        }
    }

    /// What these writes lack here and in the free stores. Reads only this
    /// device and the free stores, never the one that costs money.
    fn keep_needed<'a>(
        &self,
        writes: impl Iterator<Item = &'a Write<'a>>,
        free: &[&dyn BlindStore],
    ) -> Result<Needed, Error> {
        let mut held = BTreeMap::new();
        let mut counted = BTreeSet::new();
        let mut needed = Needed::default();
        for write in writes {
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

/// The version in use of each path, and every content each has held.
pub(crate) fn view_of(log: &KeepLog) -> KeepView {
    let mut v = KeepView {
        unreadable: log.unreadable,
        ..KeepView::default()
    };
    for (kept, _) in &log.entries {
        if let Some(h) = kept.identity() {
            v.history.entry(kept.path.clone()).or_default().insert(h);
        }
    }
    v.latest = keep_links::current(log)
        .into_iter()
        .map(|(path, k)| (path.to_string(), k.clone()))
        .collect();
    v
}

/// What the folder last held of `path`, when that is no longer the newest and
/// says something else than the newest does.
fn held_before(seen: &Seen, log: &KeepLog, path: &str, latest: Option<&Kept>) -> Option<[u8; 32]> {
    let (base, latest) = (seen.base(path)?, latest?);
    if base == (latest.author, latest.seq) {
        return None;
    }
    let (was, _) = log
        .entries
        .iter()
        .find(|(k, _)| k.path == path && (k.author, k.seq) == base)?;
    was.identity().filter(|w| latest.identity() != Some(*w))
}

/// The version what is being saved was made from: the one this folder last
/// held. A folder that never held it made it from nothing, unless this device
/// kept files before it began to record that.
fn made_from(
    seen: &Seen,
    log: &KeepLog,
    path: &str,
    latest: Option<&Kept>,
    mine: DeviceId,
    wrote_before: bool,
) -> Option<VersionId> {
    let is_version = |id: &VersionId| {
        log.entries
            .iter()
            .any(|(k, _)| k.path == path && (k.author, k.seq) == *id)
    };
    if let Some(id) = seen.base(path).filter(is_version) {
        return Some(id);
    }
    let latest = latest?;
    (latest.author == mine || (seen.first_time && wrote_before))
        .then_some((latest.author, latest.seq))
}

/// What a new version of `path` says of the ones before it.
fn links_for(
    log: &KeepLog,
    seen: &Seen,
    path: &str,
    latest: Option<&Kept>,
    from: Option<VersionId>,
) -> Links {
    Links::of(log, path, &noted(log, seen, latest, from))
}

/// Say so when what is being replaced was dated ahead: a date is wrong.
fn note_misdated(log: &KeepLog, latest: Option<&Kept>, into: &mut Vec<Rival>) {
    let Some(k) = latest else {
        return;
    };
    let now = now_ms();
    let ahead = log.entries.iter().any(|(e, ms)| {
        e.id == k.id
            && is_clock_suspect(
                now,
                Hlc {
                    wall_ms: *ms,
                    counter: 0,
                },
            )
    });
    if ahead {
        into.push(Rival::of(k));
    }
}

/// What a new version was made from: the version this folder held, and, when
/// that was the one in use, every other version the folder had been told of.
/// Saving after being told is the person's answer.
fn noted(
    log: &KeepLog,
    seen: &Seen,
    latest: Option<&Kept>,
    from: Option<VersionId>,
) -> Vec<VersionId> {
    let mut all: Vec<VersionId> = from.into_iter().collect();
    if let Some(top) = latest.filter(|k| from == Some((k.author, k.seq))) {
        all.extend(
            keep_history::rivals(log, top)
                .iter()
                .map(|k| (k.author, k.seq))
                .filter(|id| seen.was_told(*id)),
        );
    }
    all
}

/// The newest version, when another device wrote it and this folder had not
/// held it, and it says something else.
fn changed_apart(
    latest: Option<&Kept>,
    from: Option<VersionId>,
    mine: DeviceId,
    identity: Option<[u8; 32]>,
) -> Option<&Kept> {
    latest
        .filter(|k| k.author != mine && from != Some((k.author, k.seq)) && k.identity() != identity)
}

/// One piece by name from the first store that has a good copy.
fn read_piece(
    stores: &[&dyn BlindStore],
    name: &str,
    want: &[u8; 32],
    most: usize,
) -> Result<Option<Vec<u8>>, Error> {
    use kibiina_core::crypto::Hasher;
    let hasher = Suite::default().hasher;
    let mut trouble = None;
    for store in stores {
        match store.get(name) {
            Ok(Some(b))
                if b.len() <= most
                    && hasher.hash(crate::blob::LABEL_BLOB_CHUNK, &[&b]) == *want =>
            {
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
        assert!(decode(KIND_FILE, b"keep/3\npath a\n").is_err());
        assert!(decode(KIND_GONE, b"keep/1\npath a.txt\nsize 1\n").is_err());
        assert!(decode(KIND_GONE, b"keep/1\npath a.txt\n").is_ok());
    }

    #[test]
    fn a_piece_bigger_than_its_record_allows_is_refused() {
        use kibiina_core::crypto::Hasher;
        let dir = std::env::temp_dir().join(format!("kibiina-piece-{}", std::process::id()));
        let store = kibiina_sync::DirBlindStore::new(dir.clone());
        let bytes = vec![7u8; 4096];
        let want = Suite::default()
            .hasher
            .hash(crate::blob::LABEL_BLOB_CHUNK, &[&bytes]);
        store.put_if_absent("blobs/aa/bb", &bytes).unwrap();
        let stores: [&dyn BlindStore; 1] = [&store];
        assert!(
            read_piece(&stores, "blobs/aa/bb", &want, 4096)
                .unwrap()
                .is_some()
        );
        assert!(read_piece(&stores, "blobs/aa/bb", &want, 4095).is_err());
        let _ = std::fs::remove_dir_all(dir);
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
        assert!(check_path(&"x".repeat(kibiina_release::MAX_PATH_BYTES + 1)).is_err());
    }
}
