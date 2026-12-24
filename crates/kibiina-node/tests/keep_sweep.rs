//! ADR-0037: the keeper retires old versions of kept files from a store it
//! owns. Real SQLite, real files, a shared folder as the store. Keys are
//! throwaway.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use kibiina_core::hex;
use kibiina_core::role::Role;
use kibiina_node::Profile;
use kibiina_node::keep_sweep::SweepOptions;
use kibiina_sync::DirBlindStore;

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-sweep-{}-{}-{name}",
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

/// A keeper that owns the shared folder, and a second device that only reads.
fn pair(t: &Tmp) -> (Profile, Profile, PathBuf) {
    let folder = t.path("shared");
    let mut a = Profile::open(&t.path("a"), "home laptop").unwrap();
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

fn bytes(seed: u8, n: usize) -> Vec<u8> {
    (0..n)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

/// Keep `src`, send the pieces and the entries to the shared folder.
fn keep_and_send(a: &mut Profile, src: &Path, folder: &Path) {
    a.keep_folder(src, false).unwrap();
    a.keep_send_chunks(&DirBlindStore::new(folder.to_path_buf()))
        .unwrap();
    a.sync().unwrap();
}

fn pieces_in(folder: &Path) -> usize {
    fn walk(p: &Path) -> usize {
        let Ok(rd) = std::fs::read_dir(p) else {
            return 0;
        };
        rd.map(|e| e.unwrap().path())
            .map(|e| if e.is_dir() { walk(&e) } else { 1 })
            .sum()
    }
    walk(&folder.join("blobs"))
}

fn now() -> SweepOptions {
    SweepOptions {
        keep_versions: 1,
        keep_days: 0,
        min_piece_age: Duration::ZERO,
        apply: false,
    }
}

#[test]
fn old_versions_go_only_when_asked_and_the_newest_stay_whole() {
    let t = Tmp::new("small");
    let (mut a, mut b, folder) = pair(&t);
    let src = t.path("src");
    std::fs::create_dir_all(&src).unwrap();
    for seed in [1u8, 2, 3, 4] {
        std::fs::write(src.join("db.dump"), bytes(seed, 100_000)).unwrap();
        keep_and_send(&mut a, &src, &folder);
    }
    let all = pieces_in(&folder);
    assert!(all > 4);

    // A dry run counts and removes nothing.
    let dry = a
        .keep_sweep(
            &folder,
            &SweepOptions {
                keep_versions: 2,
                ..now()
            },
        )
        .unwrap();
    assert!(!dry.applied && dry.blocked.is_empty());
    assert_eq!((dry.versions_kept, dry.versions_retired), (2, 2));
    assert!(dry.pieces > 0 && dry.bytes > 0);
    assert_eq!(pieces_in(&folder), all);

    // The window of days keeps what is recent, whatever the count says.
    let recent = a
        .keep_sweep(
            &folder,
            &SweepOptions {
                keep_days: 1,
                ..now()
            },
        )
        .unwrap();
    assert_eq!((recent.versions_retired, recent.pieces), (0, 0));

    // Young pieces are never touched.
    let young = a
        .keep_sweep(
            &folder,
            &SweepOptions {
                keep_versions: 2,
                min_piece_age: Duration::from_secs(7 * 86_400),
                ..now()
            },
        )
        .unwrap();
    assert_eq!(young.pieces, 0);
    assert_eq!(young.too_new, dry.pieces);

    // Applied, it removes exactly what the dry run counted.
    let done = a
        .keep_sweep(
            &folder,
            &SweepOptions {
                keep_versions: 2,
                apply: true,
                ..now()
            },
        )
        .unwrap();
    assert!(done.applied);
    assert_eq!((done.pieces, done.bytes), (dry.pieces, dry.bytes));
    assert_eq!(pieces_in(&folder), all - done.pieces);

    // Doing it again finds nothing more.
    let again = a
        .keep_sweep(
            &folder,
            &SweepOptions {
                keep_versions: 2,
                apply: true,
                ..now()
            },
        )
        .unwrap();
    assert_eq!(again.pieces, 0);

    // Another device still gets the newest version, from the store alone.
    b.sync().unwrap();
    let dst = t.path("dst");
    let f = b
        .keep_fetch(&dst, Some(&DirBlindStore::new(folder.clone())))
        .unwrap();
    assert_eq!((f.written, f.waiting.len()), (1, 0));
    assert_eq!(
        std::fs::read(dst.join("db.dump")).unwrap(),
        bytes(4, 100_000)
    );
}

#[test]
fn a_piece_a_kept_version_shares_is_never_removed() {
    let t = Tmp::new("shared-piece");
    let (mut a, mut b, folder) = pair(&t);
    let src = t.path("src");
    std::fs::create_dir_all(&src).unwrap();
    // The same bytes come back: version 3 is version 1 again.
    for seed in [1u8, 2, 1] {
        std::fs::write(src.join("db.dump"), bytes(seed, 100_000)).unwrap();
        keep_and_send(&mut a, &src, &folder);
    }
    let done = a
        .keep_sweep(
            &folder,
            &SweepOptions {
                apply: true,
                ..now()
            },
        )
        .unwrap();
    assert_eq!(done.versions_retired, 2);
    b.sync().unwrap();
    let dst = t.path("dst");
    let f = b
        .keep_fetch(&dst, Some(&DirBlindStore::new(folder)))
        .unwrap();
    assert_eq!((f.written, f.waiting.len()), (1, 0));
    assert_eq!(
        std::fs::read(dst.join("db.dump")).unwrap(),
        bytes(1, 100_000)
    );
}

#[test]
fn a_device_outside_the_circle_names_no_piece_and_removes_none() {
    let t = Tmp::new("stranger");
    let (mut a, _b, folder) = pair(&t);
    let src = t.path("src");
    std::fs::create_dir_all(&src).unwrap();
    for seed in [1u8, 2] {
        std::fs::write(src.join("db.dump"), bytes(seed, 50_000)).unwrap();
        keep_and_send(&mut a, &src, &folder);
    }
    let before = pieces_in(&folder);
    let mut stranger = Profile::open(&t.path("stranger"), "somebody else").unwrap();
    let opts = SweepOptions {
        apply: true,
        ..now()
    };
    assert!(stranger.keep_sweep(&folder, &opts).is_err());
    assert_eq!(pieces_in(&folder), before);
    // And a path that is not a folder is refused, not made.
    assert!(a.keep_sweep(&t.path("nowhere"), &opts).is_err());
    assert!(!t.path("nowhere").exists());
}

#[test]
fn pieces_nothing_names_are_left_alone() {
    let t = Tmp::new("orphan");
    let (mut a, _b, folder) = pair(&t);
    let src = t.path("src");
    std::fs::create_dir_all(&src).unwrap();
    for seed in [1u8, 2] {
        std::fs::write(src.join("db.dump"), bytes(seed, 50_000)).unwrap();
        keep_and_send(&mut a, &src, &folder);
    }
    // Something else in the same folder: a name no entry gives, as a photo
    // of another app's record would be.
    let dir = a.blob_dir(kibiina_core::ids::Epoch(0)).unwrap();
    let stray = folder.join(format!("{dir}{}", hex::encode(&[7u8; 32])));
    std::fs::write(&stray, b"not ours to judge").unwrap();
    a.keep_sweep(
        &folder,
        &SweepOptions {
            apply: true,
            ..now()
        },
    )
    .unwrap();
    assert!(stray.exists());
}

#[test]
fn a_big_file_keeps_the_parts_its_newest_version_shares() {
    let t = Tmp::new("big");
    let (mut a, mut b, folder) = pair(&t);
    let src = t.path("src");
    std::fs::create_dir_all(&src).unwrap();
    // Three nights of one backup: the first 32 MiB do not change, the tail does.
    let head = bytes(9, 32 << 20);
    for tail in [1u8, 2, 3] {
        let mut v = head.clone();
        v.push(tail);
        std::fs::write(src.join("night.bak"), &v).unwrap();
        keep_and_send(&mut a, &src, &folder);
    }
    let all = pieces_in(&folder);

    // If what the newest version needs cannot be read, nothing is removed.
    let view = a.keep_view().unwrap();
    let big = view.latest["night.bak"].big.clone().unwrap();
    let dir = a.blob_dir(big.manifest.epoch).unwrap();
    let mut hidden = Vec::new();
    for c in &big.manifest.chunks {
        let name = hex::encode(c);
        for at in [
            folder.join(format!("{dir}{name}")),
            t.path("a")
                .join("chunks")
                .join(big.manifest.epoch.0.to_string())
                .join(&name),
        ] {
            let moved = at.with_extension("hidden");
            std::fs::rename(&at, &moved).unwrap();
            hidden.push((at, moved));
        }
    }
    let blocked = a
        .keep_sweep(
            &folder,
            &SweepOptions {
                apply: true,
                ..now()
            },
        )
        .unwrap();
    assert!(!blocked.blocked.is_empty() && !blocked.applied);
    assert_eq!(blocked.pieces, 0);
    for (at, moved) in hidden {
        std::fs::rename(moved, at).unwrap();
    }
    assert_eq!(pieces_in(&folder), all);

    let done = a
        .keep_sweep(
            &folder,
            &SweepOptions {
                apply: true,
                ..now()
            },
        )
        .unwrap();
    assert!(done.blocked.is_empty() && done.applied);
    assert_eq!(done.versions_retired, 2);
    // Two tails and two manifests go; the shared head stays with the newest.
    assert!(done.pieces > 0 && done.pieces < all);

    b.sync().unwrap();
    let dst = t.path("dst");
    let f = b
        .keep_fetch(&dst, Some(&DirBlindStore::new(folder)))
        .unwrap();
    assert_eq!((f.written, f.waiting.len()), (1, 0));
    let got = std::fs::read(dst.join("night.bak")).unwrap();
    assert_eq!(got.len(), (32 << 20) + 1);
    assert_eq!(got[..(32 << 20)], head[..]);
    assert_eq!(got[32 << 20], 3);
}

/// G-849. The same bytes make the same pieces, so a picture on a record can
/// share them with an old version of a kept file. The sweep leaves them.
#[test]
fn a_sweep_leaves_the_pieces_a_picture_on_a_record_needs() {
    let t = Tmp::new("picture");
    let (mut a, mut b, folder) = pair(&t);
    let src = t.path("src");
    std::fs::create_dir_all(&src).unwrap();
    let picture = bytes(7, 100_000);
    std::fs::write(src.join("page.jpg"), &picture).unwrap();
    keep_and_send(&mut a, &src, &folder);

    // The same bytes go on a record, naming the pieces as any app does.
    let (blob, chunks) = a.blob_seal(&picture).unwrap();
    a.stash_blob(&blob, &chunks).unwrap();
    let names: Vec<String> = blob.chunks.iter().map(|c| hex::encode(c)).collect();
    a.add("note", &format!("page 3 {names:?}")).unwrap();

    std::fs::write(src.join("page.jpg"), bytes(8, 100_000)).unwrap();
    keep_and_send(&mut a, &src, &folder);
    let all = pieces_in(&folder);
    let swept = a
        .keep_sweep(
            &folder,
            &SweepOptions {
                apply: true,
                ..now()
            },
        )
        .unwrap();
    assert!(swept.blocked.is_empty());
    assert_eq!(swept.versions_retired, 1);
    // Only the old list of parts may go, never a piece the record names.
    assert!(pieces_in(&folder) + 1 >= all, "{swept:?}");

    b.sync().unwrap();
    let store = DirBlindStore::new(folder.clone());
    assert_eq!(b.blob_fetch(&blob, &[&store]).unwrap(), Some(picture));
}
