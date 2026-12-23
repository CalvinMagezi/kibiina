//! ADR-0044: a phone's pin names a spare publisher key from the start, and only
//! that spare can move the pin. Real files and real folders. Keys are
//! throwaway.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_core::role::Role;
use kibiina_crypto::OsEntropy;
use kibiina_node::Profile;
use kibiina_node::app::serve::Server;
use kibiina_node::app::{
    Carried, Installer, KeyChange, Outcome, PackInput, Refusal, ReleaseKey, SpareKey, follow, pack,
};
use kibiina_sync::DirBlindStore;

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-keys-{}-{}-{name}",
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

fn spare(n: u8) -> SpareKey {
    SpareKey::from_seed([n; 32])
}

/// The first key: its working seed and the spare it names.
fn first() -> ReleaseKey {
    ReleaseKey::new([1; 32], spare(2).keys_hash(), Vec::new())
}

/// What the publisher does when keys change: the spare signs, becomes the
/// working key and names a new spare.
fn change(old: &ReleaseKey, spare_n: u8, next_n: u8, apps: &[(&str, u64)]) -> ReleaseKey {
    let apps: Vec<(String, u64)> = apps.iter().map(|(a, v)| (a.to_string(), *v)).collect();
    let signed = KeyChange::sign(
        &spare(spare_n),
        old.identity().keys_hash(),
        spare(next_n).keys_hash(),
        &apps,
        &OsEntropy,
    )
    .unwrap();
    let mut changes = old.changes().to_vec();
    changes.push(signed);
    ReleaseKey::from_spare(&spare(spare_n), spare(next_n).keys_hash(), changes)
}

fn try_release(key: &ReleaseKey, version: u64) -> Result<Carried, kibiina_core::error::Error> {
    pack(
        key,
        &PackInput {
            app: "dairy",
            version,
            created_ms: 1_800_000_000_000,
            prev: None,
            entry: "index.html",
            allow_secrets: &[],
        },
        vec![(
            "index.html".into(),
            format!("<!doctype html><title>dairy {version}</title>").into_bytes(),
        )],
        &OsEntropy,
    )
}

fn release(key: &ReleaseKey, version: u64) -> Carried {
    try_release(key, version).unwrap()
}

fn pin(k: &ReleaseKey) -> [u8; 32] {
    k.identity().fingerprint()
}

fn phone(t: &Tmp) -> Installer {
    Installer::open(&t.path("apps"), "dairy").unwrap()
}

fn running(i: &Installer) -> Option<u64> {
    i.current().unwrap().map(|c| c.opened.manifest.version)
}

#[test]
fn a_release_that_names_another_spare_is_not_the_pinned_publisher() {
    let t = Tmp::new("spare-in-pin");
    let inst = phone(&t);
    let key = first();
    inst.install_carried(&release(&key, 1), Some(pin(&key)))
        .unwrap();
    // The same working key with another spare: whoever stole the working key
    // cannot quietly put their own spare in its place.
    let thief = ReleaseKey::new([1; 32], spare(9).keys_hash(), Vec::new());
    assert!(matches!(
        inst.install_carried(&release(&thief, 2), None),
        Err(Refusal::WrongPublisher { .. })
    ));
    assert_eq!(running(&inst), Some(1));
}

#[test]
fn a_release_from_the_new_key_brings_the_change_and_needs_no_one() {
    let t = Tmp::new("carried");
    let inst = phone(&t);
    let old = first();
    inst.install_carried(&release(&old, 1), Some(pin(&old)))
        .unwrap();
    let new = change(&old, 2, 3, &[("dairy", 1)]);
    let s = inst.install_carried(&release(&new, 2), None).unwrap();
    assert_eq!(s.version, 2);
    assert_eq!(inst.pin(), Some(pin(&new)));
    // Version 1 was good, so it is still there to go back to.
    inst.rollback().unwrap();
    assert_eq!(running(&inst), Some(1));
    // The old key says nothing here any more.
    assert_eq!(
        inst.install_carried(&release(&old, 3), None).unwrap_err(),
        Refusal::ReplacedKey
    );
}

