//! BRIEF-04 phase B: a folder of files kept in a circle. Two devices, real
//! SQLite, real files, a shared folder as the store. Keys are throwaway.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_core::role::Role;
use kibiina_node::Profile;
use kibiina_node::keep::Roads;
use kibiina_node::keep::check_path;
use kibiina_sync::BlindStore;

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-keep-{}-{}-{name}",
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

/// An owner and a second device in one circle, sharing a folder.
fn pair(t: &Tmp) -> (Profile, Profile, PathBuf) {
    let folder = t.path("shared");
    let mut a = Profile::open(&t.path("a"), "laptop").unwrap();
    a.init("notes").unwrap();
    a.set_folder(&folder).unwrap();
    a.sync().unwrap();
    let mut b = Profile::open(&t.path("b"), "old laptop").unwrap();
    let invite = a.invite(&b.join_request_code(), Role::Writer, &[]).unwrap();
    b.join(&invite, Some(&folder)).unwrap();
    a.sync().unwrap();
    b.sync().unwrap();
    (a, b, folder)
}

/// Free stores and one that costs money, with no check of disk room.
fn roads<'a>(free: &'a [&'a dyn BlindStore], paid: &'a dyn BlindStore) -> Roads<'a> {
    Roads {
        free,
        paid: Some(paid),
        room: None,
    }
}

fn put(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

fn big(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 31 % 251) as u8).collect()
}

fn sync_both(a: &mut Profile, b: &mut Profile, folder: &Path) {
    let store = kibiina_sync::DirBlindStore::new(folder.to_path_buf());
    a.sync().unwrap();
    a.keep_send_chunks(&store).unwrap();
    b.sync().unwrap();
    b.keep_send_chunks(&store).unwrap();
    a.sync().unwrap();
}

#[test]
fn files_travel_with_their_bytes_through_a_shared_folder() {
    let t = Tmp::new("travel");
    let (mut a, mut b, folder) = pair(&t);
    let src = t.path("src-a");
    let multi = big(200_000); // four chunks
    put(&src, "readme.txt", b"hello");
    put(&src, "docs/plan.md", &multi);
    put(&src, "empty.txt", b"");
    put(&src, ".hidden", b"never kept");
    let r = a.keep_folder(&src, false).unwrap();
    assert_eq!((r.added, r.changed, r.unchanged), (3, 0, 0));
    assert!(
        r.skipped.is_empty(),
        "hidden names are skipped without noise"
    );

    // Nothing changed: nothing written. Same bytes twice: still nothing.
    let again = a.keep_folder(&src, false).unwrap();
    assert_eq!((again.added, again.changed, again.unchanged), (0, 0, 3));

    sync_both(&mut a, &mut b, &folder);

    let dst = t.path("dst-b");
    let f = b
        .keep_fetch(
            &dst,
            Some(&kibiina_sync::DirBlindStore::new(folder.clone())),
        )
        .unwrap();
    assert_eq!((f.written, f.waiting.len()), (3, 0));
    assert_eq!(std::fs::read(dst.join("docs/plan.md")).unwrap(), multi);
    assert_eq!(std::fs::read(dst.join("empty.txt")).unwrap(), b"");
    assert!(!dst.join(".hidden").exists());

    // The store holds no readable names or text.
    for entry in walk(&folder) {
        let bytes = std::fs::read(&entry).unwrap();
        assert!(!bytes.windows(5).any(|w| w == b"hello"));
        assert!(!bytes.windows(7).any(|w| w == b"plan.md"));
    }

    // A change on b goes back to a.
    put(&dst, "readme.txt", b"hello, changed on b");
    let r = b.keep_folder(&dst, false).unwrap();
    assert_eq!((r.added, r.changed), (0, 1));
    sync_both(&mut a, &mut b, &folder);
    let back = a
        .keep_fetch(&src, Some(&kibiina_sync::DirBlindStore::new(folder)))
        .unwrap();
    assert_eq!(back.written, 1);
    assert_eq!(
        std::fs::read(src.join("readme.txt")).unwrap(),
        b"hello, changed on b"
    );
    assert_eq!(a.state_hash().unwrap(), b.state_hash().unwrap());
}

