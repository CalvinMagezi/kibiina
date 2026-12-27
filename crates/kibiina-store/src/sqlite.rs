//! SQLite on a device. The log of record: appends are atomic and survive a
//! crash, and everything else (the circle state, the projection) is rebuilt
//! from it (ADR-0008).
//!
//! Cost: the bundled SQLite compiles C code, a few seconds the first time and
//! a few hundred kilobytes in the binary.

use std::path::Path;

use kibiina_core::codec::{decode_entry_with_id, encode_entry};
use kibiina_core::ids::EntryId;
use kibiina_core::{DeviceId, Entry, Error, Heads};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

use crate::{Appended, Persist, Store};

/// Write a consistent copy of the database `src` to `dest`, a new file, while
/// another program may be using `src` (SQLite's online backup). Pages keep
/// their places, so a small change in `src` is a small change in the copy. The
/// copy is checked before it is called good.
pub fn snapshot_database(src: &Path, dest: &Path) -> Result<(), Error> {
    use rusqlite::OpenFlags;
    // Read and write, never create: a database in WAL mode may need its shared
    // memory file made before it can be read at all.
    let from = Connection::open_with_flags(src, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|e| Error::Storage(format!("cannot open {}: {e}", src.display())))?;
    from.busy_timeout(std::time::Duration::from_secs(30))
        .map_err(db_err)?;
    let mut to = Connection::open(dest).map_err(db_err)?;
    {
        let backup = rusqlite::backup::Backup::new(&from, &mut to).map_err(db_err)?;
        // Everything in one step holds one read view. A writer in WAL mode goes
        // on meanwhile; one without WAL waits, which for a small app is brief.
        let mut tries = 0;
        loop {
            match backup.step(-1).map_err(db_err)? {
                rusqlite::backup::StepResult::Done => break,
                _ if tries < 300 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                _ => return Err(Error::Storage("the database stayed busy".into())),
            }
        }
    }
    // One file with nothing beside it.
    let _: String = to
        .query_row("PRAGMA journal_mode = DELETE", [], |r| r.get(0))
        .map_err(db_err)?;
    check_database_open(&to)
}

/// Whether the SQLite database at `path` is whole, by SQLite's own check.
pub fn check_database(path: &Path) -> Result<(), Error> {
    let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(db_err)?;
    check_database_open(&db)
}

fn check_database_open(db: &Connection) -> Result<(), Error> {
    let said: String = db
        .query_row("PRAGMA quick_check(1)", [], |r| r.get(0))
        .map_err(db_err)?;
    if said == "ok" {
        Ok(())
    } else {
        Err(Error::Storage(format!("the database is damaged: {said}")))
    }
}

/// A store backed by one SQLite file in WAL mode.
pub struct SqliteStore {
    db: Connection,
}

fn db_err(e: rusqlite::Error) -> Error {
    Error::Storage(e.to_string())
}

#[cfg(not(windows))]
fn connect(path: &Path) -> rusqlite::Result<Connection> {
    Connection::open(path)
}

/// Windows stops a path at 260 characters unless it says otherwise, and SQLite
/// takes a longer one only through its long path layer.
#[cfg(windows)]
fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let long = std::path::absolute(path).ok().and_then(|full| {
        let text = full.to_str()?;
        // The files SQLite keeps beside this one are a few characters longer.
        // A path that starts with two backslashes is a share or long already.
        (text.len() >= 240 && !text.starts_with(r"\\")).then(|| format!(r"\\?\{text}"))
    });
    match long {
        Some(long) => Connection::open_with_flags_and_vfs(
            long,
            rusqlite::OpenFlags::default(),
            "win32-longpath",
        ),
        None => Connection::open(path),
    }
}

