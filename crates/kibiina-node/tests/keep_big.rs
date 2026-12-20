//! ADR-0036: a file bigger than one blob is kept as parts and a manifest, so an
//! encrypted backup of a database can travel in a circle. Two devices, real
//! SQLite, real files, a shared folder as the store. Keys are throwaway.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_core::role::Role;
use kibiina_node::Profile;
use kibiina_node::blob::MAX_BLOB_BYTES;
use kibiina_node::keep_big::MAX_BIG_BYTES;

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-big-{}-{}-{name}",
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

fn pair(t: &Tmp) -> (Profile, Profile, PathBuf) {
    let folder = t.path("shared");
    let mut a = Profile::open(&t.path("a"), "laptop").unwrap();
    a.init("backups").unwrap();
    a.set_folder(&folder).unwrap();
    a.sync().unwrap();
    let mut b = Profile::open(&t.path("b"), "old laptop").unwrap();
    let invite = a.invite(&b.join_request_code(), Role::Writer, &[]).unwrap();
    b.join(&invite, Some(&folder)).unwrap();
    a.sync().unwrap();
    b.sync().unwrap();
    (a, b, folder)
}

fn put(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

/// Bytes that differ from place to place, so a part swapped for another is noticed.
fn data(n: usize, seed: usize) -> Vec<u8> {
    (0..n)
        .map(|i| ((i / 7).wrapping_mul(31).wrapping_add(i / 4096 * seed)) as u8)
        .collect()
}

fn send(a: &mut Profile, b: &mut Profile, folder: &Path) {
    let store = kibiina_sync::DirBlindStore::new(folder.to_path_buf());
    a.sync().unwrap();
    a.keep_send_chunks(&store).unwrap();
    b.sync().unwrap();
    b.keep_send_chunks(&store).unwrap();
    a.sync().unwrap();
}

fn store(folder: &Path) -> kibiina_sync::DirBlindStore {
    kibiina_sync::DirBlindStore::new(folder.to_path_buf())
}

fn files_in(p: &Path) -> usize {
    let mut n = 0;
    for e in std::fs::read_dir(p).unwrap() {
        let e = e.unwrap().path();
        n += if e.is_dir() { files_in(&e) } else { 1 };
    }
    n
}

#[test]
fn a_file_over_one_blob_travels_whole_and_a_change_costs_one_part() {
    let t = Tmp::new("travel");
    let (mut a, mut b, folder) = pair(&t);
    let src = t.path("src-a");
    // Two full parts and a short one.
    let mut backup = data(2 * MAX_BLOB_BYTES + 5_000_000, 3);
    put(&src, "hq/vault.db.enc", &backup);
    put(&src, "hq/note.txt", b"small beside big");

    let r = a.keep_folder(&src, false).unwrap();
    assert_eq!((r.added, r.changed, r.unchanged), (2, 0, 0));
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    assert_eq!(r.bytes_sealed, backup.len() as u64 + 16);

    // Nothing changed: nothing sealed again.
    let again = a.keep_folder(&src, false).unwrap();
    assert_eq!((again.added, again.changed, again.unchanged), (0, 0, 2));
    assert_eq!(again.bytes_sealed, 0);

    send(&mut a, &mut b, &folder);
    let dst = t.path("dst-b");
    let f = b.keep_fetch(&dst, Some(&store(&folder))).unwrap();
    assert_eq!((f.written, f.waiting.len(), f.skipped.len()), (2, 0, 0));
    assert!(std::fs::read(dst.join("hq/vault.db.enc")).unwrap() == backup);
    assert_eq!(
        std::fs::read(dst.join("hq/note.txt")).unwrap(),
        b"small beside big"
    );
    // Nothing is left half written next to it.
    let names: Vec<_> = std::fs::read_dir(dst.join("hq"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");
    // The store holds no readable name, and no more than ciphertext.
    for e in walk(&folder) {
        let bytes = std::fs::read(&e).unwrap();
        assert!(!bytes.windows(12).any(|w| w == b"vault.db.enc"));
    }

    // Fetching again is a no-op.
    let f = b.keep_fetch(&dst, Some(&store(&folder))).unwrap();
    assert_eq!((f.written, f.unchanged), (0, 2));

    // One byte changes in the middle part: only that part is sealed anew, so
    // the store gains about one part's pieces, not the whole file's.
    let before = files_in(&folder.join("blobs"));
    backup[MAX_BLOB_BYTES + 10] ^= 0xff;
    put(&src, "hq/vault.db.enc", &backup);
    let r = a.keep_folder(&src, false).unwrap();
    assert_eq!((r.added, r.changed), (0, 1));
    send(&mut a, &mut b, &folder);
    let grown = files_in(&folder.join("blobs")) - before;
    let whole = backup.len() / (64 * 1024);
    assert!(
        grown < whole / 2,
        "grew by {grown} pieces, the whole file is {whole}"
    );
    let f = b.keep_fetch(&dst, Some(&store(&folder))).unwrap();
    assert_eq!(f.written, 1);
    assert!(std::fs::read(dst.join("hq/vault.db.enc")).unwrap() == backup);
    assert_eq!(a.state_hash().unwrap(), b.state_hash().unwrap());
}

#[test]
fn the_size_of_one_blob_stays_the_old_way_and_one_byte_more_is_big() {
    let t = Tmp::new("edge");
    let (mut a, mut b, folder) = pair(&t);
    let src = t.path("src-a");
    put(&src, "exact.bin", &data(MAX_BLOB_BYTES, 5));
    put(&src, "over.bin", &data(MAX_BLOB_BYTES + 1, 6));
    let r = a.keep_folder(&src, false).unwrap();
    assert_eq!((r.added, r.skipped.len()), (2, 0));
    let view = a.keep_view().unwrap();
    assert!(view.latest["exact.bin"].file.is_some());
    assert!(view.latest["over.bin"].big.is_some());
    send(&mut a, &mut b, &folder);
    let dst = t.path("dst-b");
    let f = b.keep_fetch(&dst, Some(&store(&folder))).unwrap();
    assert_eq!(f.written, 2);
    assert!(std::fs::read(dst.join("exact.bin")).unwrap() == data(MAX_BLOB_BYTES, 5));
    assert!(std::fs::read(dst.join("over.bin")).unwrap() == data(MAX_BLOB_BYTES + 1, 6));
}

#[test]
fn a_file_that_grows_past_a_blob_or_shrinks_back_is_still_one_file() {
    let t = Tmp::new("grow");
    let (mut a, mut b, folder) = pair(&t);
    let src = t.path("src-a");
    let dst = t.path("dst-b");
    put(&src, "db.enc", b"small at first");
    a.keep_folder(&src, false).unwrap();
    send(&mut a, &mut b, &folder);
    b.keep_fetch(&dst, Some(&store(&folder))).unwrap();

    let grown = data(MAX_BLOB_BYTES + 100, 2);
    put(&src, "db.enc", &grown);
    let r = a.keep_folder(&src, false).unwrap();
    assert_eq!((r.added, r.changed), (0, 1));
    send(&mut a, &mut b, &folder);
    let f = b.keep_fetch(&dst, Some(&store(&folder))).unwrap();
    assert_eq!((f.written, f.skipped.len()), (1, 0));
    assert!(std::fs::read(dst.join("db.enc")).unwrap() == grown);

    put(&src, "db.enc", b"small again");
    let r = a.keep_folder(&src, false).unwrap();
    assert_eq!(r.changed, 1);
    send(&mut a, &mut b, &folder);
    let f = b.keep_fetch(&dst, Some(&store(&folder))).unwrap();
    assert_eq!(f.written, 1);
    assert_eq!(std::fs::read(dst.join("db.enc")).unwrap(), b"small again");

    // And a removal of a big file is a removal like any other.
    put(&src, "db.enc", &grown);
    a.keep_folder(&src, false).unwrap();
    send(&mut a, &mut b, &folder);
    b.keep_fetch(&dst, Some(&store(&folder))).unwrap();
    std::fs::remove_file(src.join("db.enc")).unwrap();
    assert_eq!(a.keep_folder(&src, true).unwrap().removed, 1);
    send(&mut a, &mut b, &folder);
    let f = b.keep_fetch(&dst, Some(&store(&folder))).unwrap();
    assert_eq!(f.removed, 1);
    assert!(!dst.join("db.enc").exists());
}

#[test]
fn pieces_that_have_not_arrived_leave_no_half_file_and_arrive_later() {
    let t = Tmp::new("wait");
    let (mut a, mut b, folder) = pair(&t);
    let src = t.path("src-a");
    let backup = data(MAX_BLOB_BYTES + 3_000_000, 4);
    put(&src, "db.enc", &backup);
    a.keep_folder(&src, false).unwrap();
    // The log goes, the pieces do not.
    a.sync().unwrap();
    b.sync().unwrap();
    let dst = t.path("dst-b");
    let f = b.keep_fetch(&dst, Some(&store(&folder))).unwrap();
    assert_eq!((f.written, f.waiting), (0, vec!["db.enc".to_string()]));
    assert!(!dst.join("db.enc").exists());

    // Only the manifest and the first part arrive. The rest still waits, and
    // what did arrive is kept on b for the next run.
    let pieces: Vec<PathBuf> = {
        let mut v = walk(&a_stash(&t));
        v.sort();
        v
    };
    let half = pieces.len() / 2;
    let s = store(&folder);
    let dir = a
        .blob_dir(
            a.keep_view().unwrap().latest["db.enc"]
                .big
                .as_ref()
                .unwrap()
                .manifest
                .epoch,
        )
        .unwrap();
    use kibiina_sync::BlindStore;
    for p in &pieces[..half] {
        let name = p.file_name().unwrap().to_string_lossy();
        s.put_if_absent(&format!("{dir}{name}"), &std::fs::read(p).unwrap())
            .unwrap();
    }
    let f = b.keep_fetch(&dst, Some(&s)).unwrap();
    assert_eq!((f.written, f.waiting.len()), (0, 1));
    assert!(!dst.join("db.enc").exists());

    a.keep_send_chunks(&s).unwrap();
    let f = b.keep_fetch(&dst, Some(&s)).unwrap();
    assert_eq!((f.written, f.waiting.len()), (1, 0));
    assert!(std::fs::read(dst.join("db.enc")).unwrap() == backup);
}

fn a_stash(t: &Tmp) -> PathBuf {
    let chunks = t.path("a").join("chunks");
    let epoch = std::fs::read_dir(&chunks).unwrap().next().unwrap().unwrap();
    epoch.path()
}

#[test]
fn a_damaged_part_in_the_store_is_refused_and_never_written() {
    let t = Tmp::new("damage");
    let (mut a, mut b, folder) = pair(&t);
    let src = t.path("src-a");
    put(&src, "db.enc", &data(MAX_BLOB_BYTES + 1_000_000, 8));
    a.keep_folder(&src, false).unwrap();
    send(&mut a, &mut b, &folder);
    // Flip a byte in the biggest piece the store holds.
    let mut pieces = walk(&folder.join("blobs"));
    pieces.sort_by_key(|p| std::fs::metadata(p).unwrap().len());
    let victim = pieces.last().unwrap();
    let mut bytes = std::fs::read(victim).unwrap();
    bytes[10] ^= 1;
    std::fs::write(victim, bytes).unwrap();

    let dst = t.path("dst-b");
    let r = b.keep_fetch(&dst, Some(&store(&folder)));
    assert!(r.is_err(), "a damaged piece must be an error");
    assert!(!dst.join("db.enc").exists());
}

#[test]
fn a_hostile_writer_cannot_make_a_big_record_that_lies() {
    let t = Tmp::new("hostile");
    let (mut a, mut b, folder) = pair(&t);
    let hex = |c: char| c.to_string().repeat(64);
    let total = MAX_BLOB_BYTES as u64 + 1;
    let ok = |total: u64, size: u64, chunks: usize| {
        let mut s = format!(
            "keep/1\npath hq/x.bin\ntotal {total}\nsize {size}\nepoch 0\ncontent {}\nidentity {}\n",
            hex('a'),
            hex('b')
        );
        for _ in 0..chunks {
            s.push_str(&format!("chunk {}\n", hex('c')));
        }
        s
    };
    for payload in [
        ok(10, 100, 1),                            // too small to be big
        ok(MAX_BIG_BYTES + 1, 100, 1),             // past the cap
        ok(total, 0, 0),                           // no manifest
        ok(total, MAX_BLOB_BYTES as u64 + 1, 513), // manifest past a blob
        ok(total, 100, 3),                         // wrong number of pieces
        format!("{}extra line\n", ok(total, 100, 1)),
        ok(total, 100, 1).replace("hq/x.bin", "../x.bin"),
    ] {
        a.add("keep.big", &payload).unwrap();
    }
    // One honest-looking record whose manifest was never sealed: it reads, and
    // fetch finds the pieces missing rather than writing anything.
    a.add("keep.big", &ok(total, 100, 1)).unwrap();
    send(&mut a, &mut b, &folder);
    let view = b.keep_view().unwrap();
    assert_eq!(view.unreadable, 7);
    assert_eq!(view.latest.len(), 1);
    let dst = t.path("dst-b");
    let f = b.keep_fetch(&dst, Some(&store(&folder))).unwrap();
    assert_eq!((f.written, f.waiting.len()), (0, 1));
    assert!(!dst.join("hq/x.bin").exists());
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
