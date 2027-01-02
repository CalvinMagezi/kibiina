//! A database kept in the circle as snapshots, with one home at a time
//! (ADR-0071).
//!
//! An app's database (SQLite, or anything a command can dump) stays a live file
//! on one device, its *home*. The circle holds sealed snapshots of it. When the
//! home is gone, a person moves the home to another device, which gets the
//! newest snapshot. Nothing decides this alone: there is no consensus
//! (ADR-0002).
//!
//! A snapshot is cut into parts, each sealed as a blob (spec 07), so a change
//! costs about the parts it touched and not the whole file. A SQLite file is
//! cut every 64 KiB: its pages stay where they are. A dump is not like that (a
//! changed row moves, and everything after it shifts), so it is cut where the
//! bytes say, by a rolling sum keyed from the circle's key. A manifest, itself
//! a blob, lists the parts (the layout of ADR-0036, with smaller parts).
//!
//! ```text
//! kibiina.db.home      db/1 / name <n> / term <t> [/ from <entry id>]
//! kibiina.db.snapshot  db/1 / name <n> / term <t> / source <s> / total <b>
//!                      / identity <hex> / size <m> / epoch <e> / content <hex>
//!                      / chunk <hex> ...
//! ```
//!
//! **Terms.** Each move of the home is a new term. A snapshot counts only when
//! its term is the newest and its writer is that term's home. A device that was
//! the home and has not heard of the move goes on writing snapshots of the old
//! term, and they never become "the newest": they stay in the history. No clock
//! is used for any of this.

use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use kibiina_core::crypto::Hasher;
use kibiina_core::entry::EntryClass;
use kibiina_core::error::Error;
use kibiina_core::hex;
use kibiina_core::ids::{DeviceId, EntryId, Epoch};
use kibiina_crypto::Suite;
use kibiina_sync::BlindStore;

use crate::blob::{BlobRef, MAX_BLOB_BYTES, content_hash};
use crate::keep::{read_chunks, write_atomic_with};
use crate::keep_big;
use crate::profile::{Profile, io};

pub const KIND_HOME: &str = "kibiina.db.home";
pub const KIND_SNAPSHOT: &str = "kibiina.db.snapshot";
const MAGIC: &str = "db/1";
const MANIFEST_MAGIC: &str = "dbparts/1";
/// Bytes in a part of a SQLite file: sixteen pages of a usual database.
const PAGE_PART: usize = 64 * 1024;
/// The shortest and longest part. A dump's parts are about 40 KiB on average.
const MIN_PART: usize = 8 * 1024;
const MAX_PART: usize = 128 * 1024;
const LABEL_CUT: &str = "circle/v0/db-cut";
/// The largest database kept this way. The list of parts of such a file is
/// still well inside one blob.
pub const MAX_DB_BYTES: u64 = 1 << 30;
const MAX_NAME: usize = 40;
const MAX_TERM: u64 = 1 << 32;

/// How a snapshot was made, which says how to check and use it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A SQLite database file.
    Sqlite,
    /// Whatever a command printed, such as `pg_dump`.
    Dump,
}

impl Source {
    fn as_str(self) -> &'static str {
        match self {
            Self::Sqlite => "sqlite",
            Self::Dump => "dump",
        }
    }
}

/// One snapshot the circle holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub id: EntryId,
    pub author: DeviceId,
    pub seq: u64,
    pub wall_ms: u64,
    pub term: u64,
    pub source: Source,
    pub total: u64,
    identity: [u8; 32],
    manifest: BlobRef,
}

/// A snapshot as a list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub snapshot: Snapshot,
    /// False for one the current home did not carry on from: typically saved
    /// by a device after the home had moved away from it.
    pub counts: bool,
}

/// One database as the circle holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Database {
    pub name: String,
    pub term: u64,
    pub home: DeviceId,
    /// The snapshot a restore gives. `None` only when the home claimed the name
    /// and no snapshot has arrived.
    pub latest: Option<Snapshot>,
    /// Every snapshot, oldest first in replay order.
    pub all: Vec<Listed>,
}

