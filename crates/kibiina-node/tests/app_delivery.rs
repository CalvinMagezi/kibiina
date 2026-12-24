//! ADR-0033 to ADR-0035: a signed release goes from a publisher into a circle,
//! reaches a second device by a shared folder, is checked against a pinned
//! publisher, runs from the device's own storage and can be put back. Real
//! SQLite, real files, real sockets on loopback. Keys are throwaway.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_core::hex;
use kibiina_core::role::Role;
use kibiina_crypto::OsEntropy;
use kibiina_node::Profile;
use kibiina_node::app::serve::Server;
use kibiina_node::app::{
    Carried, Installer, Outcome, PackInput, Refusal, ReleaseKey, SignedRelease, SpareKey, pack,
};
use kibiina_sync::DirBlindStore;

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-app-{}-{}-{name}",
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

fn noise(n: usize, salt: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 31 + salt * 7) % 251) as u8).collect()
}

/// A small app: a page, a script that is most of the bytes, a style, a worker.
fn app_files(js_salt: usize) -> Vec<(String, Vec<u8>)> {
    vec![
        (
            "index.html".into(),
            b"<!doctype html><title>dairy</title><script src=app.js></script>".to_vec(),
        ),
        ("app.js".into(), noise(180_000, js_salt)),
        ("style.css".into(), b"body{font:18px sans-serif}".to_vec()),
        ("sw.js".into(), noise(3_000, 1)),
        ("icons/icon.png".into(), noise(9_000, 2)),
    ]
}

fn release(key: &ReleaseKey, version: u64, js_salt: usize, prev: Option<[u8; 32]>) -> Carried {
    pack(
        key,
        &PackInput {
            app: "dairy",
            version,
            created_ms: 1_800_000_000_000 + version,
            prev,
            entry: "index.html",
            allow_secrets: &[],
        },
        app_files(js_salt),
        &OsEntropy,
    )
    .unwrap()
}

fn file_of<'a>(c: &'a Carried, path: &str) -> &'a Vec<u8> {
    let m = c.release.open().unwrap().unwrap().manifest;
    &c.files[m.files.iter().position(|f| f.path == path).unwrap()]
}

fn file_mut<'a>(c: &'a mut Carried, path: &str) -> &'a mut Vec<u8> {
    let m = c.release.open().unwrap().unwrap().manifest;
    let i = m.files.iter().position(|f| f.path == path).unwrap();
    &mut c.files[i]
}

fn key(seed: u8) -> ReleaseKey {
    ReleaseKey::new(
        [seed; 32],
        SpareKey::from_seed([seed + 100; 32]).keys_hash(),
        Vec::new(),
    )
}

fn id_of(c: &Carried) -> [u8; 32] {
    c.release.open().unwrap().unwrap().id
}

fn pin_of(k: &ReleaseKey) -> [u8; 32] {
    k.identity().fingerprint()
}

// --- the signed release on its own ---------------------------------------

#[test]
fn a_release_verifies_and_any_change_to_it_is_refused() {
    let k = key(1);
    let c = release(&k, 1, 0, None);
    let opened = c.release.open().unwrap().unwrap();
    assert_eq!(opened.manifest.version, 1);
    assert_eq!(opened.identity.fingerprint(), pin_of(&k));
    assert!(c.check_files(&opened).is_ok());

    // The file survives a round trip through its bytes.
    let again = Carried::decode(&c.encode()).unwrap();
    assert_eq!(again, c);

    // One flipped bit anywhere in the signed part, either signature or either
    // key: the release is no longer verified.
    let r = &c.release;
    for which in 0..5 {
        let mut x: SignedRelease = r.clone();
        match which {
            0 => x.manifest_bytes[20] ^= 1,
            1 => x.ed_pub[3] ^= 1,
            2 => x.ed_sig[9] ^= 1,
            3 => x.pq_pub[500] ^= 1,
            _ => x.pq_sig[1000] ^= 1,
        }
        assert!(
            x.open().ok().flatten().is_none(),
            "change {which} was not noticed"
        );
    }
    // A file with one byte changed does not match the list.
    let mut bad = c.clone();
    file_mut(&mut bad, "app.js")[100] ^= 1;
    assert!(bad.check_files(&opened).is_err());
}

