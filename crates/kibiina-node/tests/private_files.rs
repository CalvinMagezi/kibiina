//! G-133: what holds keys or words is readable by its owner only, and a file
//! planted beside our temporary files cannot make us write somewhere else.

#![cfg(unix)]

use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_core::role::Role;
use kibiina_node::Profile;
use kibiina_node::profile::write_private_file;
use kibiina_sync::{BlindStore, DirBlindStore};

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);
impl Tmp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-private-{}-{}",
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

fn mode(p: &Path) -> u32 {
    std::fs::metadata(p).unwrap().mode() & 0o777
}

#[test]
fn the_profile_folder_and_its_database_are_owner_only() {
    let t = Tmp::new();
    let dir = t.path("device");
    let mut a = Profile::open(&dir, "laptop").unwrap();
    a.init("notes").unwrap();
    a.add("note", "one").unwrap();
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join("device.key")), 0o600);
    for name in ["state.db", "state.db-wal", "state.db-shm"] {
        let p = dir.join(name);
        if p.exists() {
            assert_eq!(mode(&p), 0o600, "{name}");
        }
    }
}

#[test]
fn an_older_loose_database_is_tightened_on_open() {
    let t = Tmp::new();
    let dir = t.path("device");
    {
        let mut a = Profile::open(&dir, "laptop").unwrap();
        a.init("notes").unwrap();
        a.flush().unwrap();
    }
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir.join("state.db"), std::fs::Permissions::from_mode(0o644)).unwrap();
    let _a = Profile::open(&dir, "laptop").unwrap();
    assert_eq!(mode(&dir.join("state.db")), 0o600);
}

#[test]
fn a_private_file_replaces_a_loose_one_and_is_owner_only() {
    let t = Tmp::new();
    let card = t.path("card.html");
    std::fs::write(&card, b"old").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&card, std::fs::Permissions::from_mode(0o644)).unwrap();
    write_private_file(&card, b"the eight words").unwrap();
    assert_eq!(std::fs::read(&card).unwrap(), b"the eight words");
    assert_eq!(mode(&card), 0o600);
    let fresh = t.path("fresh.html");
    write_private_file(&fresh, b"x").unwrap();
    assert_eq!(mode(&fresh), 0o600);
}

#[test]
fn a_planted_link_beside_the_temporary_files_is_not_followed() {
    let t = Tmp::new();
    let folder = t.path("shared");
    let mut a = Profile::open(&t.path("a"), "laptop").unwrap();
    a.init("notes").unwrap();
    a.set_folder(&folder).unwrap();
    a.sync().unwrap();
    let mut b = Profile::open(&t.path("b"), "old laptop").unwrap();
    let invite = a.invite(&b.join_request_code(), Role::Writer, &[]).unwrap();
    b.join(&invite, Some(&folder)).unwrap();
    let src = t.path("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.txt"), b"hello").unwrap();
    a.keep_folder(&src, false).unwrap();
    a.sync().unwrap();
    a.keep_send_chunks(&DirBlindStore::new(folder.clone()))
        .unwrap();
    b.sync().unwrap();

    let victim = t.path("victim.txt");
    std::fs::write(&victim, b"precious").unwrap();
    // Plant links on every name the kept-file writer and the folder store could pick.
    let dst = t.path("dst");
    std::fs::create_dir_all(&dst).unwrap();
    let pid = std::process::id();
    for n in 0..300 {
        symlink(&victim, dst.join(format!(".kibiina-tmp-{pid}-{n}"))).unwrap();
        symlink(&victim, folder.join(format!(".tmp-{pid}-{n}"))).unwrap();
    }
    symlink(&victim, dst.join(format!(".kibiina-tmp-{pid}"))).unwrap();
    let r = b
        .keep_fetch(&dst, Some(&DirBlindStore::new(folder.clone())))
        .unwrap();
    assert_eq!(r.written, 1);
    assert_eq!(std::fs::read(dst.join("a.txt")).unwrap(), b"hello");
    // A write into the store's own folder goes through a planted name too.
    DirBlindStore::new(folder)
        .put_if_absent("c1/a1/x.seg", b"data")
        .unwrap();
    assert_eq!(std::fs::read(&victim).unwrap(), b"precious");
}

/// G-500. With a key from the phone's key store, the circle keys in the
/// database are sealed, so copied files give no records.
#[test]
fn the_circle_keys_in_the_database_are_sealed_with_the_phones_key() {
    use kibiina_store::SqliteStore;

    let dir = std::env::temp_dir().join(format!("kibiina-sealed-db-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let stored = |dir: &std::path::Path| {
        let s = SqliteStore::open(&dir.join("state.db")).unwrap();
        s.kv_prefix("key/").unwrap()
    };
    // Made as an older build made it: the key readable.
    let mut p = kibiina_node::Profile::open(&dir, "farm phone").unwrap();
    p.init("example farm").unwrap();
    p.add("farm.note", "Morning milk: 24 litres").unwrap();
    drop(p);
    let plain = stored(&dir)[0].1.clone();
    assert_eq!(plain.len(), 32);

    // The app gives its key: what is there is sealed, and still reads.
    let wrap = [5u8; 32];
    let p = kibiina_node::Profile::open_with(&dir, "farm phone", Some(&wrap)).unwrap();
    assert_eq!(p.list().unwrap()[0].text, "Morning milk: 24 litres");
    drop(p);
    let sealed = stored(&dir)[0].1.clone();
    assert!(sealed.len() > 32 && !sealed.windows(32).any(|w| w == plain));
    for name in ["state.db", "state.db-wal"] {
        let bytes = std::fs::read(dir.join(name)).unwrap_or_default();
        assert!(!bytes.windows(32).any(|w| w == plain), "{name}");
    }
    let p = kibiina_node::Profile::open_with(&dir, "farm phone", Some(&wrap)).unwrap();
    assert_eq!(p.list().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