#[test]
fn after_a_theft_the_huge_version_is_taken_out_and_forgotten() {
    let t = Tmp::new("theft");
    let inst = phone(&t);
    let key = first();
    inst.install_carried(&release(&key, 1), Some(pin(&key)))
        .unwrap();
    // The thief has the working key and uses a number nobody can pass (G-395).
    inst.install_carried(&release(&key, u64::MAX - 1), None)
        .unwrap();

    let new = change(&key, 2, 3, &[("dairy", 1)]);
    let applied = inst.apply_changes(new.changes()).unwrap();
    let moved = applied.moved.unwrap();
    assert_eq!(moved.took_out, Some(u64::MAX - 1));
    assert_eq!(moved.runs, Some(1));
    assert_eq!(inst.taken_out(), Some(u64::MAX - 1));
    assert_eq!(inst.highest().unwrap(), 1);
    assert!(inst.previous().unwrap().is_none());
    // Saying it again changes nothing.
    assert!(inst.apply_changes(new.changes()).unwrap().moved.is_none());

    // The next real release is taken.
    inst.install_carried(&release(&new, 2), None).unwrap();
    assert_eq!(running(&inst), Some(2));
    assert_eq!(inst.taken_out(), None);
}

#[test]
fn with_nothing_good_to_go_back_to_nothing_runs() {
    let t = Tmp::new("nothing-left");
    let inst = phone(&t);
    let key = first();
    inst.install_carried(&release(&key, 7), Some(pin(&key)))
        .unwrap();
    let new = change(&key, 2, 3, &[("dairy", 5)]);
    let moved = inst.apply_changes(new.changes()).unwrap().moved.unwrap();
    assert_eq!((moved.took_out, moved.runs), (Some(7), None));
    assert_eq!(running(&inst), None);

    // The server tells the browser to drop its copy of the bad version.
    let srv = Server::start(t.path("apps"), "dairy", 0).unwrap();
    let ask = |path: &str| {
        use std::io::{Read, Write};
        let addr = srv.addr();
        let mut c = std::net::TcpStream::connect(addr).unwrap();
        write!(
            c,
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
            addr.port()
        )
        .unwrap();
        let mut out = String::new();
        c.read_to_string(&mut out).unwrap();
        out
    };
    let worker = ask("/kibiina-sw.js");
    assert!(worker.starts_with("HTTP/1.1 200"), "{worker}");
    assert!(worker.contains("unregister"), "{worker}");
    let page = ask("/");
    assert!(page.starts_with("HTTP/1.1 503"), "{page}");
    assert!(page.contains("changed keys"), "{page}");
}

#[test]
fn only_the_spare_can_move_a_pin() {
    let t = Tmp::new("only-spare");
    let inst = phone(&t);
    let key = first();
    inst.install_carried(&release(&key, 1), Some(pin(&key)))
        .unwrap();

    // A stranger's key that claims to replace ours.
    let stranger = change(&key, 9, 8, &[("dairy", 0)]);
    // Our own working key, stolen, posing as its own successor.
    let thief = KeyChange::sign(
        &SpareKey::from_seed([1; 32]),
        key.identity().keys_hash(),
        spare(9).keys_hash(),
        &[("dairy".to_string(), 0)],
        &OsEntropy,
    )
    .unwrap();
    // The real change, but it speaks for another app only.
    let other_app = change(&key, 2, 3, &[("gate-book", 1)]);

    for changes in [stranger.changes(), &[thief], other_app.changes()] {
        let a = inst.apply_changes(changes).unwrap();
        assert!(a.moved.is_none() && !a.forked);
    }
    assert_eq!(inst.pin(), Some(pin(&key)));
    assert_eq!(running(&inst), Some(1));
}

#[test]
fn a_changed_byte_anywhere_in_a_change_is_refused() {
    let key = first();
    let real = change(&key, 2, 3, &[("dairy", 1)]).changes()[0].clone();
    let bytes = real.encode();
    assert!(KeyChange::looks_like(&bytes));
    assert_eq!(KeyChange::decode(&bytes).unwrap(), real);
    assert!(bytes.len() < 6_000, "{} bytes", bytes.len());
    for at in (0..bytes.len()).step_by(61).chain([bytes.len() - 1]) {
        let mut x = bytes.clone();
        x[at] ^= 1;
        let taken = KeyChange::decode(&x)
            .map(|c| follow(pin(&key), "dairy", &[c]).steps.len())
            .unwrap_or(0);
        assert_eq!(taken, 0, "a flip at {at} was followed");
    }
    for cut in [0, 1, 20, bytes.len() / 2, bytes.len() - 1] {
        assert!(KeyChange::decode(&bytes[..cut]).is_err());
    }
}