#[test]
fn both_signatures_are_needed() {
    // A forger who can redo Ed25519 (a quantum computer) but not ML-DSA: the
    // Ed25519 half is re-signed under the forger's own Ed25519 key. The pq
    // signature covers the Ed25519 key, so it no longer verifies.
    let k = key(2);
    let c = release(&k, 1, 0, None);
    let forger = key(9);
    let other = release(&forger, 1, 0, None);
    let mut mixed = c.release.clone();
    mixed.ed_pub = other.release.ed_pub;
    mixed.ed_sig = other.release.ed_sig.clone();
    assert!(mixed.open().ok().flatten().is_none());
    // And the reverse: the right Ed25519 half with another publisher's pq half.
    let mut mixed = c.release.clone();
    mixed.pq_pub = other.release.pq_pub.clone();
    mixed.pq_sig = other.release.pq_sig.clone();
    assert!(mixed.open().ok().flatten().is_none());
}

#[test]
fn a_release_cannot_be_made_of_files_that_would_be_refused() {
    let k = key(3);
    let input = PackInput {
        app: "dairy",
        version: 1,
        created_ms: 0,
        prev: None,
        entry: "index.html",
        allow_secrets: &[],
    };
    let go = |files: Vec<(&str, &[u8])>, input: &PackInput<'_>| {
        pack(
            &k,
            input,
            files
                .into_iter()
                .map(|(p, b)| (p.to_string(), b.to_vec()))
                .collect(),
            &OsEntropy,
        )
    };
    assert!(go(vec![("index.html", b"x")], &input).is_ok());
    assert!(go(vec![("../index.html", b"x")], &input).is_err());
    assert!(go(vec![("a/.hidden", b"x"), ("index.html", b"x")], &input).is_err());
    assert!(
        go(vec![("a.html", b"x")], &input).is_err(),
        "the entry must be a file"
    );
    assert!(go(vec![("index.html", b"x"), ("index.html", b"y")], &input).is_err());
    assert!(go(vec![], &input).is_err());
    let zero = PackInput {
        version: 0,
        ..PackInput {
            app: "dairy",
            version: 1,
            created_ms: 0,
            prev: None,
            entry: "index.html",
            allow_secrets: &[],
        }
    };
    assert!(go(vec![("index.html", b"x")], &zero).is_err());
    let upper = PackInput {
        app: "Dairy",
        ..PackInput {
            app: "dairy",
            version: 1,
            created_ms: 0,
            prev: None,
            entry: "index.html",
            allow_secrets: &[],
        }
    };
    assert!(go(vec![("index.html", b"x")], &upper).is_err());
}

#[test]
fn garbage_and_cut_files_are_errors_never_panics() {
    let c = release(&key(4), 1, 0, None).encode();
    for cut in [0, 1, 5, 40, 500, 5_000, c.len() / 2, c.len() - 1] {
        assert!(Carried::decode(&c[..cut]).is_err(), "cut at {cut}");
    }
    let mut longer = c.clone();
    longer.push(0);
    assert!(Carried::decode(&longer).is_err());
    for noise_len in [0usize, 1, 7, 100, 4000] {
        let junk = noise(noise_len, 5);
        assert!(Carried::decode(&junk).is_err());
        assert!(SignedRelease::decode(&junk).is_err());
    }
}

// --- one device: install, update, go back --------------------------------

