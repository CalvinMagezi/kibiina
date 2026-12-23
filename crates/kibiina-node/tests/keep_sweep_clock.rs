//! G-396: a phone with a wrong date must not make `sweep` delete the real
//! versions of a kept file. Its own test binary, because it sets the clock of
//! the whole library. Keys are throwaway.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kibiina_core::role::Role;
use kibiina_node::Profile;
use kibiina_node::keep_sweep::SweepOptions;
use kibiina_node::profile::set_clock;
use kibiina_sync::DirBlindStore;

const DAY: u64 = 86_400_000;
const YEAR: i64 = 365 * DAY as i64;

thread_local! {
    /// How far this test's "phone" is from the real time, in milliseconds.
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

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("kibiina-clock-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn pair(t: &Tmp) -> (Profile, Profile, PathBuf) {
    let folder = t.0.join("shared");
    let mut a = Profile::open(&t.0.join("a"), "home laptop").unwrap();
    a.init("backups").unwrap();
    a.set_folder(&folder).unwrap();
    a.sync().unwrap();
    let mut b = Profile::open(&t.0.join("b"), "phone").unwrap();
    let invite = a.invite(&b.join_request_code(), Role::Writer, &[]).unwrap();
    b.join(&invite, Some(&folder)).unwrap();
    a.sync().unwrap();
    b.sync().unwrap();
    (a, b, folder)
}

fn keep_and_send(p: &mut Profile, src: &Path, text: &str, folder: &Path) {
    std::fs::create_dir_all(src).unwrap();
    std::fs::write(src.join("book.txt"), text).unwrap();
    p.sync().unwrap();
    p.keep_folder(src, false).unwrap();
    p.keep_send_chunks(&DirBlindStore::new(folder.to_path_buf()))
        .unwrap();
    p.sync().unwrap();
}

/// Make every file in the store look as if it arrived `days` ago.
fn age_store(dir: &Path, days: u64) {
    for item in std::fs::read_dir(dir).unwrap() {
        let path = item.unwrap().path();
        if path.is_dir() {
            age_store(&path, days);
        } else {
            let then = SystemTime::now() - Duration::from_secs(days * 86_400);
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(then)
                .unwrap();
        }
    }
}

fn apply() -> SweepOptions {
    SweepOptions {
        apply: true,
        ..SweepOptions::default()
    }
}

/// The honest device's two versions are two months old. A phone whose date is
/// far ahead then saves the same file three times.
#[test]
fn a_wrong_date_does_not_push_real_versions_out() {
    let t = Tmp::new("ahead");
    // The circle itself is old too: a device's clock never goes back.
    let (mut a, mut b, folder) = at(-61 * DAY as i64, || pair(&t));
    let (sa, sb) = (t.0.join("src-a"), t.0.join("src-b"));
    for text in ["real one", "real two"] {
        at(-60 * DAY as i64, || {
            keep_and_send(&mut a, &sa, text, &folder)
        });
    }
    for text in ["wrong 1", "wrong 2", "wrong 3"] {
        at(60 * YEAR, || keep_and_send(&mut b, &sb, text, &folder));
    }
    a.sync().unwrap();
    age_store(&folder.join("blobs"), 60);

    let r = a.keep_sweep(&folder, &apply()).unwrap();
    assert!(r.blocked.is_empty(), "{:?}", r.blocked);
    assert_eq!(
        (r.versions_retired, r.pieces),
        (0, 0),
        "a version was thrown away: {r:?}"
    );
}

/// One phone was far ahead, then was set right. Its own numbers still say which
/// versions are newest, and its old ones are still retired in time.
#[test]
fn a_phone_that_was_set_right_keeps_its_newest_and_no_more() {
    let t = Tmp::new("set-right");
    let (mut a, _b, folder) = at(-61 * DAY as i64, || pair(&t));
    let src = t.0.join("src");
    for text in ["wrong 1", "wrong 2"] {
        at(60 * YEAR, || keep_and_send(&mut a, &src, text, &folder));
    }
    for text in ["right 1", "right 2", "right 3"] {
        keep_and_send(&mut a, &src, text, &folder);
    }
    // Just arrived: a future date is not believed, the store's time is.
    let r = a.keep_sweep(&folder, &apply()).unwrap();
    assert_eq!((r.versions_retired, r.future_dated), (0, 5), "{r:?}");
    age_store(&folder.join("blobs"), 60);
    let r = a.keep_sweep(&folder, &apply()).unwrap();
    assert_eq!((r.versions_retired, r.pieces), (2, 2), "{r:?}");
    let dst = t.0.join("dst");
    a.keep_fetch(&dst, Some(&DirBlindStore::new(folder)))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(dst.join("book.txt")).unwrap(),
        "right 3"
    );
}