#[test]
fn a_phone_off_for_a_year_follows_every_change_in_order() {
    let t = Tmp::new("chain");
    let inst = phone(&t);
    let a = first();
    inst.install_carried(&release(&a, 1), Some(pin(&a)))
        .unwrap();
    let b = change(&a, 2, 3, &[("dairy", 4)]);
    let c = change(&b, 3, 4, &[("dairy", 9)]);
    // Arrival order does not matter.
    let mut shuffled = c.changes().to_vec();
    shuffled.reverse();
    let moved = inst.apply_changes(&shuffled).unwrap().moved.unwrap();
    assert_eq!(moved.to, pin(&c));
    assert_eq!(inst.highest().unwrap(), 9);
    assert_eq!(running(&inst), Some(1));
    inst.install_carried(&release(&c, 10), None).unwrap();

    // A new phone given the first, printed fingerprint still finds them.
    let t2 = Tmp::new("old-card");
    let fresh = phone(&t2);
    fresh
        .install_carried(&release(&c, 10), Some(pin(&a)))
        .unwrap();
    assert_eq!(fresh.pin(), Some(pin(&c)));
}

#[test]
fn two_different_changes_from_one_spare_are_both_left_alone() {
    let t = Tmp::new("fork");
    let inst = phone(&t);
    let key = first();
    inst.install_carried(&release(&key, 1), Some(pin(&key)))
        .unwrap();
    let one = change(&key, 2, 3, &[("dairy", 1)]);
    let two = change(&key, 2, 4, &[("dairy", 1)]);
    let both = [one.changes()[0].clone(), two.changes()[0].clone()];
    let a = inst.apply_changes(&both).unwrap();
    assert!(a.forked && a.moved.is_none());
    assert_eq!(inst.pin(), Some(pin(&key)));
}

#[test]
fn a_release_at_or_below_the_last_good_version_is_not_packed() {
    let new = change(&first(), 2, 3, &[("dairy", 5)]);
    assert!(try_release(&new, 5).is_err());
    assert!(try_release(&new, 6).is_ok());
}

#[test]
fn the_words_of_a_spare_bring_it_back_and_a_wrong_word_is_caught() {
    let k = spare(7);
    let words = k.words();
    assert_eq!(words.len(), 24);
    let back = SpareKey::from_words(&words.join(" ").to_uppercase()).unwrap();
    assert_eq!(back.keys_hash(), k.keys_hash());
    let mut wrong = words.clone();
    wrong[3] = if words[3] == "zoo" { "zone" } else { "zoo" };
    assert!(SpareKey::from_words(&wrong.join(" ")).is_err());
    assert!(SpareKey::from_words(&words[..23].join(" ")).is_err());
}

#[test]
fn a_change_travels_through_the_circle() {
    let t = Tmp::new("circle");
    let folder = t.path("shared");
    let mut admin = Profile::open(&t.path("a"), "laptop").unwrap();
    admin.init("farm").unwrap();
    admin.set_folder(&folder).unwrap();
    admin.sync().unwrap();
    let mut other = Profile::open(&t.path("b"), "phone").unwrap();
    let invite = admin
        .invite(&other.join_request_code(), Role::Writer, &[])
        .unwrap();
    other.join(&invite, Some(&folder)).unwrap();
    admin.sync().unwrap();
    other.sync().unwrap();
    let store = DirBlindStore::new(&folder);

    let old = first();
    admin.app_put(&release(&old, 1)).unwrap();
    admin.sync().unwrap();
    admin.app_send_chunks(&store).unwrap();
    other.sync().unwrap();
    let inst = Installer::open(&other.apps_dir(), "dairy").unwrap();
    other
        .app_update(&inst, Some(&store), Some(pin(&old)))
        .unwrap();

    // The thief's release is in the circle and installed.
    admin.app_put(&release(&old, 50)).unwrap();
    admin.sync().unwrap();
    admin.app_send_chunks(&store).unwrap();
    other.sync().unwrap();
    other.app_update(&inst, Some(&store), None).unwrap();
    assert_eq!(running(&inst), Some(50));

    // Junk under the same kind does not get in the way, and the change is
    // written once however often it is put.
    let stranger = change(&old, 9, 8, &[("dairy", 0)]);
    admin.app_put_change(&stranger.changes()[0]).unwrap();
    let new = change(&old, 2, 3, &[("dairy", 1)]);
    admin.app_put_change(&new.changes()[0]).unwrap();
    admin.app_put_change(&new.changes()[0]).unwrap();
    assert_eq!(admin.app_changes().unwrap().len(), 2);
    admin.app_put(&release(&new, 2)).unwrap();
    assert_eq!(admin.app_changes().unwrap().len(), 2);
    admin.sync().unwrap();
    admin.app_send_chunks(&store).unwrap();
    other.sync().unwrap();

    let r = other.app_update(&inst, Some(&store), None).unwrap();
    assert_eq!(
        r.outcome,
        Outcome::Updated {
            from: Some(1),
            to: 2
        }
    );
    assert_eq!(inst.pin(), Some(pin(&new)));
    assert!(r.passed_over.is_empty(), "{:?}", r.passed_over);
}