#[test]
fn install_from_a_carried_file_and_the_pin_decides_who_may_publish() {
    let t = Tmp::new("carried");
    let k = key(5);
    let inst = Installer::open(&t.path("apps"), "dairy").unwrap();
    let c = release(&k, 1, 0, None);

    // No pin, none given: nothing is installed.
    assert_eq!(inst.install_carried(&c, None).unwrap_err(), Refusal::NoPin);
    // The wrong fingerprint: refused, and nothing is remembered.
    let wrong = pin_of(&key(6));
    assert!(matches!(
        inst.install_carried(&c, Some(wrong)).unwrap_err(),
        Refusal::WrongPublisher { .. }
    ));
    assert!(inst.pin().is_none());
    assert!(inst.current().unwrap().is_none());
    // The right one: installed, and the pin is kept.
    let s = inst.install_carried(&c, Some(pin_of(&k))).unwrap();
    assert_eq!((s.version, s.was), (1, None));
    assert_eq!(inst.pin(), Some(pin_of(&k)));
    assert_eq!(inst.current().unwrap().unwrap().opened.manifest.version, 1);

    // From now on the pin decides: a release by someone else is refused even if
    // the person is also handed that someone's fingerprint.
    let stranger = release(&key(7), 2, 0, None);
    assert!(matches!(
        inst.install_carried(&stranger, Some(pin_of(&key(7))))
            .unwrap_err(),
        Refusal::WrongPublisher { .. }
    ));
    // Another app's release is not this app's.
    let mut other = release(&k, 2, 0, None);
    other.release = pack(
        &k,
        &PackInput {
            app: "ledger",
            version: 2,
            created_ms: 0,
            prev: None,
            entry: "index.html",
            allow_secrets: &[],
        },
        vec![("index.html".into(), b"x".to_vec())],
        &OsEntropy,
    )
    .unwrap()
    .release;
    assert!(matches!(
        inst.check(&other.release, None).unwrap_err(),
        Refusal::OtherApp { .. }
    ));
}

#[test]
fn a_version_never_goes_down_and_one_number_means_one_release() {
    let t = Tmp::new("order");
    let k = key(8);
    let inst = Installer::open(&t.path("apps"), "dairy").unwrap();
    let v1 = release(&k, 1, 0, None);
    let v2 = release(&k, 2, 1, Some(id_of(&v1)));
    inst.install_carried(&v1, Some(pin_of(&k))).unwrap();
    inst.install_carried(&v2, None).unwrap();

    // A copy of the real, signed, older release: refused. This is what a
    // hostile store or a stale memory card would bring.
    assert_eq!(
        inst.install_carried(&v1, None).unwrap_err(),
        Refusal::OlderThanSeen { have: 2, got: 1 }
    );
    // The same release again is a no-op, not an error to hide.
    assert_eq!(
        inst.install_carried(&v2, None).unwrap_err(),
        Refusal::AlreadyCurrent
    );
    // Two different releases under one number are both refused.
    let twin = release(&k, 2, 99, Some(id_of(&v1)));
    assert_eq!(
        inst.install_carried(&twin, None).unwrap_err(),
        Refusal::SameNumberOtherRelease { version: 2 }
    );
    assert_eq!(inst.current().unwrap().unwrap().opened.manifest.version, 2);
}

#[test]
fn going_back_works_offline_and_is_not_undone_by_the_same_release() {
    let t = Tmp::new("back");
    let k = key(9);
    let inst = Installer::open(&t.path("apps"), "dairy").unwrap();
    let v1 = release(&k, 1, 0, None);
    let v2 = release(&k, 2, 1, Some(id_of(&v1)));
    let v3 = release(&k, 3, 2, Some(id_of(&v2)));
    assert_eq!(inst.rollback().unwrap_err(), Refusal::NothingBefore);
    inst.install_carried(&v1, Some(pin_of(&k))).unwrap();
    assert_eq!(inst.rollback().unwrap_err(), Refusal::NothingBefore);
    inst.install_carried(&v2, None).unwrap();

    let back = inst.rollback().unwrap();
    assert_eq!((back.version, back.was), (1, Some(2)));
    let now = inst.current().unwrap().unwrap();
    assert_eq!(now.opened.manifest.version, 1);
    // The files of version 1 are what is read.
    let js = inst.read(&now, "app.js").unwrap().unwrap();
    assert!(js == noise(180_000, 0));
    // Version 2 is put aside: handing it over again does not bring it back.
    assert_eq!(
        inst.install_carried(&v2, None).unwrap_err(),
        Refusal::WentBackFrom { version: 2 }
    );
    // Only one step back is kept.
    assert_eq!(inst.rollback().unwrap_err(), Refusal::NothingBefore);
    // A newer one is taken.
    assert_eq!(inst.install_carried(&v3, None).unwrap().version, 3);
    // And the highest ever seen still holds: version 2 stays put aside.
    assert_eq!(inst.highest().unwrap(), 3);
}