/// What [`Profile::db_keep`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbKept {
    /// The same bytes as the newest snapshot: nothing was written.
    Unchanged,
    /// A new snapshot of `total` bytes, of which `new_bytes` were not already
    /// held sealed on this device.
    Written { total: u64, new_bytes: u64 },
}

struct Claim {
    author: DeviceId,
    term: u64,
    from: Option<EntryId>,
}

fn bad() -> Error {
    Error::BadEncoding("a database record is not valid")
}

/// A name is short, lower case and safe to type and to show.
pub fn check_db_name(name: &str) -> Result<(), Error> {
    let first = name.bytes().next();
    let ok = name.len() <= MAX_NAME
        && first.is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(Error::Refused(
            "a database name is 1 to 40 of a to z, 0 to 9, - and _, such as milk-log",
        ))
    }
}

fn field<'a>(line: Option<&'a str>, name: &str) -> Result<&'a str, Error> {
    line.and_then(|l| l.strip_prefix(name))
        .and_then(|l| l.strip_prefix(' '))
        .ok_or_else(bad)
}

fn lines_of(payload: &[u8]) -> Result<std::str::Split<'_, char>, Error> {
    let text = std::str::from_utf8(payload).map_err(|_| bad())?;
    let mut lines = text.strip_suffix('\n').ok_or_else(bad)?.split('\n');
    if lines.next() != Some(MAGIC) {
        return Err(bad());
    }
    Ok(lines)
}

/// The name and term every record starts with.
fn head<'a>(lines: &mut std::str::Split<'a, char>) -> Result<(&'a str, u64), Error> {
    let name = field(lines.next(), "name")?;
    check_db_name(name).map_err(|_| bad())?;
    let term: u64 = field(lines.next(), "term")?.parse().map_err(|_| bad())?;
    if term == 0 || term > MAX_TERM {
        return Err(bad());
    }
    Ok((name, term))
}

fn encode_home(name: &str, term: u64, from: Option<EntryId>) -> Vec<u8> {
    let mut s = format!("{MAGIC}\nname {name}\nterm {term}\n");
    if let Some(id) = from {
        s.push_str(&format!("from {}\n", hex::encode(&id.0)));
    }
    s.into_bytes()
}

fn decode_home(payload: &[u8]) -> Result<(String, u64, Option<EntryId>), Error> {
    let mut lines = lines_of(payload)?;
    let (name, term) = head(&mut lines)?;
    let from = match lines.next() {
        None => None,
        Some(l) => Some(EntryId(hex::decode_array::<32>(field(Some(l), "from")?)?)),
    };
    if lines.next().is_some() {
        return Err(bad());
    }
    Ok((name.to_string(), term, from))
}

struct Record {
    source: Source,
    total: u64,
    identity: [u8; 32],
    manifest: BlobRef,
}

fn encode_snapshot(name: &str, term: u64, r: &Record) -> Vec<u8> {
    let m = &r.manifest;
    let mut s = format!(
        "{MAGIC}\nname {name}\nterm {term}\nsource {}\ntotal {}\nidentity {}\nsize {}\nepoch {}\ncontent {}\n",
        r.source.as_str(),
        r.total,
        hex::encode(&r.identity),
        m.size,
        m.epoch.0,
        hex::encode(&m.content),
    );
    for c in &m.chunks {
        s.push_str(&format!("chunk {}\n", hex::encode(c)));
    }
    s.into_bytes()
}