impl SqliteStore {
    /// Open or create the file.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let db = connect(path).map_err(db_err)?;
        Self::init(db)
    }

    /// A throwaway store in memory, for tests.
    pub fn in_memory() -> Result<Self, Error> {
        Self::init(Connection::open_in_memory().map_err(db_err)?)
    }

    fn init(db: Connection) -> Result<Self, Error> {
        // WAL with full sync: a committed append survives power loss.
        let _: String = db
            .query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))
            .or_else(|_| db.query_row("PRAGMA journal_mode", [], |r| r.get(0)))
            .map_err(db_err)?;
        db.execute_batch(
            "PRAGMA synchronous = FULL;
             PRAGMA secure_delete = ON;
             CREATE TABLE IF NOT EXISTS entries (
                 author BLOB NOT NULL,
                 seq INTEGER NOT NULL,
                 id BLOB NOT NULL,
                 bytes BLOB NOT NULL,
                 PRIMARY KEY (author, seq)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS kv (
                 k TEXT PRIMARY KEY,
                 v BLOB NOT NULL
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS seen (name TEXT PRIMARY KEY) WITHOUT ROWID;",
        )
        .map_err(db_err)?;
        Ok(Self { db })
    }

    /// Move everything the write-ahead log holds into the main file, so the
    /// file on its own is complete (before copying it as a backup).
    pub fn flush(&self) -> Result<(), Error> {
        self.db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .map_err(db_err)
    }

    /// Small named values: the circle id, epoch keys, settings.
    pub fn kv_get(&self, key: &str) -> Result<Option<Vec<u8>>, Error> {
        self.db
            .query_row("SELECT v FROM kv WHERE k = ?1", [key], |r| r.get(0))
            .optional()
            .map_err(db_err)
    }

    pub fn kv_set(&self, key: &str, value: &[u8]) -> Result<(), Error> {
        self.db
            .execute(
                "INSERT INTO kv (k, v) VALUES (?1, ?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
                params![key, value],
            )
            .map(|_| ())
            .map_err(db_err)
    }

    /// Every key that starts with `prefix`, with its value, sorted.
    pub fn kv_prefix(&self, prefix: &str) -> Result<Vec<(String, Vec<u8>)>, Error> {
        let mut st = self
            .db
            .prepare("SELECT k, v FROM kv WHERE substr(k, 1, length(?1)) = ?1 ORDER BY k")
            .map_err(db_err)?;
        let rows = st
            .query_map([prefix], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
            })
            .map_err(db_err)?;
        rows.collect::<Result<_, _>>().map_err(db_err)
    }

    /// Names of segments already dealt with (sync).
    pub fn seen_all(&self) -> Result<Vec<String>, Error> {
        let mut st = self.db.prepare("SELECT name FROM seen").map_err(db_err)?;
        let rows = st.query_map([], |r| r.get(0)).map_err(db_err)?;
        rows.collect::<Result<_, _>>().map_err(db_err)
    }

    pub fn seen_add(&self, names: &[String]) -> Result<(), Error> {
        let tx =
            Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate).map_err(db_err)?;
        for n in names {
            tx.execute("INSERT OR IGNORE INTO seen (name) VALUES (?1)", [n])
                .map_err(db_err)?;
        }
        tx.commit().map_err(db_err)
    }

    /// Every stored entry, authors in order and each author's log in seq order.
    pub fn all_entries(&self) -> Result<Vec<Entry>, Error> {
        let mut st = self
            .db
            .prepare("SELECT id, bytes FROM entries ORDER BY author, seq")
            .map_err(db_err)?;
        let rows = st
            .query_map([], |r| {
                Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?))
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            let (id, bytes) = row.map_err(db_err)?;
            let id: [u8; 32] = id
                .try_into()
                .map_err(|_| Error::BadEncoding("stored id has the wrong length"))?;
            out.push(decode_entry_with_id(&bytes, EntryId(id))?);
        }
        Ok(out)
    }

    pub fn len(&self) -> usize {
        self.db
            .query_row("SELECT COUNT(*) FROM entries", [], |r| r.get::<_, i64>(0))
            .map_or(0, |n| n as usize)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A transaction that takes the write lock at its start. One that reads first
/// and writes later is refused at once, without waiting, when another
/// connection wrote in between (G-580).
fn writing(db: &mut Connection) -> Result<Transaction<'_>, Error> {
    db.transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(db_err)
}