#[test]
fn a_cut_update_leaves_the_old_version_running() {
    let t = Tmp::new("cut");
    let k = key(10);
    let inst = Installer::open(&t.path("apps"), "dairy").unwrap();
    let v1 = release(&k, 1, 0, None);
    let v2 = release(&k, 2, 1, Some(id_of(&v1)));
    inst.install_carried(&v1, Some(pin_of(&k))).unwrap();

    // The update brings two of three changed files, then the power goes.
    let c = inst.check(&v2.release, None).unwrap();
    let missing = inst.missing(&c);
    assert_eq!(missing.len(), 1, "only app.js changed");
    // Nothing was written for the changed file: the old version is whole.
    let now = inst.current().unwrap().unwrap();
    assert_eq!(now.opened.manifest.version, 1);
    assert!(inst.read(&now, "app.js").unwrap().is_some());
    // A file that does not match its hash is not accepted as an object.
    let wrong = vec![0u8; missing[0].size as usize];
    assert!(matches!(
        inst.put_object(&missing[0], &wrong),
        Err(Refusal::FileMismatch(_))
    ));
    // Activation without the file is refused, and the old version still runs.
    assert!(matches!(inst.activate(&c), Err(Refusal::MissingFiles(1))));
    assert_eq!(inst.current().unwrap().unwrap().opened.manifest.version, 1);
    // The retry finds the work already done: it finishes with no refetch.
    inst.put_object(&missing[0], file_of(&v2, "app.js"))
        .unwrap();
    assert_eq!(inst.activate(&c).unwrap().version, 2);
    assert!(
        inst.missing(&inst.check(&release(&k, 3, 2, None).release, None).unwrap())
            .len()
            == 1
    );
}

