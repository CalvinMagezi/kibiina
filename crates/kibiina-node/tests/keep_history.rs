//! ADR-0049: old versions can be listed and brought back, a change made apart
//! on two devices is said once, a sweep's removals are known everywhere, and a
//! fetch looks at the room on the disk first. Real SQLite, real files, a shared
//! folder as the store. Keys are throwaway.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use kibiina_core::role::Role;
use kibiina_node::Profile;
use kibiina_node::keep::{FetchReport, KeepReport, Roads};
use kibiina_node::keep_history::Brought;
use kibiina_node::keep_space::RESERVE_BYTES;
use kibiina_node::keep_sweep::SweepOptions;
use kibiina_sync::{BlindStore, DirBlindStore, MeteredStore};

static N: AtomicU32 = AtomicU32::new(0);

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

impl World {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "kibiina-history-{}-{}-{name}",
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

    fn folder(&self) -> PathBuf {
        self.root.join("shared")
    }

    fn store(&self) -> DirBlindStore {
        DirBlindStore::new(self.folder())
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

fn pieces_in(folder: &Path) -> usize {
    let Ok(dirs) = std::fs::read_dir(folder.join("blobs")) else {
        return 0;
    };
    dirs.map(|d| std::fs::read_dir(d.unwrap().path()).unwrap().count())
        .sum()
}

fn keep(p: &mut Profile, dir: &Path) -> KeepReport {
    p.keep_folder(dir, false).unwrap()
}

fn fetch(p: &Profile, dir: &Path, store: &DirBlindStore) -> FetchReport {
    p.keep_fetch(dir, Some(store)).unwrap()
}

#[test]
fn taking_turns_is_never_called_a_clash() {
    let mut w = World::new("turns");
    let (da, db, store) = (w.dir("da"), w.dir("db"), w.store());
    write(&da, "one");
    keep(&mut w.a, &da);
    w.sync();
    for turn in 0..3 {
        assert!(fetch(&w.b, &db, &store).rivals.is_empty(), "{turn}");
        write(&db, &format!("phone {turn}"));
        let r = keep(&mut w.b, &db);
        assert!(r.rivals.is_empty() && r.outranked.is_empty(), "{r:?}");
        w.sync();
        assert!(fetch(&w.a, &da, &store).rivals.is_empty(), "{turn}");
        write(&da, &format!("laptop {turn}"));
        assert!(keep(&mut w.a, &da).rivals.is_empty());
        w.sync();
    }
}

#[test]
fn a_change_made_apart_is_said_once_on_each_device_and_saving_settles_it() {
    let mut w = World::new("apart");
    let (da, db, store) = (w.dir("da"), w.dir("db"), w.store());
    write(&da, "start");
    keep(&mut w.a, &da);
    w.sync();
    fetch(&w.b, &db, &store);

    // Both change it with no link between them.
    write(&da, "laptop's figure");
    assert!(keep(&mut w.a, &da).rivals.is_empty());
    std::thread::sleep(Duration::from_millis(5));
    write(&db, "phone's figure");
    assert!(keep(&mut w.b, &db).rivals.is_empty());
    w.sync();

    for (p, dir) in [(&w.a, &da), (&w.b, &db)] {
        let r = fetch(p, dir, &store);
        assert_eq!(r.rivals.len(), 1, "{r:?}");
        assert_eq!(r.rivals[0].author, w.a.device_id());
        assert_eq!(read(dir), "phone's figure");
        assert!(fetch(p, dir, &store).rivals.is_empty(), "said twice");
    }

    // The other one is there to be had.
    let other = &w.a.keep_versions("book.txt").unwrap()[1];
    let out = w.dir("out").join("old.txt");
    let got =
        w.a.keep_bring_back(
            "book.txt",
            &other.name,
            &out,
            &Roads::default(),
            &mut |_| true,
        )
        .unwrap();
    assert_eq!(got, Brought::Written);
    assert_eq!(std::fs::read_to_string(out).unwrap(), "laptop's figure");

    // Saving after being told settles it: a folder that never heard is silent.
    write(&da, "both figures");
    assert!(keep(&mut w.a, &da).rivals.is_empty());
    w.sync();
    let fresh = w.dir("fresh");
    assert!(fetch(&w.b, &fresh, &store).rivals.is_empty());
    assert_eq!(read(&fresh), "both figures");
}

#[test]
fn keeping_over_a_change_not_yet_fetched_says_so() {
    let mut w = World::new("over");
    let (da, db, store) = (w.dir("da"), w.dir("db"), w.store());
    write(&da, "start");
    keep(&mut w.a, &da);
    w.sync();
    fetch(&w.b, &db, &store);
    write(&da, "laptop");
    keep(&mut w.a, &da);
    w.sync(); // the phone has the record, its folder does not
    write(&db, "phone");
    let r = keep(&mut w.b, &db);
    assert_eq!(r.rivals.len(), 1, "{r:?}");
    assert_eq!(r.rivals[0].author, w.a.device_id());
    assert!(r.outranked.is_empty());

    // A folder that makes its own file of a name the circle already has.
    w.sync();
    let mine = w.dir("mine");
    write(&mine, "nothing to do with it");
    let r = keep(&mut w.a, &mine);
    assert_eq!(r.rivals.len(), 1, "{r:?}");
}

#[test]
fn an_untouched_old_copy_is_not_saved_over_a_newer_one() {
    let mut w = World::new("stale");
    let (da, db, store) = (w.dir("da"), w.dir("db"), w.store());
    write(&da, "start");
    keep(&mut w.a, &da);
    w.sync();
    fetch(&w.b, &db, &store);
    write(&da, "newer");
    keep(&mut w.a, &da);
    w.sync();

    // The phone's nightly keep, before it has fetched.
    let r = keep(&mut w.b, &db);
    assert_eq!((r.changed, r.behind.len()), (0, 1), "{r:?}");
    assert_eq!(w.b.keep_versions("book.txt").unwrap().len(), 2);
    fetch(&w.b, &db, &store);
    assert_eq!(read(&db), "newer");

    // Putting the old words back on purpose is a change, and is saved.
    write(&db, "start");
    assert_eq!(keep(&mut w.b, &db).changed, 1);

    // A removal elsewhere is not undone by an untouched copy either.
    w.sync();
    fetch(&w.a, &da, &store);
    std::fs::remove_file(da.join("book.txt")).unwrap();
    w.a.keep_folder(&da, true).unwrap();
    w.sync();
    let r = keep(&mut w.b, &db);
    assert_eq!((r.added, r.behind.len()), (0, 1), "{r:?}");
}

#[test]
fn a_swept_version_is_called_retired_on_every_device() {
    let mut w = World::new("retired");
    let (da, out) = (w.dir("da"), w.dir("out"));
    for text in ["one", "two", "three"] {
        write(&da, text);
        keep(&mut w.a, &da);
        w.sync();
    }
    let versions = w.b.keep_versions("book.txt").unwrap();
    assert_eq!(versions.len(), 3);
    assert!(versions[2].current && !versions[0].current);
    let oldest = versions[0].name.clone();
    let store = w.store();
    let stores: [&dyn BlindStore; 1] = [&store];
    let roads = Roads {
        free: &stores,
        ..Roads::default()
    };

    // Without any store the phone does not have it, and says only that.
    let got =
        w.b.keep_bring_back(
            "book.txt",
            &oldest,
            &out.join("a"),
            &Roads::default(),
            &mut |_| true,
        )
        .unwrap();
    assert_eq!(got, Brought::NotHere);

    let folder = w.folder();
    let swept =
        w.a.keep_sweep(
            &folder,
            &SweepOptions {
                keep_versions: 1,
                keep_days: 0,
                min_piece_age: Duration::ZERO,
                apply: true,
            },
        )
        .unwrap();
    assert_eq!(
        (swept.pieces, swept.not_noted),
        (2, None),
        "{:?}",
        swept.blocked
    );
    let left = pieces_in(&folder);
    w.sync();
    // The keeper still holds its own copies, and does not send them back.
    assert_eq!(pieces_in(&folder), left);
    let waiting = w.a.keep_waiting(&store).unwrap();
    assert_eq!(waiting.pieces, 0, "{waiting:?}");
    let tidied = w.a.keep_free_sent(&stores, Duration::ZERO).unwrap();
    assert_eq!(tidied.unsent, 0, "{tidied:?}");
    let got =
        w.b.keep_bring_back("book.txt", &oldest, &out.join("b"), &roads, &mut |_| true)
            .unwrap();
    assert!(matches!(got, Brought::Retired(ms) if ms > 0), "{got:?}");
    assert!(
        w.b.keep_versions("book.txt").unwrap()[0]
            .retired_ms
            .is_some()
    );

    // Nothing is written over, and a name that is not a version is refused.
    let taken = out.join("taken");
    std::fs::write(&taken, "mine").unwrap();
    let newest = &versions[2].name;
    assert!(
        w.b.keep_bring_back("book.txt", newest, &taken, &roads, &mut |_| true)
            .is_err()
    );
    assert_eq!(std::fs::read_to_string(&taken).unwrap(), "mine");
    assert!(
        w.b.keep_bring_back(
            "book.txt",
            "00000000-9",
            &out.join("c"),
            &roads,
            &mut |_| { true }
        )
        .is_err()
    );
}

#[test]
fn a_file_that_does_not_fit_is_left_out_before_it_is_paid_for() {
    let mut w = World::new("room");
    let da = w.dir("da");
    write(&da, "small");
    let big: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
    std::fs::write(da.join("photo.bin"), &big).unwrap();
    keep(&mut w.a, &da);
    w.sync();

    let paid = MeteredStore::new(w.store());
    let tight = |_: &Path| Some(RESERVE_BYTES + 1000);
    let roads = Roads {
        free: &[],
        paid: Some(&paid),
        room: Some(&tight),
    };
    let db = w.dir("db");
    let r =
        w.b.keep_fetch_asking(&db, &roads, &mut |n| {
            assert_eq!(n.files, 1, "only what fits is asked about");
            true
        })
        .unwrap()
        .unwrap();
    assert_eq!((r.written, r.no_room.len()), (1, 1), "{r:?}");
    assert_eq!(r.no_room[0].path, "photo.bin");
    assert!(r.no_room[0].need >= big.len() as u64 && r.no_room[0].free <= 1000);
    assert!(!db.join("photo.bin").exists());
    assert_eq!(paid.meter().gets, 1, "nothing was read for the big one");

    // With no check it is written.
    let r = w.b.keep_fetch(&db, Some(&w.store())).unwrap();
    assert_eq!((r.written, r.no_room.len()), (1, 0));
}