fn walk(p: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(p).unwrap() {
        let e = e.unwrap().path();
        if e.is_dir() {
            out.extend(walk(&e));
        } else {
            out.push(e);
        }
    }
    out
}

#[test]
fn fetch_never_overwrites_a_change_that_was_not_kept() {
    let t = Tmp::new("unsaved");
    let (mut a, mut b, folder) = pair(&t);
    let store = kibiina_sync::DirBlindStore::new(folder.clone());
    let src = t.path("src-a");
    put(&src, "todo.txt", b"v1");
    a.keep_folder(&src, false).unwrap();
    sync_both(&mut a, &mut b, &folder);
    let dst = t.path("dst-b");
    b.keep_fetch(&dst, Some(&store)).unwrap();

    // a writes v2. b types something of its own and has not kept it.
    put(&src, "todo.txt", b"v2 from a");
    a.keep_folder(&src, false).unwrap();
    put(&dst, "todo.txt", b"typed on b, not kept");
    sync_both(&mut a, &mut b, &folder);
    let f = b.keep_fetch(&dst, Some(&store)).unwrap();
    assert_eq!(f.written, 0);
    assert_eq!(f.skipped.len(), 1);
    assert_eq!(
        std::fs::read(dst.join("todo.txt")).unwrap(),
        b"typed on b, not kept"
    );

    // Keeping it first makes the replacement safe, and nothing is lost.
    b.keep_folder(&dst, false).unwrap();
    sync_both(&mut a, &mut b, &folder);
    let f = b.keep_fetch(&dst, Some(&store)).unwrap();
    assert_eq!(f.skipped.len(), 0);
    let now = std::fs::read(dst.join("todo.txt")).unwrap();
    assert!(now == b"v2 from a" || now == b"typed on b, not kept");
    let view = b.keep_view().unwrap();
    assert_eq!(
        view.history["todo.txt"].len(),
        3,
        "all three versions stay in the log"
    );
}