#[test]
fn a_file_changed_on_the_disk_is_never_served_or_switched_to() {
    let t = Tmp::new("tamper");
    let k = key(11);
    let inst = Installer::open(&t.path("apps"), "dairy").unwrap();
    let v1 = release(&k, 1, 0, None);
    inst.install_carried(&v1, Some(pin_of(&k))).unwrap();
    let now = inst.current().unwrap().unwrap();
    let css = now
        .opened
        .manifest
        .files
        .iter()
        .find(|f| f.path == "style.css")
        .unwrap();
    let at = t
        .path("apps")
        .join("dairy")
        .join("objects")
        .join(hex::encode(&css.hash));
    let mut bytes = std::fs::read(&at).unwrap();
    bytes[0] ^= 1;
    std::fs::write(&at, bytes).unwrap();
    assert!(matches!(
        inst.read(&now, "style.css"),
        Err(Refusal::FileMismatch(_))
    ));

    // A swapped release file (another publisher's, correctly signed) is not
    // taken for the pinned publisher's.
    let rel_dir = t.path("apps").join("dairy").join("releases");
    let name = std::fs::read_dir(&rel_dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::write(&name, release(&key(12), 1, 0, None).release.encode()).unwrap();
    assert!(inst.current().is_err());
}

#[test]
fn old_files_are_cleaned_but_the_step_back_stays() {
    let t = Tmp::new("clean");
    let k = key(13);
    let inst = Installer::open(&t.path("apps"), "dairy").unwrap();
    let mut prev = None;
    for v in 1..=4 {
        let c = release(&k, v, v as usize, prev);
        prev = Some(id_of(&c));
        inst.install_carried(&c, Some(pin_of(&k))).unwrap();
    }
    // Each update already removed what only older versions used (G-247).
    assert_eq!(inst.clean().unwrap().files, 0);
    let objects = std::fs::read_dir(t.path("apps").join("dairy").join("objects"))
        .unwrap()
        .count();
    // Four files do not change, and two versions keep a script each.
    assert_eq!(objects, 6);
    let back = inst.rollback().unwrap();
    assert_eq!(back.version, 3);
    assert_eq!(inst.current().unwrap().unwrap().opened.manifest.version, 3);
}

// --- two devices through a circle ----------------------------------------

fn pair(t: &Tmp) -> (Profile, Profile, PathBuf) {
    let folder = t.path("shared");
    let mut a = Profile::open(&t.path("a"), "laptop").unwrap();
    a.init("farm").unwrap();
    a.set_folder(&folder).unwrap();
    a.sync().unwrap();
    let mut b = Profile::open(&t.path("b"), "phone").unwrap();
    let invite = a.invite(&b.join_request_code(), Role::Writer, &[]).unwrap();
    b.join(&invite, Some(&folder)).unwrap();
    a.sync().unwrap();
    b.sync().unwrap();
    (a, b, folder)
}

fn deliver(a: &mut Profile, b: &mut Profile, folder: &Path) {
    let store = DirBlindStore::new(folder.to_path_buf());
    a.sync().unwrap();
    a.app_send_chunks(&store).unwrap();
    b.sync().unwrap();
    a.sync().unwrap();
}

#[test]
fn a_release_reaches_a_second_device_and_only_the_changed_file_travels_next_time() {
    let t = Tmp::new("circle");
    let (mut a, mut b, folder) = pair(&t);
    let store = DirBlindStore::new(folder.clone());
    let k = key(20);
    let apps = b.apps_dir();
    let inst = Installer::open(&apps, "dairy").unwrap();

    // Nothing yet.
    let r = b.app_update(&inst, Some(&store), Some(pin_of(&k))).unwrap();
    assert_eq!(r.outcome, Outcome::UpToDate);

    let v1 = release(&k, 1, 0, None);
    a.app_put(&v1).unwrap();
    deliver(&mut a, &mut b, &folder);
    let r = b.app_update(&inst, Some(&store), Some(pin_of(&k))).unwrap();
    assert_eq!(r.outcome, Outcome::Updated { from: None, to: 1 });
    let total: u64 = v1.files.iter().map(|f| f.len() as u64).sum();
    assert_eq!(r.fetched_bytes, total);
    assert_eq!(r.reused_bytes, 0);

    // Version 2 changes the script only.
    let v2 = release(&k, 2, 1, Some(id_of(&v1)));
    a.app_put(&v2).unwrap();
    deliver(&mut a, &mut b, &folder);
    // The size is said before a piece is read, and no leaves things as they were.
    let mut said = Vec::new();
    let r = b
        .app_update_asking(&inst, Some(&store), None, &mut |n| {
            said.push((n.files, n.bytes));
            false
        })
        .unwrap();
    assert_eq!(r.outcome, Outcome::Declined { version: 2 });
    assert_eq!(said, vec![(1, 180_000)], "only the changed script");
    assert_eq!(inst.current().unwrap().unwrap().opened.manifest.version, 1);

    let r = b.app_update(&inst, Some(&store), None).unwrap();
    assert_eq!(
        r.outcome,
        Outcome::Updated {
            from: Some(1),
            to: 2
        }
    );
    assert_eq!(r.fetched_bytes, 180_000, "only app.js moved");
    assert_eq!(r.reused_bytes, total - 180_000);
    let now = inst.current().unwrap().unwrap();
    assert!(inst.read(&now, "app.js").unwrap().unwrap() == noise(180_000, 1));

    // Asking again changes nothing.
    let r = b.app_update(&inst, Some(&store), None).unwrap();
    assert_eq!(r.outcome, Outcome::UpToDate);
}

#[test]
fn a_member_cannot_publish_and_cannot_roll_a_phone_back() {
    let t = Tmp::new("hostile");
    let (mut a, mut b, folder) = pair(&t);
    let store = DirBlindStore::new(folder.clone());
    let k = key(21);
    let inst = Installer::open(&b.apps_dir(), "dairy").unwrap();

    let v1 = release(&k, 1, 0, None);
    let v2 = release(&k, 2, 1, Some(id_of(&v1)));
    a.app_put(&v1).unwrap();
    a.app_put(&v2).unwrap();
    deliver(&mut a, &mut b, &folder);
    let r = b.app_update(&inst, Some(&store), Some(pin_of(&k))).unwrap();
    assert_eq!(r.outcome, Outcome::Updated { from: None, to: 2 });

    // The phone is a member and a writer. It writes a "release" of its own, made
    // with a key of its own, as new as it likes. And the old real release is put
    // in the circle again, as a hostile device would after the newer one.
    let evil = release(&key(99), 50, 5, None);
    b.app_put(&evil).unwrap();
    b.app_put(&v1).unwrap();
    b.sync().unwrap();
    b.app_send_chunks(&store).unwrap();
    a.sync().unwrap();
    let r = a
        .app_update(
            &Installer::open(&a.apps_dir(), "dairy").unwrap(),
            Some(&store),
            Some(pin_of(&k)),
        )
        .unwrap();
    // The laptop takes version 2, not the newest number and not the newest entry.
    assert_eq!(r.outcome, Outcome::Updated { from: None, to: 2 });
    assert!(
        r.passed_over
            .iter()
            .any(|p| p.contains("not made by the publisher")),
        "{:?}",
        r.passed_over
    );

    // The phone itself, which already runs 2, is not moved either.
    let r = b.app_update(&inst, Some(&store), None).unwrap();
    assert_eq!(r.outcome, Outcome::UpToDate);
    assert_eq!(inst.current().unwrap().unwrap().opened.manifest.version, 2);
}

#[test]
fn files_that_have_not_arrived_wait_and_nothing_switches() {
    let t = Tmp::new("waiting");
    let (mut a, mut b, folder) = pair(&t);
    let store = DirBlindStore::new(folder.clone());
    let k = key(22);
    let inst = Installer::open(&b.apps_dir(), "dairy").unwrap();
    a.app_put(&release(&k, 1, 0, None)).unwrap();
    // The entry travels; the pieces are not sent.
    a.sync().unwrap();
    b.sync().unwrap();
    let r = b.app_update(&inst, Some(&store), Some(pin_of(&k))).unwrap();
    assert!(
        matches!(r.outcome, Outcome::Waiting { version: 1, .. }),
        "{:?}",
        r.outcome
    );
    assert!(inst.current().unwrap().is_none());
    // Later the pieces are sent, and the same call finishes the job.
    a.app_send_chunks(&store).unwrap();
    // Nothing was installed, so no publisher is pinned yet: asking without one
    // says so. It does not say "up to date".
    assert_eq!(
        b.app_update(&inst, Some(&store), None).unwrap_err(),
        Refusal::NoPin
    );
    let r = b.app_update(&inst, Some(&store), Some(pin_of(&k))).unwrap();
    assert_eq!(r.outcome, Outcome::Updated { from: None, to: 1 });
}

#[test]
fn a_circle_entry_with_wrong_file_references_cannot_block_the_right_one() {
    let t = Tmp::new("refs");
    let (mut a, mut b, folder) = pair(&t);
    let store = DirBlindStore::new(folder.clone());
    let k = key(23);
    let inst = Installer::open(&b.apps_dir(), "dairy").unwrap();
    let v1 = release(&k, 1, 0, None);
    // The phone relays the real release but with files whose bytes are not the
    // signed ones: put refuses at the door.
    let mut broken = v1.clone();
    file_mut(&mut broken, "app.js")[5] ^= 1;
    assert!(b.app_put(&broken).is_err());
    a.app_put(&v1).unwrap();
    deliver(&mut a, &mut b, &folder);
    let r = b.app_update(&inst, Some(&store), Some(pin_of(&k))).unwrap();
    assert_eq!(r.outcome, Outcome::Updated { from: None, to: 1 });
}

// --- serving from the device's own storage -------------------------------

fn get(addr: std::net::SocketAddr, host: &str, method: &str, path: &str) -> (u16, String, Vec<u8>) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    let split = out
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("a full answer");
    let head = String::from_utf8_lossy(&out[..split]).into_owned();
    let code: u16 = head.split(' ').nth(1).unwrap().parse().unwrap();
    (code, head, out[split + 4..].to_vec())
}