/// Entries are untrusted input, so every field is checked before anything is
/// read or allocated for it.
fn decode_snapshot(payload: &[u8]) -> Result<(String, u64, Record), Error> {
    let mut lines = lines_of(payload)?;
    let (name, term) = head(&mut lines)?;
    let source = match field(lines.next(), "source")? {
        "sqlite" => Source::Sqlite,
        "dump" => Source::Dump,
        _ => return Err(bad()),
    };
    let total: u64 = field(lines.next(), "total")?.parse().map_err(|_| bad())?;
    let identity = hex::decode_array::<32>(field(lines.next(), "identity")?)?;
    let size: u64 = field(lines.next(), "size")?.parse().map_err(|_| bad())?;
    let epoch: u32 = field(lines.next(), "epoch")?.parse().map_err(|_| bad())?;
    let content = hex::decode_array::<32>(field(lines.next(), "content")?)?;
    if total == 0 || total > MAX_DB_BYTES || size == 0 || size > MAX_BLOB_BYTES as u64 {
        return Err(bad());
    }
    let chunks = read_chunks(lines, size, bad)?;
    let record = Record {
        source,
        total,
        identity,
        manifest: BlobRef {
            epoch: Epoch(epoch),
            size,
            content,
            chunks,
        },
    };
    Ok((name.to_string(), term, record))
}

/// Where to cut a file into parts.
enum Cut {
    /// Every [`PAGE_PART`] bytes.
    Pages,
    /// Where a rolling sum of the last bytes comes out right, so that bytes
    /// added or taken early in a file do not move every later cut.
    Content(Box<[u64; 256]>),
}

impl Cut {
    /// How long the first part of `buf` is. `buf` holds [`MAX_PART`] bytes, or
    /// all that is left of the file.
    fn first(&self, buf: &[u8]) -> usize {
        match self {
            Self::Pages => buf.len().min(PAGE_PART),
            Self::Content(table) => {
                let mut sum = 0u64;
                for (i, b) in buf.iter().enumerate() {
                    sum = (sum << 1).wrapping_add(table[usize::from(*b)]);
                    // The top 15 bits depend on the last 64 bytes.
                    if i + 1 >= MIN_PART && sum >> 49 == 0 {
                        return i + 1;
                    }
                }
                buf.len()
            }
        }
    }
}

/// Read a file a part at a time, giving each part to `each`. Returns the total
/// and the identity that covers every part.
fn read_parts(
    path: &Path,
    cut: &Cut,
    mut each: impl FnMut(&[u8]) -> Result<(), Error>,
) -> Result<(u64, [u8; 32]), Error> {
    let suite = Suite::default();
    let mut f = fs::File::open(path).map_err(io)?;
    let mut buf = vec![0u8; MAX_PART];
    let mut held = 0;
    let mut contents = Vec::new();
    let mut total = 0u64;
    loop {
        while held < buf.len() {
            let got = f.read(&mut buf[held..]).map_err(io)?;
            if got == 0 {
                break;
            }
            held += got;
        }
        if held == 0 {
            break;
        }
        let n = cut.first(&buf[..held]);
        total += n as u64;
        if total > MAX_DB_BYTES {
            return Err(Error::Refused("that database is bigger than 1 GiB"));
        }
        contents.push(content_hash(&suite.hasher, &buf[..n]));
        each(&buf[..n])?;
        buf.copy_within(n..held, 0);
        held -= n;
    }
    if total == 0 {
        return Err(Error::Refused("the database is empty: nothing was kept"));
    }
    Ok((total, keep_big::identity(total, &contents)))
}

/// Everything the log says about databases, in replay order.
#[derive(Default)]
struct DbLog {
    claims: Vec<(String, Claim)>,
    snapshots: Vec<(String, Snapshot)>,
}