#[test]
fn removal_is_only_recorded_on_request() {
    let t = Tmp::new("prune");
    let (mut a, mut b, folder) = pair(&t);
    let store = kibiina_sync::DirBlindStore::new(folder.clone());
    let src = t.path("src-a");
    put(&src, "a.txt", b"one");
    put(&src, "b.txt", b"two");
    a.keep_folder(&src, false).unwrap();
    sync_both(&mut a, &mut b, &folder);
    let dst = t.path("dst-b");
    b.keep_fetch(&dst, Some(&store)).unwrap();

    // An empty folder, kept without --prune, erases nothing.
    let empty = t.path("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let r = b.keep_folder(&empty, false).unwrap();
    assert_eq!(r.removed, 0);
    assert_eq!(
        b.keep_view()
            .unwrap()
            .latest
            .values()
            .filter(|k| k.file.is_some())
            .count(),
        2
    );

    std::fs::remove_file(src.join("b.txt")).unwrap();
    let r = a.keep_folder(&src, true).unwrap();
    assert_eq!(r.removed, 1);
    sync_both(&mut a, &mut b, &folder);
    let f = b.keep_fetch(&dst, Some(&store)).unwrap();
    assert_eq!(f.removed, 1);
    assert!(!dst.join("b.txt").exists());
    assert!(dst.join("a.txt").exists());
}

#[test]
fn a_hostile_writer_cannot_aim_a_file_outside_the_folder() {
    let t = Tmp::new("hostile");
    let (mut a, mut b, folder) = pair(&t);
    // A writer's own device can put any text in an entry, so write the
    // dangerous paths by hand, bypassing the checks `keep` makes.
    for bad in [
        "../escape.txt",
        "/etc/passwd",
        "ok/../../escape.txt",
        ".git/hooks/pre-commit",
        "a//b",
        "win\\path.txt",
        "c:evil.txt",
    ] {
        let payload = format!("keep/1\npath {bad}\n");
        a.add("keep.gone", &payload).unwrap();
        assert!(check_path(bad).is_err(), "{bad} must be refused");
    }
    sync_both(&mut a, &mut b, &folder);
    let view = b.keep_view().unwrap();
    assert!(view.latest.is_empty());
    assert_eq!(view.unreadable, 7);
    let dst = t.path("dst-b");
    let f = b.keep_fetch(&dst, None).unwrap();
    assert_eq!(f.written + f.removed, 0);
    assert!(!t.path("escape.txt").exists());
}

#[cfg(unix)]
#[test]
fn a_link_in_the_way_is_never_followed() {
    let t = Tmp::new("link");
    let (mut a, mut b, folder) = pair(&t);
    let store = kibiina_sync::DirBlindStore::new(folder.clone());
    let src = t.path("src-a");
    put(&src, "docs/note.txt", b"inside");
    let r = a.keep_folder(&src, false).unwrap();
    assert_eq!(r.added, 1);
    sync_both(&mut a, &mut b, &folder);

    // On b, `docs` is a link to somewhere else. Fetch must not write through it.
    let outside = t.path("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let dst = t.path("dst-b");
    std::fs::create_dir_all(&dst).unwrap();
    std::os::unix::fs::symlink(&outside, dst.join("docs")).unwrap();
    let f = b.keep_fetch(&dst, Some(&store)).unwrap();
    assert_eq!(f.written, 0);
    assert_eq!(f.skipped.len(), 1);
    assert!(std::fs::read_dir(&outside).unwrap().next().is_none());

    // And keep does not follow a link out of the folder either.
    put(&outside, "secret.txt", b"not ours");
    std::os::unix::fs::symlink(&outside, src.join("sneaky")).unwrap();
    let r = a.keep_folder(&src, false).unwrap();
    assert_eq!(r.added, 0);
    assert_eq!(r.skipped.len(), 1);
}

#[test]
fn pieces_that_have_not_arrived_wait_instead_of_failing() {
    let t = Tmp::new("waiting");
    let (mut a, mut b, folder) = pair(&t);
    let src = t.path("src-a");
    put(&src, "photo.bin", &big(100_000));
    a.keep_folder(&src, false).unwrap();
    // Entries sync, but a never sends the pieces.
    a.sync().unwrap();
    b.sync().unwrap();
    let store = kibiina_sync::DirBlindStore::new(folder.clone());
    let dst = t.path("dst-b");
    let f = b.keep_fetch(&dst, Some(&store)).unwrap();
    assert_eq!((f.written, f.waiting.len()), (0, 1));
    // Sending the pieces fixes it, with no other change.
    assert!(a.keep_send_chunks(&store).unwrap().sent > 0);
    assert_eq!(
        a.keep_send_chunks(&store).unwrap().sent,
        0,
        "safe to repeat"
    );
    let f = b.keep_fetch(&dst, Some(&store)).unwrap();
    assert_eq!((f.written, f.waiting.len()), (1, 0));
}

#[test]
fn a_damaged_piece_in_the_store_is_refused() {
    let t = Tmp::new("damaged");
    let (mut a, mut b, folder) = pair(&t);
    let store = kibiina_sync::DirBlindStore::new(folder.clone());
    let src = t.path("src-a");
    put(&src, "f.bin", &big(1000));
    a.keep_folder(&src, false).unwrap();
    sync_both(&mut a, &mut b, &folder);
    for p in walk(&folder.join("blobs")) {
        let mut bytes = std::fs::read(&p).unwrap();
        bytes[0] ^= 1;
        std::fs::write(p, bytes).unwrap();
    }
    let r = b.keep_fetch(&t.path("dst-b"), Some(&store));
    assert!(r.is_err());
    assert!(!t.path("dst-b").join("f.bin").exists());
}

fn stash_files(home: &Path) -> usize {
    let chunks = home.join("chunks");
    if !chunks.exists() {
        return 0;
    }
    walk(&chunks).len()
}

#[test]
fn sealed_copies_go_only_when_every_shared_place_holds_them() {
    use kibiina_sync::{BlindStore, DirBlindStore};
    use std::time::Duration;
    let t = Tmp::new("tidy");
    let (mut a, mut b, folder) = pair(&t);
    let store = DirBlindStore::new(folder.clone());
    let src = t.path("src-a");
    let content = big(300_000);
    put(&src, "docs/plan.md", &content);
    a.keep_folder(&src, false).unwrap();
    let held = stash_files(&t.path("a"));
    assert!(held > 0);

    // Nothing is sent yet: nothing may go.
    let r = a.keep_free_sent(&[&store], Duration::ZERO).unwrap();
    assert_eq!((r.freed, r.unsent), (0, held));
    assert_eq!(stash_files(&t.path("a")), held);

    sync_both(&mut a, &mut b, &folder);

    // Sent, but too new for a one day rule: they stay and are counted.
    let r = a
        .keep_free_sent(&[&store], Duration::from_secs(86_400))
        .unwrap();
    assert_eq!((r.freed, r.too_new), (0, held));

    // A second shared place that holds nothing keeps them too.
    let empty_dir = t.path("other-place");
    std::fs::create_dir_all(&empty_dir).unwrap();
    let empty = DirBlindStore::new(empty_dir);
    let stores: [&dyn BlindStore; 2] = [&store, &empty];
    let r = a.keep_free_sent(&stores, Duration::ZERO).unwrap();
    assert_eq!((r.freed, r.unsent), (0, held));

    // No shared place at all: nothing is known, nothing goes.
    let r = a.keep_free_sent(&[], Duration::ZERO).unwrap();
    assert_eq!(r.freed, 0);

    // Held by the one place this device uses: the copies go, and the files in
    // the folder and the circle's other devices are untouched.
    let r = a.keep_free_sent(&[&store], Duration::ZERO).unwrap();
    assert_eq!((r.freed, r.unsent, r.too_new), (held, 0, 0));
    assert!(r.bytes > 0);
    assert_eq!(stash_files(&t.path("a")), 0);
    assert_eq!(std::fs::read(src.join("docs/plan.md")).unwrap(), content);

    // Both devices can still write the file out: from the shared place.
    let dst_b = t.path("dst-b");
    let f = b.keep_fetch(&dst_b, Some(&store)).unwrap();
    assert_eq!((f.written, f.waiting.len()), (1, 0));
    assert_eq!(std::fs::read(dst_b.join("docs/plan.md")).unwrap(), content);
    let dst_a = t.path("dst-a");
    let f = a.keep_fetch(&dst_a, Some(&store)).unwrap();
    assert_eq!((f.written, f.waiting.len()), (1, 0));
    assert_eq!(std::fs::read(dst_a.join("docs/plan.md")).unwrap(), content);

    // The pieces b read are cached on b, and b can free those too.
    assert!(stash_files(&t.path("b")) > 0);
    let r = b.keep_free_sent(&[&store], Duration::ZERO).unwrap();
    assert!(r.freed > 0);
    assert_eq!(stash_files(&t.path("b")), 0);

    // New work after a tidy still keeps, sends and arrives.
    put(&src, "docs/plan.md", &big(250_000));
    a.keep_folder(&src, false).unwrap();
    assert!(stash_files(&t.path("a")) > 0);
    sync_both(&mut a, &mut b, &folder);
    let f = b.keep_fetch(&dst_b, Some(&store)).unwrap();
    assert_eq!(f.written, 1);
    assert_eq!(
        std::fs::read(dst_b.join("docs/plan.md")).unwrap(),
        big(250_000)
    );
}

/// Every piece file under a store's `blobs/` folder, biggest first.
fn pieces_in(folder: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = walk(&folder.join("blobs"));
    all.sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).unwrap().len()));
    all
}