/// The checks and the insert of one entry, inside the caller's transaction.
fn append_in(tx: &Transaction<'_>, entry: Entry) -> Result<Appended, Error> {
    let author = entry.header.author;
    let seq = entry.header.seq;
    let held: i64 = tx
        .query_row(
            // Seqs run from 1 with no gaps, so the newest is also the count,
            // and the index finds it without walking the log.
            "SELECT IFNULL(MAX(seq), 0) FROM entries WHERE author = ?1",
            [author.0.as_slice()],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    let held = held as u64;
    if seq == 0 || seq > held + 1 {
        return Err(Error::NonContiguous {
            author,
            expected: held + 1,
            got: seq,
        });
    }
    if seq <= held {
        let id: Vec<u8> = tx
            .query_row(
                "SELECT id FROM entries WHERE author = ?1 AND seq = ?2",
                params![author.0.as_slice(), seq as i64],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        return if id == entry.id.0 {
            Ok(Appended::Duplicate)
        } else {
            Err(Error::Fork { author, seq })
        };
    }
    tx.execute(
        "INSERT INTO entries (author, seq, id, bytes) VALUES (?1, ?2, ?3, ?4)",
        params![
            author.0.as_slice(),
            seq as i64,
            entry.id.0.as_slice(),
            encode_entry(&entry)
        ],
    )
    .map_err(db_err)?;
    Ok(Appended::Added)
}

impl Store for SqliteStore {
    fn append(&mut self, entry: Entry) -> Result<Appended, Error> {
        // One transaction: the check and the insert happen together or not at all.
        let tx = writing(&mut self.db)?;
        let outcome = append_in(&tx, entry)?;
        tx.commit().map_err(db_err)?;
        Ok(outcome)
    }

    fn range(&self, author: &DeviceId, first_seq: u64, last_seq: u64) -> Vec<Entry> {
        let Ok(mut st) = self.db.prepare(
            "SELECT id, bytes FROM entries WHERE author = ?1 AND seq >= ?2 AND seq <= ?3 ORDER BY seq",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = st.query_map(
            params![
                author.0.as_slice(),
                first_seq.max(1) as i64,
                last_seq.min(i64::MAX as u64) as i64
            ],
            |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?)),
        ) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok)
            .filter_map(|(id, bytes)| {
                let id: [u8; 32] = id.try_into().ok()?;
                decode_entry_with_id(&bytes, EntryId(id)).ok()
            })
            .collect()
    }

    fn heads(&self) -> Heads {
        let mut heads = Heads::new();
        let Ok(mut st) = self.db.prepare(
            // Hop from author to author on the index, so the cost follows the
            // number of authors and not of entries: this runs on every write
            // and every round of a device that stays on (G-190, G-302).
            "WITH RECURSIVE a(author) AS (
                 SELECT MIN(author) FROM entries
                 UNION ALL
                 SELECT (SELECT MIN(author) FROM entries WHERE author > a.author)
                 FROM a WHERE a.author IS NOT NULL
             )
             SELECT e.author, e.seq, e.id FROM a JOIN entries e
             ON e.author = a.author
             AND e.seq = (SELECT MAX(seq) FROM entries WHERE author = a.author)",
        ) else {
            return heads;
        };
        let Ok(rows) = st.query_map([], |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Vec<u8>>(2)?,
            ))
        }) else {
            return heads;
        };
        for (a, seq, id) in rows.flatten() {
            if let (Ok(a), Ok(id)) = (<[u8; 32]>::try_from(a), <[u8; 32]>::try_from(id)) {
                heads.observe(DeviceId(a), seq as u64, EntryId(id));
            }
        }
        heads
    }
}

impl Persist for SqliteStore {
    fn kv_get(&self, key: &str) -> Result<Option<Vec<u8>>, Error> {
        SqliteStore::kv_get(self, key)
    }
    fn kv_set(&self, key: &str, value: &[u8]) -> Result<(), Error> {
        SqliteStore::kv_set(self, key, value)
    }
    fn kv_prefix(&self, prefix: &str) -> Result<Vec<(String, Vec<u8>)>, Error> {
        SqliteStore::kv_prefix(self, prefix)
    }
    fn seen_all(&self) -> Result<Vec<String>, Error> {
        SqliteStore::seen_all(self)
    }
    fn seen_add(&self, names: &[String]) -> Result<(), Error> {
        SqliteStore::seen_add(self, names)
    }
    fn all_entries(&self) -> Result<Vec<Entry>, Error> {
        SqliteStore::all_entries(self)
    }
    fn append_all(&mut self, entries: Vec<Entry>) -> Result<(), Error> {
        let tx = writing(&mut self.db)?;
        for e in entries {
            append_in(&tx, e)?;
        }
        tx.commit().map_err(db_err)
    }
    fn flush(&self) -> Result<(), Error> {
        SqliteStore::flush(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kibiina_core::{CircleId, EntryClass, Epoch, Header, Hlc};

    fn entry(author: u8, seq: u64, id: u8) -> Entry {
        Entry {
            id: EntryId([id; 32]),
            header: Header {
                circle: CircleId([9; 32]),
                author: DeviceId([author; 32]),
                seq,
                prev: if seq == 1 {
                    None
                } else {
                    Some(EntryId([0; 32]))
                },
                epoch: Epoch(0),
                class: EntryClass::Data,
                hlc: Hlc {
                    wall_ms: 1,
                    counter: 0,
                },
                control_head: None,
                kind: "t.e".into(),
                schema: 1,
            },
            ciphertext: vec![5; 40],
            signature: vec![6; 64],
        }
    }

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("kibiina-sqlite-{}-{name}.db", std::process::id()))
    }