#[test]
fn the_installed_version_is_served_on_loopback_and_nothing_else_is() {
    let t = Tmp::new("serve");
    let k = key(30);
    let apps = t.path("apps");
    let inst = Installer::open(&apps, "dairy").unwrap();
    let srv = Server::start(apps.clone(), "dairy", 0).unwrap();
    let addr = srv.addr();
    assert!(addr.ip().is_loopback());
    let host = format!("127.0.0.1:{}", addr.port());

    // Before anything is installed: not a crash, a plain 503.
    assert_eq!(get(addr, &host, "GET", "/").0, 503);

    let v1 = release(&k, 1, 0, None);
    inst.install_carried(&v1, Some(pin_of(&k))).unwrap();
    let (code, head, body) = get(addr, &host, "GET", "/");
    assert_eq!(code, 200);
    assert!(
        body == *file_of(&v1, "index.html"),
        "the first page is the entry"
    );
    assert!(head.contains("text/html"));
    assert!(head.contains("Content-Security-Policy"));
    // No inline script and no eval for the page: only the release's own files.
    let csp = head
        .lines()
        .find(|l| l.starts_with("Content-Security-Policy"))
        .unwrap();
    assert!(
        csp.contains("script-src 'self' 'wasm-unsafe-eval';"),
        "{csp}"
    );
    assert!(!csp.contains("script-src 'self' 'unsafe"), "{csp}");
    assert!(head.contains("X-Kibiina-Version: 1"));
    let (code, head, body) = get(addr, &host, "GET", "/app.js");
    assert_eq!((code, body.len()), (200, 180_000));
    assert!(head.contains("text/javascript"));
    assert_eq!(
        get(
            addr,
            &format!("localhost:{}", addr.port()),
            "GET",
            "/style.css"
        )
        .0,
        200
    );
    let (code, _, body) = get(addr, &host, "HEAD", "/app.js");
    assert_eq!((code, body.len()), (200, 0));

    // Not in the signed list, a way out of the folder, a query, a wrong method,
    // a Host that is not this machine (a web page reaching us by DNS rebinding).
    assert_eq!(get(addr, &host, "GET", "/secret.txt").0, 404);
    assert_eq!(get(addr, &host, "GET", "/../state").0, 404);
    assert_eq!(get(addr, &host, "GET", "/%2e%2e/state").0, 404);
    assert_eq!(get(addr, &host, "GET", "/pin").0, 404);
    assert_eq!(get(addr, &host, "GET", "/app.js?v=1").0, 200);
    assert_eq!(get(addr, &host, "POST", "/").0, 405);
    assert_eq!(get(addr, "evil.example:80", "GET", "/").0, 421);
    assert_eq!(get(addr, "127.0.0.1:1", "GET", "/").0, 421);

    // An update becomes visible with no restart, and a step back too.
    let v2 = release(&k, 2, 1, Some(id_of(&v1)));
    inst.install_carried(&v2, None).unwrap();
    let (_, head, body) = get(addr, &host, "GET", "/app.js");
    assert!(head.contains("X-Kibiina-Version: 2"));
    assert!(body == noise(180_000, 1));
    inst.rollback().unwrap();
    assert!(get(addr, &host, "GET", "/app.js").2 == noise(180_000, 0));

    // A file damaged on the disk is refused at the moment it would be sent.
    let now = inst.current().unwrap().unwrap();
    let f = now
        .opened
        .manifest
        .files
        .iter()
        .find(|f| f.path == "sw.js")
        .unwrap();
    let at = apps
        .join("dairy")
        .join("objects")
        .join(hex::encode(&f.hash));
    let mut bytes = std::fs::read(&at).unwrap();
    bytes[10] ^= 1;
    std::fs::write(&at, bytes).unwrap();
    let (code, _, body) = get(addr, &host, "GET", "/sw.js");
    assert_eq!(code, 500);
    assert!(!body.windows(5).any(|w| w == noise(5, 0).as_slice()));
}