fn copy_tree(from: &Path, to: &Path) {
    for f in walk(from) {
        let at = to.join(f.strip_prefix(from).unwrap());
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::copy(&f, at).unwrap();
    }
}

/// G-312 and G-310: the folder is read before the store that costs money, that
/// store gives only what the folder lacks, the size it would have to give is
/// told first, and saying no leaves the disk as it was.
#[test]
fn fetch_reads_the_free_store_first_and_tells_the_size_before_paying() {
    use kibiina_sync::{DirBlindStore, MeteredStore};
    let t = Tmp::new("free-first");
    let (mut a, mut b, folder) = pair(&t);
    let src = t.path("src-a");
    let data = big(200_000);
    put(&src, "docs/plan.bin", &data);
    put(&src, "note.txt", b"hello");
    a.keep_folder(&src, false).unwrap();
    sync_both(&mut a, &mut b, &folder);
    let elsewhere = t.path("hub-like");
    copy_tree(&folder, &elsewhere);
    let paid = MeteredStore::new(DirBlindStore::new(elsewhere));
    let free = DirBlindStore::new(folder.clone());

    // With no free store all of it would be paid for, and "no" changes nothing.
    let dst = t.path("dst");
    let mut told = None;
    let r = b
        .keep_fetch_asking(&dst, &roads(&[], &paid), &mut |n| {
            told = Some(*n);
            false
        })
        .unwrap();
    assert!(r.is_none());
    let n = told.unwrap();
    assert_eq!((n.files, n.bytes), (2, data.len() as u64 + 5));
    assert_eq!(paid.meter().gets, 0, "asking reads nothing");
    assert!(walk(&dst).is_empty(), "no was not the end of it");

    // One piece of the big file is missing from the folder, another is damaged.
    let pieces = pieces_in(&folder);
    let gone = std::fs::metadata(&pieces[0]).unwrap().len();
    std::fs::remove_file(&pieces[0]).unwrap();
    std::fs::write(&pieces[1], b"damaged on the card").unwrap();
    let mut told = None;
    let r = b
        .keep_fetch_asking(&dst, &roads(&[&free], &paid), &mut |n| {
            told = Some(*n);
            true
        })
        .unwrap()
        .unwrap();
    assert_eq!((r.written, r.waiting.len()), (2, 0));
    assert_eq!(std::fs::read(dst.join("docs/plan.bin")).unwrap(), data);
    let n = told.unwrap();
    assert_eq!(n.files, 1);
    assert!(n.bytes > 0 && n.bytes <= gone, "{n:?} {gone}");
    // Only the two pieces the folder could not give.
    assert_eq!(paid.meter().gets, 2, "{:?}", paid.meter());

    // Everything is here now: nothing to pay, and nothing read.
    let mut told = None;
    b.keep_fetch_asking(&t.path("dst2"), &roads(&[&free], &paid), &mut |n| {
        told = Some(*n);
        true
    })
    .unwrap();
    assert_eq!(told.unwrap().bytes, 0);
    assert_eq!(paid.meter().gets, 2);
}

