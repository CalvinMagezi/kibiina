//! What a device may claim about its copies (ADR-0075): a lost folder is not
//! written to, a check reads the shared place alone, a cut copy is caught and
//! finished, and a second machine gets the same bytes. Synthetic files only.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use kibiina_core::role::Role;
use kibiina_node::Profile;
use kibiina_node::db::Source;
use kibiina_sync::{BlindStore, DirBlindStore, StoreError};

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-copy-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
    fn path(&self, sub: &str) -> PathBuf {
        self.0.join(sub)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A link that drops after a few uploads.
struct Cut {
    inner: DirBlindStore,
    sent: AtomicUsize,
    most: usize,
}

impl BlindStore for Cut {
    fn put_if_absent(&self, name: &str, bytes: &[u8]) -> Result<bool, StoreError> {
        if self.sent.fetch_add(1, Ordering::SeqCst) >= self.most {
            return Err(StoreError::Io("the link dropped".into()));
        }
        self.inner.put_if_absent(name, bytes)
    }
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.inner.get(name)
    }
    fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.inner.list(prefix)
    }
    fn place(&self) -> String {
        self.inner.place()
    }
}

fn admin(t: &Tmp) -> (Profile, PathBuf) {
    let folder = t.path("shared");
    let mut a = Profile::open(&t.path("a"), "laptop").unwrap();
    a.init("notes").unwrap();
    a.set_folder(&folder).unwrap();
    a.sync().unwrap();
    (a, folder)
}

fn put(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

fn noise(n: usize, salt: usize) -> Vec<u8> {
    (0..n)
        .map(|i| ((i * 31 + i / 4093 + salt) % 251) as u8)
        .collect()
}

fn send(p: &mut Profile, folder: &Path) {
    p.sync().unwrap();
    p.keep_send_chunks(&DirBlindStore::new(folder)).unwrap();
}

/// Every file under `dir`, for damaging one.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(files_under(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[test]
fn a_folder_that_went_away_is_not_made_again() {
    let t = Tmp::new("gone");
    let (mut a, folder) = admin(&t);
    a.add("farm.note", "before the drive was pulled").unwrap();

    // The drive is unplugged: the path is not there.
    let parked = t.path("parked");
    std::fs::rename(&folder, &parked).unwrap();
    let why = a.sync().unwrap_err().to_string();
    assert!(why.contains("not there"), "{why}");
    assert!(!folder.exists(), "nothing was made in its place");

    // An empty mount point says the same.
    std::fs::create_dir_all(&folder).unwrap();
    assert!(a.sync().is_err());
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);

    // Plugged in again, it carries on.
    std::fs::remove_dir(&folder).unwrap();
    std::fs::rename(&parked, &folder).unwrap();
    a.sync().unwrap();

    // Naming the same folder again does not get round it.
    std::fs::remove_dir_all(&folder).unwrap();
    a.set_folder(&folder).unwrap();
    assert!(a.sync().is_err());
    assert!(!folder.exists());

    // Naming another folder moves there on purpose.
    let other = t.path("other");
    a.set_folder(&other).unwrap();
    a.sync().unwrap();
    assert!(other.is_dir());
}

#[test]
fn a_device_with_no_shared_place_has_nothing_to_claim() {
    let t = Tmp::new("lone");
    let mut a = Profile::open(&t.path("a"), "laptop").unwrap();
    a.init("notes").unwrap();
    let nowhere = DirBlindStore::new(t.path("nowhere"));
    let notes = a.place_notes(&nowhere.place()).unwrap();
    assert_eq!(notes.sent_ms, None);
    assert_eq!(notes.checked, None);
    assert!(notes.unsent_records > 0, "{notes:?}");
    let check = a.check_copy(&nowhere).unwrap();
    assert!(!check.whole(), "{check:?}");
    assert_eq!(check.records_missing, check.records);
    assert_eq!(a.restore_tested_ms().unwrap(), None);
}