fn state_of(log: &DbLog, name: &str) -> Option<Database> {
    let claims = || log.claims.iter().filter(|(n, _)| n == name).map(|(_, c)| c);
    let term = claims().map(|c| c.term).max()?;
    // Two devices that claimed the same term apart: replay order picks one, and
    // every device picks the same.
    let claim = claims().rfind(|c| c.term == term)?;
    let home = claim.author;
    let all: Vec<Listed> = log
        .snapshots
        .iter()
        .filter(|(n, _)| n == name)
        .map(|(_, s)| {
            let by_home = claims()
                .rfind(|c| c.term == s.term)
                .is_some_and(|c| c.author == s.author);
            // An older term's snapshot was carried on when the next home
            // started from it, or from a later one by the same device.
            let carried = s.term == term
                || claims()
                    .rfind(|c| c.term == s.term + 1)
                    .and_then(|c| c.from)
                    .and_then(|from| log.snapshots.iter().find(|(_, x)| x.id == from))
                    .is_some_and(|(_, x)| x.author == s.author && s.seq <= x.seq);
            Listed {
                snapshot: s.clone(),
                counts: by_home && carried,
            }
        })
        .collect();
    let latest = all
        .iter()
        .filter(|l| l.snapshot.term == term && l.snapshot.author == home)
        .map(|l| &l.snapshot)
        .max_by_key(|s| s.seq)
        .or_else(|| {
            // Just moved: the one the new home started from.
            let from = claim.from?;
            all.iter().map(|l| &l.snapshot).find(|s| s.id == from)
        })
        .cloned();
    Some(Database {
        name: name.to_string(),
        term,
        home,
        latest,
        all,
    })
}

impl Profile {
    fn db_log(&self) -> Result<DbLog, Error> {
        let c = self.need_circle()?;
        let mut log = DbLog::default();
        for e in c.valid_replay() {
            let h = &e.header;
            if h.class != EntryClass::Data || !(h.kind == KIND_HOME || h.kind == KIND_SNAPSHOT) {
                continue;
            }
            let Some(payload) = c.log().payload(&e.id) else {
                continue;
            };
            // A record this build cannot read is passed over; `newer` says so.
            if h.kind == KIND_HOME {
                if let Ok((name, term, from)) = decode_home(payload) {
                    let author = h.author;
                    log.claims.push((name, Claim { author, term, from }));
                }
            } else if let Ok((name, term, r)) = decode_snapshot(payload) {
                let snapshot = Snapshot {
                    id: e.id,
                    author: h.author,
                    seq: h.seq,
                    wall_ms: h.hlc.wall_ms,
                    term,
                    source: r.source,
                    total: r.total,
                    identity: r.identity,
                    manifest: r.manifest,
                };
                log.snapshots.push((name, snapshot));
            }
        }
        Ok(log)
    }

    /// Every database the circle holds, by name.
    pub fn databases(&self) -> Result<Vec<Database>, Error> {
        let log = self.db_log()?;
        let names: BTreeSet<&String> = log.claims.iter().map(|(n, _)| n).collect();
        Ok(names.iter().filter_map(|n| state_of(&log, n)).collect())
    }

    /// One database. `None` when nothing was ever kept under the name.
    pub fn database(&self, name: &str) -> Result<Option<Database>, Error> {
        Ok(state_of(&self.db_log()?, name))
    }

    fn db_may_write(&self) -> Result<(), Error> {
        if self.may_write(KIND_HOME) && self.may_write(KIND_SNAPSHOT) {
            Ok(())
        } else {
            Err(Error::Refused(
                "this device's role does not allow keeping databases",
            ))
        }
    }

    /// The cuts for `source`. Those of a dump are keyed from the circle's key,
    /// so the sizes of its parts tell a store nothing it can test.
    fn db_cut(&self, source: Source) -> Result<Cut, Error> {
        if source == Source::Sqlite {
            return Ok(Cut::Pages);
        }
        let suite = Suite::default();
        let (_, key) = self.writing_key()?;
        let mut table = Box::new([0u64; 256]);
        for (i, four) in table.chunks_mut(4).enumerate() {
            let h = suite.hasher.hash(LABEL_CUT, &[&key[..], &[i as u8][..]]);
            for (slot, bytes) in four.iter_mut().zip(h.chunks_exact(8)) {
                *slot = u64::from_be_bytes(bytes.try_into().unwrap_or_default());
            }
        }
        Ok(Cut::Content(table))
    }

