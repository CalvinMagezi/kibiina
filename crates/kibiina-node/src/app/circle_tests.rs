//! What a member can put into the circle to get in the way of an update
//! (G-658, G-659). Keys are throwaway.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_crypto::OsEntropy;
use kibiina_sync::MemBlindStore;

use super::*;
use crate::app::{PackInput, ReleaseKey, SpareKey, pack};

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-junk-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn key() -> ReleaseKey {
    ReleaseKey::new(
        [7; 32],
        SpareKey::from_seed([8; 32]).keys_hash(),
        Vec::new(),
    )
}

fn release() -> Carried {
    pack(
        &key(),
        &PackInput {
            app: "dairy",
            version: 2,
            created_ms: 2,
            prev: None,
            entry: "index.html",
            allow_secrets: &[],
        },
        vec![("index.html".into(), vec![b'x'; 40_000])],
        &OsEntropy,
    )
    .unwrap()
}

/// The entry a member would write: the real signed list, pieces that nobody has.
fn junk(p: &mut Profile, c: &Carried, real: &[BlobRef], salt: u8) {
    let mut blobs = real.to_vec();
    for chunk in blobs.iter_mut().flat_map(|b| b.chunks.iter_mut()) {
        *chunk = [salt; 32];
    }
    p.write_entry(EntryClass::Data, KIND_RELEASE, &encode(&c.release, &blobs))
        .unwrap();
}

/// A device in a circle, the release, and the references a real copy carries.
fn circle(t: &Tmp) -> (Profile, Carried, Vec<BlobRef>, MemBlindStore) {
    let mut p = Profile::open(&t.0.join("home"), "laptop").unwrap();
    p.init("farm").unwrap();
    let c = release();
    let store = MemBlindStore::default();
    p.app_put(&c).unwrap();
    p.app_send_chunks(&store).unwrap();
    let blobs = p.app_offers().unwrap().0.remove(0).blobs;
    // As on a device that only heard of it: the pieces are in the store only.
    std::fs::remove_dir_all(p.stash_dir(blobs[0].epoch)).unwrap();
    (p, c, blobs, store)
}

fn update(p: &Profile, t: &Tmp, store: &MemBlindStore) -> UpdateReport {
    let inst = Installer::open(&t.0.join("apps"), "dairy").unwrap();
    p.app_update_over(&inst, &[store], Some(key().identity().fingerprint()))
        .unwrap()
}

#[test]
fn either_way_an_admin_names_a_publisher_counts_once_and_a_withdrawal_wins() {
    let t = Tmp::new("named");
    let (mut p, _, _, store) = circle(&t);
    update(&p, &t, &store);
    let inst = Installer::open(&t.0.join("apps"), "dairy").unwrap();
    let want = key().identity().fingerprint();
    assert_eq!(p.app_named_publisher("dairy", None).unwrap(), None);
    p.app_share_pin(&inst).unwrap();
    assert_eq!(p.app_named_publisher("dairy", None).unwrap(), Some(want));
    p.app_choose(&crate::app::Choice {
        app: "dairy".into(),
        publisher: None,
        stopped: BTreeSet::new(),
    })
    .unwrap();
    let chosen = p.app_choices().unwrap().remove("dairy");
    assert_eq!(
        p.app_named_publisher("dairy", chosen.as_ref()).unwrap(),
        None
    );
}

#[test]
fn a_copy_written_after_the_real_one_does_not_hide_it() {
    let t = Tmp::new("after");
    let (mut p, c, real, store) = circle(&t);
    junk(&mut p, &c, &real, 3);
    let r = update(&p, &t, &store);
    assert_eq!(r.outcome, Outcome::Updated { from: None, to: 2 });
}

#[test]
fn a_copy_written_before_the_real_one_does_not_hide_it() {
    let t = Tmp::new("before");
    let mut p = Profile::open(&t.0.join("home"), "laptop").unwrap();
    p.init("farm").unwrap();
    let c = release();
    // The member wrote theirs first, pointing at pieces nobody has.
    let (sealed, _) = p.blob_seal(&c.files[0]).unwrap();
    junk(&mut p, &c, &[sealed], 1);
    let store = MemBlindStore::default();
    p.app_put(&c).unwrap();
    p.app_send_chunks(&store).unwrap();
    let real = p.app_offers().unwrap().0.remove(1).blobs;
    std::fs::remove_dir_all(p.stash_dir(real[0].epoch)).unwrap();
    let r = update(&p, &t, &store);
    assert_eq!(r.outcome, Outcome::Updated { from: None, to: 2 });
}

#[test]
fn copies_that_all_point_nowhere_say_the_files_have_not_come() {
    let t = Tmp::new("waiting");
    let mut p = Profile::open(&t.0.join("home"), "laptop").unwrap();
    p.init("farm").unwrap();
    let c = release();
    let (sealed, _) = p.blob_seal(&c.files[0]).unwrap();
    junk(&mut p, &c, std::slice::from_ref(&sealed), 1);
    junk(&mut p, &c, &[sealed], 2);
    let r = update(&p, &t, &MemBlindStore::default());
    assert_eq!(
        r.outcome,
        Outcome::Waiting {
            version: 2,
            files: 1
        }
    );
}

#[test]
fn only_a_few_copies_from_one_member_are_tried() {
    let t = Tmp::new("many");
    let (mut p, c, real, _store) = circle(&t);
    for salt in 0..10 {
        junk(&mut p, &c, &real, salt);
    }
    let inst = Installer::open(&t.0.join("apps"), "dairy").unwrap();
    let found = p
        .app_newest(
            &inst,
            Some(key().identity().fingerprint()),
            &Default::default(),
        )
        .unwrap();
    assert_eq!(found.newest.unwrap().1.len(), COPIES_PER_AUTHOR);
}