#[test]
fn the_server_refuses_anything_but_the_loopback_address_by_construction() {
    // There is no way to ask for another address: the only argument is a port.
    let t = Tmp::new("bind");
    let srv = Server::start(t.path("apps"), "dairy", 0).unwrap();
    assert!(srv.addr().ip().is_loopback());
}

// --- what the design costs, measured -------------------------------------

#[test]
fn what_a_signed_release_costs_in_bytes() {
    let k = key(40);
    let c = release(&k, 1, 0, None);
    let files: usize = c.files.iter().map(Vec::len).sum();
    let signed = c.release.encode().len();
    // Two public keys and two signatures: 32 + 64 + 1,952 + 3,309 = 5,357 bytes,
    // plus the list (about 60 bytes a file).
    assert!(signed < 5_357 + 1_000, "signed release is {signed} bytes");
    assert!(signed > 5_357);
    let t = std::time::Instant::now();
    for _ in 0..20 {
        assert!(c.release.open().unwrap().is_some());
    }
    println!(
        "app files {files} B, signed release {signed} B, carried file {} B, both signatures checked in {:?} each (debug build)",
        c.encode().len(),
        t.elapsed() / 20
    );
}

#[test]
fn an_admins_word_on_the_publisher_reaches_a_device_that_joins() {
    let t = Tmp::new("shared-pin");
    let (mut a, mut b, folder) = pair(&t);
    let store = DirBlindStore::new(folder.clone());
    let k = key(30);
    a.app_put(&release(&k, 1, 0, None)).unwrap();
    deliver(&mut a, &mut b, &folder);
    let inst = Installer::open(&b.apps_dir(), "dairy").unwrap();

    // Nobody has said who publishes it, and the joiner was given no fingerprint.
    assert_eq!(
        b.app_update(&inst, Some(&store), None).unwrap_err(),
        Refusal::NoPin
    );
    // A writer's word does not count.
    let theirs = Installer::open(&b.apps_dir(), "other").unwrap();
    assert!(b.app_share_pin(&theirs).is_err());

    // The admin installs with a fingerprint they checked, and shares it.
    let mine = Installer::open(&a.apps_dir(), "dairy").unwrap();
    assert!(a.app_share_pin(&mine).is_err(), "nothing installed yet");
    a.app_update(&mine, Some(&store), Some(pin_of(&k))).unwrap();
    assert_eq!(a.app_share_pin(&mine).unwrap(), pin_of(&k));
    deliver(&mut a, &mut b, &folder);

    let r = b.app_update(&inst, Some(&store), None).unwrap();
    assert_eq!(r.outcome, Outcome::Updated { from: None, to: 1 });
    assert!(r.pin_from_circle);
    assert!(!r.circle_names_another);
    assert_eq!(inst.pin(), Some(pin_of(&k)));
}

