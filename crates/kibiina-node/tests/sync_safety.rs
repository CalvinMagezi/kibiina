//! G-130 and G-131: a sync that is cut, or served damaged files, must never
//! leave a device believing it has entries it does not have.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use kibiina_core::entry::Entry;
use kibiina_core::error::Error;
use kibiina_core::role::Role;
use kibiina_core::{DeviceId, Heads};
use kibiina_node::Profile;
use kibiina_store::{Appended, Persist, SqliteStore, Store};
use kibiina_sync::{BlindStore, DirBlindStore};

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);
impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-safety-{}-{}-{name}",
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

fn texts(p: &Profile) -> Vec<String> {
    p.list().unwrap().into_iter().map(|r| r.text).collect()
}

#[test]
fn a_cut_folder_file_is_read_again_when_it_is_whole() {
    let t = Tmp::new("cut");
    let folder = t.path("shared");
    let mut a = Profile::open(&t.path("a"), "laptop").unwrap();
    a.init("notes").unwrap();
    a.set_folder(&folder).unwrap();
    a.add("note", "one").unwrap();
    a.sync().unwrap();
    let mut b = Profile::open(&t.path("b"), "old laptop").unwrap();
    let invite = a.invite(&b.join_request_code(), Role::Writer, &[]).unwrap();
    b.join(&invite, Some(&folder)).unwrap();
    a.add("note", "two").unwrap();
    a.sync().unwrap();

    // A sync tool shows the files before their bytes are all there.
    let store = DirBlindStore::new(&folder);
    let mut whole = Vec::new();
    for n in store
        .list("")
        .unwrap()
        .into_iter()
        .filter(|n| n.ends_with(".seg"))
    {
        let p = folder.join(&n);
        let bytes = std::fs::read(&p).unwrap();
        std::fs::write(&p, &bytes[..bytes.len() / 2]).unwrap();
        whole.push((p, bytes));
    }
    let r = b.sync().unwrap();
    assert!(r.unreadable > 0);
    assert!(texts(&b).is_empty());

    for (p, bytes) in whole {
        std::fs::write(p, bytes).unwrap();
    }
    let r = b.sync().unwrap();
    assert_eq!(r.unreadable, 0);
    assert_eq!(texts(&b), vec!["one", "two"]);
}

/// A store that stops saving on command, as a phone does when the system ends the app.
struct Dies {
    inner: SqliteStore,
    dead: Arc<AtomicBool>,
}

impl Store for Dies {
    fn append(&mut self, entry: Entry) -> Result<Appended, Error> {
        if self.dead.load(Ordering::SeqCst) {
            return Err(Error::Storage("the process was stopped".into()));
        }
        self.inner.append(entry)
    }
    fn range(&self, author: &DeviceId, first: u64, last: u64) -> Vec<Entry> {
        self.inner.range(author, first, last)
    }
    fn heads(&self) -> Heads {
        self.inner.heads()
    }
}

impl Persist for Dies {
    fn kv_get(&self, key: &str) -> Result<Option<Vec<u8>>, Error> {
        Persist::kv_get(&self.inner, key)
    }
    fn kv_set(&self, key: &str, value: &[u8]) -> Result<(), Error> {
        Persist::kv_set(&self.inner, key, value)
    }
    fn kv_prefix(&self, prefix: &str) -> Result<Vec<(String, Vec<u8>)>, Error> {
        Persist::kv_prefix(&self.inner, prefix)
    }
    fn seen_all(&self) -> Result<Vec<String>, Error> {
        Persist::seen_all(&self.inner)
    }
    fn seen_add(&self, names: &[String]) -> Result<(), Error> {
        Persist::seen_add(&self.inner, names)
    }
    fn all_entries(&self) -> Result<Vec<Entry>, Error> {
        Persist::all_entries(&self.inner)
    }
    fn flush(&self) -> Result<(), Error> {
        Persist::flush(&self.inner)
    }
}

#[test]
fn a_sync_that_stops_before_saving_is_not_remembered_as_done() {
    let t = Tmp::new("dies");
    let folder = t.path("shared");
    let mut a = Profile::open(&t.path("a"), "laptop").unwrap();
    a.init("notes").unwrap();
    a.set_folder(&folder).unwrap();
    a.sync().unwrap();

    let (seed, secret) = Profile::new_device_secrets();
    let dead = Arc::new(AtomicBool::new(false));
    let db = t.path("b.db");
    let store = Dies {
        inner: SqliteStore::open(&db).unwrap(),
        dead: dead.clone(),
    };
    let mut b = Profile::from_parts(seed, secret, Box::new(store), t.path("b"), "phone").unwrap();
    let invite = a.invite(&b.join_request_code(), Role::Writer, &[]).unwrap();
    b.join(&invite, Some(&folder)).unwrap();
    a.add("note", "news").unwrap();
    a.sync().unwrap();

    dead.store(true, Ordering::SeqCst);
    assert!(b.sync().is_err(), "the save failed");
    drop(b);

    // The device starts again on the same file and syncs.
    let store = SqliteStore::open(&db).unwrap();
    let mut b = Profile::from_parts(seed, secret, Box::new(store), t.path("b"), "phone").unwrap();
    b.sync().unwrap();
    assert_eq!(
        texts(&b),
        vec!["news"],
        "what was not saved is fetched again"
    );
}