    /// Keep `file`, a consistent copy of the database `name` (never the live
    /// file: a half written one could be read). The first keep makes this device
    /// the home. Refused on any other device: see [`Profile::db_take`].
    pub fn db_keep(&mut self, name: &str, file: &Path, source: Source) -> Result<DbKept, Error> {
        check_db_name(name)?;
        self.db_may_write()?;
        let me = self.device_id();
        let now = self.database(name)?;
        if now.as_ref().is_some_and(|d| d.home != me) {
            return Err(Error::Refused(
                "another device is the home of this database: move it here first with `kibiina db take`",
            ));
        }
        // Read once to see whether anything changed, so an unchanged database
        // costs no sealing and writes nothing.
        let cut = self.db_cut(source)?;
        let (_, seen) = read_parts(file, &cut, |_| Ok(()))?;
        let latest = now.as_ref().and_then(|d| d.latest.as_ref());
        if latest.is_some_and(|s| s.identity == seen) {
            return Ok(DbKept::Unchanged);
        }
        let term = now.as_ref().map_or(1, |d| d.term);
        let mut parts: Vec<BlobRef> = Vec::new();
        let mut new_bytes = 0u64;
        let (total, identity) = read_parts(file, &cut, |bytes| {
            let (part, new) = self.db_stash(bytes)?;
            new_bytes += new;
            parts.push(part);
            Ok(())
        })?;
        let list = keep_big::encode_parts(MANIFEST_MAGIC, &parts);
        let (manifest, new) = self.db_stash(&list)?;
        new_bytes += new;
        if now.is_none() {
            self.write_entry(EntryClass::Data, KIND_HOME, &encode_home(name, term, None))?;
        }
        // The pieces are on this device before the entry that needs them.
        let record = Record {
            source,
            total,
            identity,
            manifest,
        };
        self.write_entry(
            EntryClass::Data,
            KIND_SNAPSHOT,
            &encode_snapshot(name, term, &record),
        )?;
        Ok(DbKept::Written { total, new_bytes })
    }

    /// Seal one blob and keep its pieces on this device. Also says how many
    /// sealed bytes were not here before, which is about what a sync will send.
    fn db_stash(&self, bytes: &[u8]) -> Result<(BlobRef, u64), Error> {
        let (blob, chunks) = self.blob_seal(bytes)?;
        let dir = self.stash_dir(blob.epoch);
        let new = chunks
            .iter()
            .filter(|(hash, _)| !dir.join(hex::encode(hash)).is_file())
            .map(|(_, sealed)| sealed.len() as u64)
            .sum();
        self.stash_blob(&blob, &chunks)?;
        Ok((blob, new))
    }

    /// The list of parts of a snapshot, checked against its record. `None` when
    /// it has not arrived.
    fn db_parts(
        &self,
        s: &Snapshot,
        stores: &[&dyn BlindStore],
    ) -> Result<Option<Vec<BlobRef>>, Error> {
        let Some(sealed) = self.keep_pieces(&s.manifest, stores)? else {
            return Ok(None);
        };
        let list = self.blob_open(&s.manifest, &sealed)?;
        let parts = keep_big::parse_parts(&list, MANIFEST_MAGIC, s.total, MIN_PART, MAX_PART)?;
        let contents: Vec<[u8; 32]> = parts.iter().map(|p| p.content).collect();
        if keep_big::identity(s.total, &contents) != s.identity {
            return Err(Error::BadEncoding(
                "the list of parts does not match the database that was kept",
            ));
        }
        Ok(Some(parts))
    }