#[test]
fn a_sealed_app_is_never_replaced_by_a_web_page() {
    // ADR-0068: a publisher cannot quietly turn an app that could not send
    // anything out into one that can, and no page version is kept to go back to.
    let t = Tmp::new("sealed");
    let k = key(11);
    let made = |version: u64, entry: &str| {
        pack(
            &k,
            &PackInput {
                app: "dairy",
                version,
                created_ms: 1_800_000_000_000 + version,
                prev: None,
                entry,
                allow_secrets: &[],
            },
            app_files(version as usize),
            &OsEntropy,
        )
        .unwrap()
    };
    let inst = Installer::open(&t.path("apps"), "dairy").unwrap();
    inst.install_carried(&made(1, "index.html"), Some(pin_of(&k)))
        .unwrap();
    assert!(!inst.was_sealed());

    inst.install_carried(&made(2, "app.js"), None).unwrap();
    assert!(inst.was_sealed());
    assert!(inst.previous().unwrap().is_none(), "no page to go back to");
    assert_eq!(inst.rollback().unwrap_err(), Refusal::NothingBefore);

    assert_eq!(
        inst.install_carried(&made(3, "index.html"), None)
            .unwrap_err(),
        Refusal::Unsealed
    );
    assert_eq!(inst.current().unwrap().unwrap().opened.manifest.version, 2);

    // Sealed follows sealed, and going back stays sealed.
    inst.install_carried(&made(4, "app.js"), None).unwrap();
    assert!(inst.rollback().is_ok());
    assert!(inst.current().unwrap().unwrap().opened.manifest.sealed());

    // Removing the app and adding it again is a new choice by the person.
    inst.remove().unwrap();
    let again = Installer::open(&t.path("apps"), "dairy").unwrap();
    again
        .install_carried(&made(5, "index.html"), Some(pin_of(&k)))
        .unwrap();
}
