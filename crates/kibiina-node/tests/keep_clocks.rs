//! ADR-0042: a phone with a wrong date must not decide which version of a kept
//! file is in use, and must not stop sending its heartbeat (G-393). Its own
//! test binary, because it sets the clock of the whole library. Real SQLite,
//! real files, a shared folder as the store. Keys are throwaway.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use kibiina_core::role::Role;
use kibiina_node::Profile;
use kibiina_node::keep::{FetchReport, KeepReport};
use kibiina_node::profile::set_clock;
use kibiina_sync::DirBlindStore;

const DAY: i64 = 86_400_000;
const YEAR: i64 = 365 * DAY;

thread_local! {
    /// How far the "phone" in use is from the real time, in milliseconds.
    static SHIFT: Cell<i64> = const { Cell::new(0) };
}

fn shifted() -> u64 {
    let real = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    (real + SHIFT.with(Cell::get)) as u64
}

fn at<T>(shift: i64, f: impl FnOnce() -> T) -> T {
    set_clock(shifted);
    SHIFT.with(|s| s.set(shift));
    let out = f();
    SHIFT.with(|s| s.set(0));
    out
}

struct World {
    root: PathBuf,
    a: Profile,
    b: Profile,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

static N: AtomicU32 = AtomicU32::new(0);

impl World {
    fn new(name: &str) -> Self {
        set_clock(shifted);
        let root = std::env::temp_dir().join(format!(
            "kibiina-clocks-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).unwrap();
        let folder = root.join("shared");
        let mut a = Profile::open(&root.join("a"), "laptop").unwrap();
        a.init("family").unwrap();
        a.set_folder(&folder).unwrap();
        a.sync().unwrap();
        let mut b = Profile::open(&root.join("b"), "phone").unwrap();
        let invite = a.invite(&b.join_request_code(), Role::Writer, &[]).unwrap();
        b.join(&invite, Some(&folder)).unwrap();
        a.sync().unwrap();
        b.sync().unwrap();
        World { root, a, b }
    }

    fn store(&self) -> DirBlindStore {
        DirBlindStore::new(self.root.join("shared"))
    }

    fn dir(&self, name: &str) -> PathBuf {
        let d = self.root.join(name);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sync(&mut self) {
        let store = self.store();
        self.a.keep_send_chunks(&store).unwrap();
        self.b.keep_send_chunks(&store).unwrap();
        for _ in 0..2 {
            self.a.sync().unwrap();
            self.b.sync().unwrap();
        }
    }
}

fn write(dir: &Path, text: &str) {
    std::fs::write(dir.join("book.txt"), text).unwrap();
}

fn read(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("book.txt")).unwrap()
}

fn keep(p: &mut Profile, dir: &Path) -> KeepReport {
    p.keep_folder(dir, false).unwrap()
}

fn fetch(p: &Profile, dir: &Path, store: &DirBlindStore) -> FetchReport {
    p.keep_fetch(dir, Some(store)).unwrap()
}

/// Both devices fetch into a fresh folder and hold the same bytes.
fn both_hold(w: &mut World, name: &str, want: &str) {
    let store = w.store();
    for (p, who) in [(&w.a, "a"), (&w.b, "b")] {
        let d = w.root.join(format!("{name}-{who}"));
        fetch(p, &d, &store);
        assert_eq!(read(&d), want, "{who}");
    }
}

/// The problem itself: the phone's figure is dated 2090. A fix saved with the
/// right date is the file for everyone.
#[test]
fn a_fix_wins_over_a_version_dated_far_ahead() {
    let mut w = World::new("fix");
    let (da, db, store) = (w.dir("da"), w.dir("db"), w.store());
    at(60 * YEAR, || {
        write(&db, "wrong");
        keep(&mut w.b, &db);
    });
    w.sync();
    fetch(&w.a, &da, &store);
    write(&da, "right");
    let r = keep(&mut w.a, &da);
    assert_eq!(r.changed, 1);
    assert_eq!(r.misdated.len(), 1, "{r:?}");
    assert!(r.rivals.is_empty(), "it was seen, not apart: {r:?}");
    w.sync();
    both_hold(&mut w, "after", "right");
    let versions = w.b.keep_versions("book.txt").unwrap();
    assert_eq!(versions[0].size, Some(5));
    assert!(versions[0].current, "the right one sorts first by date");
    assert!(!versions[1].current);

    // The phone, its date still wrong, fetches and takes its turn as anyone.
    at(60 * YEAR, || {
        fetch(&w.b, &db, &store);
        write(&db, "phone again");
        keep(&mut w.b, &db);
    });
    w.sync();
    fetch(&w.a, &da, &store);
    write(&da, "laptop last");
    keep(&mut w.a, &da);
    w.sync();
    both_hold(&mut w, "later", "laptop last");
}

/// A removal dated 2090 does not stop the file being kept again.
#[test]
fn a_file_removed_by_a_wrong_clock_can_be_kept_again() {
    let mut w = World::new("gone");
    let (da, db, store) = (w.dir("da"), w.dir("db"), w.store());
    write(&da, "one");
    keep(&mut w.a, &da);
    w.sync();
    fetch(&w.b, &db, &store);
    at(60 * YEAR, || {
        std::fs::remove_file(db.join("book.txt")).unwrap();
        assert_eq!(w.b.keep_folder(&db, true).unwrap().removed, 1);
    });
    w.sync();
    fetch(&w.a, &da, &store);
    assert!(!da.join("book.txt").exists());
    write(&da, "one");
    assert_eq!(keep(&mut w.a, &da).added, 1);
    w.sync();
    both_hold(&mut w, "back", "one");
}

/// The wrong-dated version is in the log but never reached the laptop's folder.
/// Saving there still wins, both are told, and the other can be had back.
#[test]
fn a_change_made_apart_loses_to_the_save_and_is_still_said() {
    let mut w = World::new("apart");
    let (da, db, store) = (w.dir("da"), w.dir("db"), w.store());
    write(&da, "start");
    keep(&mut w.a, &da);
    w.sync();
    fetch(&w.b, &db, &store);
    at(60 * YEAR, || {
        write(&db, "phone");
        keep(&mut w.b, &db);
    });
    w.sync();
    write(&da, "laptop");
    let r = keep(&mut w.a, &da);
    assert_eq!((r.rivals.len(), r.misdated.len()), (1, 1), "{r:?}");
    w.sync();
    let r = fetch(&w.b, &db, &store);
    assert_eq!(read(&db), "laptop");
    assert_eq!(r.rivals.len(), 1, "the phone is told too: {r:?}");
    let other = w.dir("kept").join("other.txt");
    let free: [&dyn kibiina_sync::BlindStore; 1] = [&store];
    let roads = kibiina_node::keep::Roads {
        free: &free,
        ..Default::default()
    };
    w.b.keep_bring_back("book.txt", &r.rivals[0].name, &other, &roads, &mut |_| true)
        .unwrap();
    assert_eq!(std::fs::read_to_string(other).unwrap(), "phone");
}

/// Records from before the links are read as before, and saving again with a
/// right date now settles one that was dated ahead.
#[test]
fn an_old_record_dated_ahead_can_be_saved_over() {
    let mut w = World::new("old");
    let (da, store) = (w.dir("da"), w.store());
    at(60 * YEAR, || {
        w.b.add("keep.gone", "keep/1\npath book.txt\n").unwrap();
    });
    w.sync();
    write(&da, "kept");
    let r = keep(&mut w.a, &da);
    assert_eq!((r.added, r.misdated.len()), (1, 1), "{r:?}");
    w.sync();
    assert_eq!(fetch(&w.a, &da, &store).removed, 0);
    both_hold(&mut w, "after", "kept");
}

/// A date far ahead once must not silence the heartbeat for good (G-393).
#[test]
fn a_heartbeat_comes_back_after_the_date_is_fixed() {
    let mut w = World::new("beat");
    let me = w.b.device_id();
    // Every entry this device has, heartbeats too.
    let entries = |p: &Profile| {
        let storage = p.status().unwrap().storage;
        storage.iter().find(|r| r.device == me).unwrap().entries
    };
    at(60 * YEAR, || {
        w.b.add("farm.note", "dated ahead").unwrap();
    });
    let before = entries(&w.b);
    w.b.sync().unwrap();
    assert_eq!(entries(&w.b), before + 1);
    // Once a day is still enough, though the entries' stamps stay ahead.
    w.b.sync().unwrap();
    assert_eq!(entries(&w.b), before + 1);
    at(2 * DAY, || w.b.sync().unwrap());
    assert_eq!(entries(&w.b), before + 2);
}