#[test]
fn a_cut_copy_is_seen_and_the_next_round_finishes_it() {
    let t = Tmp::new("cut");
    let (mut a, folder) = admin(&t);
    let work = t.path("work");
    put(&work, "one.bin", &noise(900_000, 1));
    put(&work, "two.bin", &noise(900_000, 2));
    a.keep_folder(&work, false).unwrap();
    a.sync().unwrap();
    let place = DirBlindStore::new(&folder).place();

    let cut = Cut {
        inner: DirBlindStore::new(&folder),
        sent: AtomicUsize::new(0),
        most: 3,
    };
    assert!(a.keep_send_chunks(&cut).is_err());
    let check = a.check_copy(&DirBlindStore::new(&folder)).unwrap();
    assert!(!check.whole(), "{check:?}");
    assert_eq!((check.files, check.records_missing), (2, 0), "{check:?}");
    let noted = a.place_notes(&place).unwrap().checked.unwrap();
    assert!(!noted.whole && noted.current, "{noted:?}");

    send(&mut a, &folder);
    let check = a.check_copy(&DirBlindStore::new(&folder)).unwrap();
    assert!(check.whole(), "{check:?}");
    assert!(a.place_notes(&place).unwrap().checked.unwrap().whole);

    // A heartbeat or a plain sync changes nothing that was checked.
    send(&mut a, &folder);
    assert!(a.place_notes(&place).unwrap().checked.unwrap().current);
    // Something new does.
    a.add("farm.note", "later").unwrap();
    let notes = a.place_notes(&place).unwrap();
    assert!(!notes.checked.unwrap().current);
    assert_eq!(notes.unsent_records, 1);
}

#[test]
fn a_damaged_or_missing_piece_fails_the_check() {
    let t = Tmp::new("damaged");
    let (mut a, folder) = admin(&t);
    let work = t.path("work");
    put(&work, "one.bin", &noise(400_000, 3));
    let before: Vec<PathBuf> = files_under(&folder);
    a.keep_folder(&work, false).unwrap();
    send(&mut a, &folder);
    let piece = files_under(&folder)
        .into_iter()
        .filter(|p| !before.contains(p))
        .find(|p| p.extension().is_none())
        .expect("a sealed piece");

    let whole = std::fs::read(&piece).unwrap();
    std::fs::write(&piece, &whole[..whole.len() / 2]).unwrap();
    let check = a.check_copy(&DirBlindStore::new(&folder)).unwrap();
    assert_eq!(check.missing, ["file one.bin"], "{check:?}");

    std::fs::remove_file(&piece).unwrap();
    assert!(!a.check_copy(&DirBlindStore::new(&folder)).unwrap().whole());
}

/// The second machine holds only the invite and the folder, and gets the same
/// bytes: a plain file, one over a blob, and a database.
#[test]
fn a_second_machine_gets_the_same_bytes() {
    let t = Tmp::new("two");
    let (mut a, folder) = admin(&t);
    let mut b = Profile::open(&t.path("b"), "old laptop").unwrap();
    let invite = a.invite(&b.join_request_code(), Role::Writer, &[]).unwrap();
    b.join(&invite, Some(&folder)).unwrap();

    let work = t.path("work");
    let (small, large) = (noise(700_000, 4), noise(34 * 1024 * 1024, 5));
    put(&work, "notes/small.bin", &small);
    put(&work, "large.bin", &large);
    a.keep_folder(&work, false).unwrap();
    let dump = t.path("dump.sql");
    std::fs::write(&dump, noise(300_000, 6)).unwrap();
    a.db_keep("books", &dump, Source::Dump).unwrap();
    send(&mut a, &folder);

    let check = a.check_copy(&DirBlindStore::new(&folder)).unwrap();
    assert!(check.whole(), "{check:?}");
    assert_eq!((check.files, check.databases), (2, 1));

    b.sync().unwrap();
    let got = t.path("got");
    let store = DirBlindStore::new(&folder);
    let report = b.keep_fetch(&got, Some(&store)).unwrap();
    assert_eq!(report.written, 2, "{report:?}");
    assert!(std::fs::read(got.join("notes/small.bin")).unwrap() == small);
    assert!(std::fs::read(got.join("large.bin")).unwrap() == large);
    let books = b.database("books").unwrap().unwrap().latest.unwrap();
    let back = t.path("back.sql");
    assert!(b.db_restore(&books, &[&store], &back).unwrap());
    assert!(std::fs::read(&back).unwrap() == std::fs::read(&dump).unwrap());
}