    /// Can `store` alone give every part of this snapshot (ADR-0075)?
    pub(crate) fn db_in_store(
        &self,
        s: &Snapshot,
        store: &dyn BlindStore,
        looked: &mut BTreeSet<String>,
    ) -> Result<bool, Error> {
        let Some(list) = self.in_store(&s.manifest, store, looked)? else {
            return Ok(false);
        };
        let Ok(parts) = keep_big::parse_parts(&list, MANIFEST_MAGIC, s.total, MIN_PART, MAX_PART)
        else {
            return Ok(false);
        };
        let contents: Vec<[u8; 32]> = parts.iter().map(|p| p.content).collect();
        if keep_big::identity(s.total, &contents) != s.identity {
            return Ok(false);
        }
        for part in &parts {
            if self.in_store(part, store, looked)?.is_none() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Write the database of `snapshot` to `dest`, a file that must not exist.
    /// Reads pieces from this device first, then `stores` in the order given.
    /// `false` when some piece has not arrived: nothing is written then.
    pub fn db_restore(
        &self,
        snapshot: &Snapshot,
        stores: &[&dyn BlindStore],
        dest: &Path,
    ) -> Result<bool, Error> {
        refuse_to_write_over(dest)?;
        let Some(parts) = self.db_parts(snapshot, stores)? else {
            return Ok(false);
        };
        // First make sure every part is here, one at a time.
        let mut all = true;
        for part in &parts {
            all &= self.keep_pieces(part, stores)?.is_some();
        }
        if !all {
            return Ok(false);
        }
        write_atomic_with(dest, |out| {
            // A database holds private records: only this account may read it.
            only_owner(out)?;
            for part in &parts {
                let bytes = self
                    .keep_pieces(part, &[])
                    .and_then(|p| p.ok_or_else(|| Error::Storage("a part went missing".into())))
                    .and_then(|p| self.blob_open(part, &p))
                    .map_err(|e| std::io::Error::other(e.to_string()))?;
                out.write_all(&bytes)?;
            }
            Ok(())
        })?;
        Ok(true)
    }

    /// Make this device the home of `name`, starting from `from`. Call it only
    /// after [`Profile::db_restore`] of that snapshot worked here, so that the
    /// new home holds what it claims to carry on.
    pub fn db_take(&mut self, name: &str, from: &Snapshot) -> Result<(), Error> {
        self.db_may_write()?;
        let d = self
            .database(name)?
            .ok_or(Error::Refused("no database of that name is kept"))?;
        if d.home == self.device_id() {
            return Err(Error::Refused("this device is already its home"));
        }
        let term = d.term + 1;
        if term > MAX_TERM {
            return Err(Error::Refused("this database has moved too many times"));
        }
        self.write_entry(
            EntryClass::Data,
            KIND_HOME,
            &encode_home(name, term, Some(from.id)),
        )?;
        Ok(())
    }

    /// The names of the pieces the parts of every snapshot need, as far as
    /// this device can read the lists. A sweep of kept files leaves them: the
    /// same bytes make the same pieces. A list that cannot be read here is
    /// passed over rather than stopping the sweep, since a device that died
    /// half way through a send would stop every sweep for good.
    pub(crate) fn db_piece_names(
        &self,
        stores: &[&dyn BlindStore],
    ) -> Result<BTreeSet<String>, Error> {
        let mut names = BTreeSet::new();
        for (_, s) in self.db_log()?.snapshots {
            let Ok(Some(parts)) = self.db_parts(&s, stores) else {
                continue;
            };
            for blob in &parts {
                let dir = self.blob_dir(blob.epoch)?;
                names.extend(
                    blob.chunks
                        .iter()
                        .map(|c| format!("{dir}{}", hex::encode(c))),
                );
            }
        }
        Ok(names)
    }
}

/// Copy the live SQLite database `live` to the new file `copy`, consistent
/// even while the app is writing.
pub fn copy_sqlite(live: &Path, copy: &Path) -> Result<(), Error> {
    kibiina_store::sqlite::snapshot_database(live, copy)
}

/// Whether the SQLite database at `path` is whole.
pub fn check_sqlite(path: &Path) -> Result<(), Error> {
    kibiina_store::sqlite::check_database(path)
}

/// A restore never writes over anything. A leftover journal beside the new file
/// would be applied to it by SQLite and damage it, so that counts too.
pub fn refuse_to_write_over(dest: &Path) -> Result<(), Error> {
    let mut beside = vec![dest.to_path_buf()];
    if let Some(name) = dest.file_name().and_then(|n| n.to_str()) {
        for tail in ["-wal", "-journal", "-shm"] {
            beside.push(dest.with_file_name(format!("{name}{tail}")));
        }
    } else {
        return Err(Error::Refused("name a file to write the database to"));
    }
    if beside.iter().any(|p| fs::symlink_metadata(p).is_ok()) {
        return Err(Error::Refused(
            "a file of that name (or its journal) is there already: a restore never writes over one. Name a new file",
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn only_owner(f: &fs::File) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    f.set_permissions(fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn only_owner(_: &fs::File) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_plain() {
        for ok in ["a", "milk-log", "kennel_2"] {
            assert!(check_db_name(ok).is_ok(), "{ok}");
        }
        let long = "a".repeat(41);
        for no in ["", "-a", "A", "a b", "a/b", "a\nterm 9", long.as_str()] {
            assert!(check_db_name(no).is_err(), "{no:?}");
        }
    }

    #[test]
    fn bytes_added_early_move_only_the_cuts_near_them() {
        let mut x = 7u64;
        let mut next = || {
            // Made up bytes that do not repeat.
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let mut table = Box::new([0u64; 256]);
        table.iter_mut().for_each(|t| *t = next());
        let old: Vec<u8> = (0..2 << 20).map(|_| (next() % 90) as u8).collect();
        let mut new = old.clone();
        new.splice(1000..1000, *b"one more row\n");
        let parts = |bytes: &[u8]| {
            let cut = Cut::Content(table.clone());
            let mut out = Vec::new();
            let mut at = 0;
            while at < bytes.len() {
                let end = bytes.len().min(at + MAX_PART);
                let n = cut.first(&bytes[at..end]);
                assert!(n <= MAX_PART && (n >= MIN_PART || at + n == bytes.len()));
                out.push(bytes[at..at + n].to_vec());
                at += n;
            }
            out
        };
        let before: BTreeSet<Vec<u8>> = parts(&old).into_iter().collect();
        let changed = parts(&new)
            .into_iter()
            .filter(|p| !before.contains(p))
            .count();
        assert!(
            before.len() > 20 && changed <= 2,
            "{changed} of {}",
            before.len()
        );
    }

    #[test]
    fn records_are_read_strictly() {
        let home = encode_home("kennel", 2, Some(EntryId([7; 32])));
        assert_eq!(
            decode_home(&home).unwrap(),
            ("kennel".into(), 2, Some(EntryId([7; 32])))
        );
        assert!(decode_home(&encode_home("kennel", 1, None)).is_ok());
        for no in [
            &b"db/2\nname a\nterm 1\n"[..],
            b"db/1\nname a\nterm 0\n",
            b"db/1\nname A\nterm 1\n",
            b"db/1\nname a\nterm 1",
            b"db/1\nname a\nterm 1\nextra\n",
            b"db/1\nname a\nterm 99999999999\n",
        ] {
            assert!(decode_home(no).is_err(), "{no:?}");
        }
        let record = Record {
            source: Source::Sqlite,
            total: 5,
            identity: [1; 32],
            manifest: BlobRef {
                epoch: Epoch(0),
                size: 10,
                content: [2; 32],
                chunks: vec![[3; 32]],
            },
        };
        let ok = encode_snapshot("kennel", 1, &record);
        assert!(decode_snapshot(&ok).is_ok());
        assert!(decode_snapshot(&ok[..ok.len() - 1]).is_err());
        let text = String::from_utf8(ok).unwrap();
        for (from, to) in [
            ("total 5", "total 0"),
            ("total 5", "total 99999999999"),
            ("size 10", "size 99999999999"),
            ("source sqlite", "source shell"),
            ("size 10", "size 200000"),
        ] {
            let changed = text.replacen(from, to, 1);
            assert!(decode_snapshot(changed.as_bytes()).is_err(), "{to}");
        }
    }
}