/// Does this folder treat `a` and `A` as one name? Windows and macOS do.
fn capitals_are_one(t: &Tmp) -> bool {
    std::fs::write(t.path("probe"), b"").unwrap();
    t.path("PROBE").exists()
}

#[test]
fn files_that_differ_only_in_capitals_never_write_over_each_other() {
    let t = Tmp::new("capitals");
    let (mut a, mut b, folder) = pair(&t);
    let store = kibiina_sync::DirBlindStore::new(folder.clone());
    // Two people name two files before either has the other's.
    let (one, two) = (t.path("one"), t.path("two"));
    put(&one, "Book.txt", b"the first");
    put(&two, "book.txt", b"the second");
    a.keep_folder(&one, false).unwrap();
    b.keep_folder(&two, false).unwrap();
    sync_both(&mut a, &mut b, &folder);
    sync_both(&mut a, &mut b, &folder);

    let dst = t.path("dst");
    let f = a.keep_fetch(&dst, Some(&store)).unwrap();
    if capitals_are_one(&t) {
        assert_eq!((f.written, f.skipped.len()), (1, 1), "{:?}", f.skipped);
        // The one that could not be written is not taken as removed.
        let r = a.keep_folder(&dst, true).unwrap();
        assert_eq!((r.removed, r.added, r.changed), (0, 0, 0));
    } else {
        assert_eq!(f.written, 2);
    }
}

#[test]
fn a_folder_that_ignores_capitals_keeps_one_file_under_one_name() {
    let t = Tmp::new("respell");
    let (mut a, _b, _folder) = pair(&t);
    let src = t.path("src");
    put(&src, "Docs/Book.txt", b"the same");
    a.keep_folder(&src, false).unwrap();
    std::fs::rename(src.join("Docs"), src.join("tmp")).unwrap();
    std::fs::rename(src.join("tmp"), src.join("docs")).unwrap();
    let r = a.keep_folder(&src, true).unwrap();
    if capitals_are_one(&t) {
        assert_eq!((r.added, r.removed, r.unchanged), (0, 0, 1));
    } else {
        assert_eq!((r.added, r.removed), (1, 1));
    }
}