    #[test]
    fn same_rules_as_the_memory_store() {
        let mut s = SqliteStore::in_memory().unwrap();
        assert_eq!(s.append(entry(1, 1, 1)).unwrap(), Appended::Added);
        assert_eq!(s.append(entry(1, 1, 1)).unwrap(), Appended::Duplicate);
        assert!(matches!(
            s.append(entry(1, 1, 2)),
            Err(Error::Fork { seq: 1, .. })
        ));
        assert!(matches!(
            s.append(entry(1, 3, 3)),
            Err(Error::NonContiguous {
                expected: 2,
                got: 3,
                ..
            })
        ));
        assert!(matches!(
            s.append(entry(1, 0, 3)),
            Err(Error::NonContiguous { .. })
        ));
        s.append(entry(1, 2, 4)).unwrap();
        s.append(entry(2, 1, 5)).unwrap();
        assert_eq!(s.len(), 3);
        assert_eq!(s.range(&DeviceId([1; 32]), 1, 5).len(), 2);
        assert_eq!(s.range(&DeviceId([1; 32]), 2, 2)[0].id, EntryId([4; 32]));
        let heads = s.heads();
        assert_eq!(heads.get(&DeviceId([1; 32])).map(|h| h.0), Some(2));
        assert_eq!(heads.get(&DeviceId([2; 32])).map(|h| h.0), Some(1));
    }

    #[test]
    fn what_was_committed_survives_closing_and_what_was_not_does_not() {
        let path = temp("durable");
        let _ = std::fs::remove_file(&path);
        {
            let mut s = SqliteStore::open(&path).unwrap();
            for i in 1..=50u64 {
                s.append(entry(1, i, i as u8)).unwrap();
            }
            // A transaction that never commits, as when the process dies mid-write.
            let tx = s.db.transaction().unwrap();
            tx.execute(
                "INSERT INTO entries (author, seq, id, bytes) VALUES (?1, 51, ?2, ?3)",
                params![[1u8; 32].as_slice(), [9u8; 32].as_slice(), b"x".as_slice()],
            )
            .unwrap();
            // dropped here without commit
        }
        let s = SqliteStore::open(&path).unwrap();
        assert_eq!(s.len(), 50, "the half-written entry is not there");
        assert_eq!(s.all_entries().unwrap().len(), 50);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("db-wal"));
        let _ = std::fs::remove_file(path.with_extension("db-shm"));
    }

    #[test]
    fn small_values_and_seen_names_persist() {
        let s = SqliteStore::in_memory().unwrap();
        assert_eq!(s.kv_get("circle").unwrap(), None);
        s.kv_set("circle", b"one").unwrap();
        s.kv_set("circle", b"two").unwrap();
        s.kv_set("key/0", b"k0").unwrap();
        s.kv_set("key/1", b"k1").unwrap();
        assert_eq!(s.kv_get("circle").unwrap().unwrap(), b"two");
        assert_eq!(s.kv_prefix("key/").unwrap().len(), 2);
        s.seen_add(&["a".into(), "b".into(), "a".into()]).unwrap();
        assert_eq!(s.seen_all().unwrap().len(), 2);
    }

    /// The engine writes from two threads, each with its own connection, and
    /// the command line may run beside it. Writers wait their turn.
    #[test]
    fn two_writers_on_one_file_wait_for_each_other() {
        let dir = std::env::temp_dir().join(format!("kibiina-store-two-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.db");
        drop(SqliteStore::open(&path).unwrap());
        let writers: Vec<_> = (1..=4u8)
            .map(|author| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let mut s = SqliteStore::open(&path).unwrap();
                    for seq in 1..=60 {
                        s.append(entry(author, seq, seq as u8)).unwrap();
                    }
                })
            })
            .collect();
        for w in writers {
            w.join().unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