#[test]
fn a_very_deep_folder_is_no_different() {
    // Past the 260 characters that Windows once stopped at.
    let t = Tmp::new("deep");
    let deep = (0..8).fold(t.path("deep"), |p, _| {
        p.join("a-folder-with-a-long-name-of-forty-letters")
    });
    assert!(deep.as_os_str().len() > 300);
    let mut a = Profile::open(&deep.join("home"), "laptop").unwrap();
    a.init("notes").unwrap();
    drop(a);
    let mut a = Profile::open(&deep.join("home"), "laptop").unwrap();
    let src = deep.join("src");
    put(&src, "note.txt", b"deep down");
    assert_eq!(a.keep_folder(&src, false).unwrap().added, 1);
    let folder = deep.join("shared");
    a.set_folder(&folder).unwrap();
    a.sync().unwrap();
    let store = kibiina_sync::DirBlindStore::new(folder);
    a.keep_send_chunks(&store).unwrap();
    let dst = deep.join("dst");
    assert_eq!(a.keep_fetch(&dst, Some(&store)).unwrap().written, 1);
}

/// A junction is the link any Windows account can make.
#[cfg(windows)]
#[test]
fn a_junction_in_the_way_is_never_followed() {
    let junction = |at: &Path, to: &Path| {
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(at)
            .arg(to)
            .output()
            .unwrap();
        assert!(made.status.success(), "mklink /J failed");
    };
    let t = Tmp::new("junction");
    let (mut a, mut b, folder) = pair(&t);
    let store = kibiina_sync::DirBlindStore::new(folder.clone());
    let src = t.path("src-a");
    put(&src, "docs/note.txt", b"inside");
    a.keep_folder(&src, false).unwrap();
    sync_both(&mut a, &mut b, &folder);

    let outside = t.path("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let dst = t.path("dst-b");
    std::fs::create_dir_all(&dst).unwrap();
    junction(&dst.join("docs"), &outside);
    if std::fs::symlink_metadata(dst.join("docs")).is_ok_and(|m| m.is_dir()) {
        eprintln!("skipped: this system (Wine) does not make junctions");
        return;
    }
    let f = b.keep_fetch(&dst, Some(&store)).unwrap();
    assert_eq!((f.written, f.skipped.len()), (0, 1));
    assert!(std::fs::read_dir(&outside).unwrap().next().is_none());

    put(&outside, "secret.txt", b"not ours");
    junction(&src.join("sneaky"), &outside);
    let r = a.keep_folder(&src, false).unwrap();
    assert_eq!((r.added, r.skipped.len()), (0, 1));
}

/// A spreadsheet program holds the file it has open.
#[cfg(windows)]
#[test]
fn a_file_another_program_holds_is_left_and_the_rest_is_done() {
    use std::os::windows::fs::OpenOptionsExt;
    let t = Tmp::new("held");
    let (mut a, mut b, folder) = pair(&t);
    let store = kibiina_sync::DirBlindStore::new(folder.clone());
    let src = t.path("src-a");
    put(&src, "book.csv", b"one");
    put(&src, "note.txt", b"one");
    a.keep_folder(&src, false).unwrap();
    sync_both(&mut a, &mut b, &folder);
    let dst = t.path("dst-b");
    assert_eq!(b.keep_fetch(&dst, Some(&store)).unwrap().written, 2);
    put(&src, "book.csv", b"two two");
    put(&src, "note.txt", b"two two");
    a.keep_folder(&src, false).unwrap();
    sync_both(&mut a, &mut b, &folder);

    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(dst.join("book.csv"))
        .unwrap();
    let f = b.keep_fetch(&dst, Some(&store)).unwrap();
    assert_eq!((f.written, f.skipped.len()), (1, 1), "{:?}", f.skipped);
    let k = b.keep_folder(&dst, true).unwrap();
    assert_eq!((k.removed, k.changed), (0, 0), "{:?}", k.skipped);
    drop(held);
    assert_eq!(b.keep_fetch(&dst, Some(&store)).unwrap().written, 1);
    assert_eq!(std::fs::read(dst.join("book.csv")).unwrap(), b"two two");
}

/// G-859. Pruning says what this folder deleted, and nothing else.
#[test]
fn prune_leaves_alone_what_this_folder_never_had() {
    let t = Tmp::new("never-had");
    let (mut a, mut b, folder) = pair(&t);
    let store = kibiina_sync::DirBlindStore::new(folder.clone());
    let (mine, theirs) = (t.path("mine"), t.path("theirs"));
    put(&theirs, "theirs.txt", b"kept on a");
    a.keep_folder(&theirs, false).unwrap();
    sync_both(&mut a, &mut b, &folder);

    // b has never fetched, and prunes a folder of its own.
    put(&mine, "mine.txt", b"kept on b");
    let r = b.keep_folder(&mine, true).unwrap();
    assert_eq!((r.added, r.removed), (1, 0));
    assert_eq!(r.never_here, ["theirs.txt"]);
    sync_both(&mut a, &mut b, &folder);
    let f = a.keep_fetch(&theirs, Some(&store)).unwrap();
    assert_eq!(f.removed, 0);
    assert!(theirs.join("theirs.txt").exists());

    // Once b has fetched it, deleting it there is a removal again.
    b.keep_fetch(&mine, Some(&store)).unwrap();
    std::fs::remove_file(mine.join("theirs.txt")).unwrap();
    let r = b.keep_folder(&mine, true).unwrap();
    assert_eq!(r.removed, 1);
    assert!(r.never_here.is_empty());
}

/// ADR-0074. Two folders in one circle do not mix, and one can be had alone.
#[test]
fn a_named_folder_travels_alone_and_prunes_only_itself() {
    let t = Tmp::new("named");
    let (mut a, mut b, folder) = pair(&t);
    let store = kibiina_sync::DirBlindStore::new(folder.clone());
    let (books, photos) = (t.path("books"), t.path("photos"));
    put(&books, "notes.txt", b"the books");
    put(&photos, "notes.txt", b"the photos");
    put(&photos, "deep/cow.jpg", &big(70_000));
    assert_eq!(
        a.keep_folder_named(&books, "books", false).unwrap().added,
        1
    );
    assert_eq!(
        a.keep_folder_named(&photos, "photos", false).unwrap().added,
        2
    );
    sync_both(&mut a, &mut b, &folder);

    let free: [&dyn BlindStore; 1] = [&store];
    let nearby = Roads {
        free: &free,
        paid: None,
        room: None,
    };
    let dst = t.path("dst-b");
    let f = b
        .keep_fetch_named(&dst, "photos", &nearby, &mut |_| true)
        .unwrap()
        .unwrap();
    assert_eq!((f.written, f.waiting.len()), (2, 0));
    assert_eq!(std::fs::read(dst.join("notes.txt")).unwrap(), b"the photos");
    assert_eq!(
        std::fs::read(dst.join("deep/cow.jpg")).unwrap(),
        big(70_000)
    );
    assert!(!dst.join("books").exists() && !dst.join("photos").exists());

    // Keeping it again under the name changes nothing. A delete there is a
    // delete under that name, and the other folder is not touched.
    let r = b.keep_folder_named(&dst, "photos", true).unwrap();
    assert_eq!((r.unchanged, r.removed), (2, 0));
    assert!(r.never_here.is_empty(), "{:?}", r.never_here);
    std::fs::remove_file(dst.join("notes.txt")).unwrap();
    let r = b.keep_folder_named(&dst, "photos", true).unwrap();
    assert_eq!(r.removed, 1);
    sync_both(&mut a, &mut b, &folder);
    let f = a
        .keep_fetch_named(&photos, "photos", &nearby, &mut |_| true)
        .unwrap()
        .unwrap();
    assert_eq!(f.removed, 1);
    assert!(!photos.join("notes.txt").exists());
    let view = a.keep_view().unwrap();
    assert!(view.latest["books/notes.txt"].is_there());

    // Without a name it is the whole circle, as folders.
    let all = t.path("all");
    assert_eq!(b.keep_fetch(&all, Some(&store)).unwrap().written, 2);
    assert!(all.join("books/notes.txt").exists());
    assert!(all.join("photos/deep/cow.jpg").exists());

    let wrong = a.keep_fetch_named(&all, "photo", &nearby, &mut |_| true);
    let said = format!("{:?}", wrong.unwrap_err());
    assert!(
        said.contains("there are: books, photos"),
        "a wrong name says what there is: {said}"
    );
    for bad in ["../up", "/abs", ".hidden", "a/"] {
        assert!(a.keep_folder_named(&books, bad, false).is_err(), "{bad}");
    }
}
