//! App updates that fail safely (ADR-0048): a version that does not start is
//! put aside (G-233), one page load holds one version (G-235, G-243), a skipped
//! release is said (G-244), old versions go (G-247), junk cannot fill the
//! screen (G-238), secrets are not packed (G-240). Real files, real SQLite,
//! real sockets on loopback. Keys are throwaway.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_core::hex;
use kibiina_core::role::Role;
use kibiina_crypto::OsEntropy;
use kibiina_node::Profile;
use kibiina_node::app::serve::{Server, choose_port, remember_port, remembered_port};
use kibiina_node::app::{
    Carried, Installer, Opening, Outcome, PackInput, Refusal, ReleaseKey, SpareKey, find_secrets,
    pack,
};
use kibiina_sync::{BlindStore, DirBlindStore, StoreError};

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-safe-{}-{}-{name}",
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

const PROMISE: &str = "<script src=/kibiina-start.js data-confirms-start></script>";
/// Far enough apart to count as two openings.
const APART: u64 = 60_000;

fn key(seed: u8) -> ReleaseKey {
    ReleaseKey::new(
        [seed; 32],
        SpareKey::from_seed([seed + 100; 32]).keys_hash(),
        Vec::new(),
    )
}

fn pin(k: &ReleaseKey) -> [u8; 32] {
    k.identity().fingerprint()
}

fn try_pack(
    k: &ReleaseKey,
    version: u64,
    prev: Option<[u8; 32]>,
    files: &[(&str, &str)],
    allow: &[String],
) -> Result<Carried, kibiina_core::Error> {
    pack(
        k,
        &PackInput {
            app: "dairy",
            version,
            created_ms: version,
            prev,
            entry: "index.html",
            allow_secrets: allow,
        },
        files
            .iter()
            .map(|(p, b)| (p.to_string(), b.as_bytes().to_vec()))
            .collect(),
        &OsEntropy,
    )
}

/// Version `v` of a small app whose first page is `page` and the marker if it
/// `promises` to say it started.
fn app(k: &ReleaseKey, v: u64, promises: bool, prev: Option<[u8; 32]>) -> Carried {
    let page = format!("<!doctype html>v{v}{}", if promises { PROMISE } else { "" });
    let js = format!("script {v}");
    try_pack(k, v, prev, &[("index.html", &page), ("app.js", &js)], &[]).unwrap()
}

fn id(c: &Carried) -> [u8; 32] {
    c.release.open().unwrap().unwrap().id
}

fn running(i: &Installer) -> u64 {
    i.current().unwrap().unwrap().opened.manifest.version
}

fn installed(t: &Tmp, k: &ReleaseKey) -> Installer {
    let inst = Installer::open(&t.path("apps"), "dairy").unwrap();
    inst.install_carried(&app(k, 1, true, None), Some(pin(k)))
        .unwrap();
    inst
}

// --- G-233: a version that does not start ----------------------------------

#[test]
fn a_version_that_never_says_it_started_is_put_aside_and_the_one_before_runs() {
    let t = Tmp::new("back");
    let k = key(1);
    let inst = installed(&t, &k);
    // The first version has nothing to go back to: it is never watched.
    assert_eq!(inst.note_opening(0).unwrap(), Opening::NotWatched);
    let v2 = app(&k, 2, true, None);
    inst.install_carried(&v2, None).unwrap();

    assert_eq!(inst.note_opening(APART).unwrap(), Opening::Watched);
    // A quick finger on reload does not use up the second try.
    for extra in 1..5 {
        assert_eq!(inst.note_opening(APART + extra).unwrap(), Opening::Watched);
    }
    assert_eq!(inst.note_opening(2 * APART).unwrap(), Opening::Watched);
    assert_eq!(running(&inst), 2);
    assert_eq!(inst.note_opening(3 * APART).unwrap(), Opening::WentBack);
    assert_eq!(running(&inst), 1);
    assert_eq!(inst.failed_to_start().unwrap(), Some(2));
    // The same release does not come back, and a newer one is taken.
    assert_eq!(
        inst.install_carried(&v2, None).unwrap_err(),
        Refusal::WentBackFrom { version: 2 }
    );
    inst.install_carried(&app(&k, 3, true, None), None).unwrap();
    assert_eq!(running(&inst), 3);
    assert_eq!(inst.failed_to_start().unwrap(), None);
    // And going back from 3 lands on 1, not on the broken 2.
    assert_eq!(inst.rollback().unwrap().version, 1);
}

#[test]
fn a_version_that_says_it_started_stays() {
    let t = Tmp::new("stays");
    let k = key(2);
    let inst = installed(&t, &k);
    let v2 = app(&k, 2, true, None);
    inst.install_carried(&v2, None).unwrap();
    inst.note_opening(APART).unwrap();
    // A word about another release says nothing about this one.
    assert!(!inst.note_started(id(&app(&k, 9, true, None))).unwrap());
    assert!(inst.note_started(id(&v2)).unwrap());
    for n in 2..10 {
        assert_eq!(inst.note_opening(n * APART).unwrap(), Opening::NotWatched);
    }
    assert_eq!(running(&inst), 2);
}

#[test]
fn a_late_word_brings_back_a_slow_version() {
    let t = Tmp::new("late");
    let k = key(3);
    let inst = installed(&t, &k);
    let v2 = app(&k, 2, true, None);
    inst.install_carried(&v2, None).unwrap();
    for n in 1..=3 {
        inst.note_opening(n * APART).unwrap();
    }
    assert_eq!(running(&inst), 1);
    assert!(inst.note_started(id(&v2)).unwrap());
    assert_eq!(running(&inst), 2);
    assert_eq!(inst.failed_to_start().unwrap(), None);
}

#[test]
fn a_page_too_broken_to_promise_is_still_watched_after_one_that_did() {
    let t = Tmp::new("broken");
    let k = key(4);
    let inst = installed(&t, &k);
    inst.install_carried(&app(&k, 2, false, None), None)
        .unwrap();
    for n in 1..=3 {
        inst.note_opening(n * APART).unwrap();
    }
    assert_eq!(running(&inst), 1);
}

#[test]
fn an_app_that_never_promised_is_left_alone() {
    let t = Tmp::new("plain");
    let k = key(5);
    let inst = Installer::open(&t.path("apps"), "dairy").unwrap();
    inst.install_carried(&app(&k, 1, false, None), Some(pin(&k)))
        .unwrap();
    inst.install_carried(&app(&k, 2, false, None), None)
        .unwrap();
    for n in 1..10 {
        assert_eq!(inst.note_opening(n * APART).unwrap(), Opening::NotWatched);
    }
    assert_eq!(running(&inst), 2);
}

#[test]
fn updates_nobody_opened_do_not_throw_away_the_version_that_works() {
    let t = Tmp::new("proven");
    let k = key(6);
    let inst = installed(&t, &k);
    let v2 = app(&k, 2, true, None);
    inst.install_carried(&v2, None).unwrap();
    assert!(inst.note_started(id(&v2)).unwrap());
    // Two updates arrive while the app is never opened.
    inst.install_carried(&app(&k, 3, true, None), None).unwrap();
    inst.install_carried(&app(&k, 4, true, None), None).unwrap();
    assert_eq!(inst.previous().unwrap().unwrap().opened.manifest.version, 2);
    for n in 1..=3 {
        inst.note_opening(n * APART).unwrap();
    }
    assert_eq!(running(&inst), 2);
}

// --- G-244 and G-247 ---------------------------------------------------------

#[test]
fn a_release_that_never_arrived_is_said() {
    let t = Tmp::new("missed");
    let k = key(7);
    let inst = installed(&t, &k);
    let v1 = inst.current().unwrap().unwrap().opened.id;
    let v2 = app(&k, 2, true, Some(v1));
    assert!(!inst.install_carried(&v2, None).unwrap().missed);
    let v3 = app(&k, 3, true, Some(id(&v2)));
    let v4 = app(&k, 4, true, Some(id(&v3)));
    assert!(inst.install_carried(&v4, None).unwrap().missed);
    // Going back is not missing: the next release follows the one put aside.
    inst.rollback().unwrap();
    let v5 = app(&k, 5, true, Some(id(&v4)));
    assert!(!inst.install_carried(&v5, None).unwrap().missed);
}

#[test]
fn old_versions_are_removed_by_the_update_itself() {
    let t = Tmp::new("clean");
    let k = key(8);
    let inst = installed(&t, &k);
    for v in 2..=5 {
        inst.install_carried(&app(&k, v, true, None), None).unwrap();
        inst.note_started(inst.current().unwrap().unwrap().opened.id)
            .unwrap();
    }
    let count = |sub: &str| {
        std::fs::read_dir(t.path("apps").join("dairy").join(sub))
            .unwrap()
            .count()
    };
    assert_eq!(count("releases"), 2);
    assert_eq!(count("objects"), 4, "two files for each of two versions");
    assert_eq!(inst.rollback().unwrap().version, 4);
}

// --- what the server says and takes -----------------------------------------

struct Answer {
    code: u16,
    head: String,
    body: String,
}

fn ask(addr: SocketAddr, method: &str, path: &str, extra: &str) -> Answer {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    write!(s, "{method} {path} HTTP/1.1\r\nHost: {addr}\r\n{extra}\r\n").unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    let out = String::from_utf8_lossy(&out).into_owned();
    let (head, body) = out.split_once("\r\n\r\n").unwrap();
    Answer {
        code: head.split(' ').nth(1).unwrap().parse().unwrap(),
        head: head.to_string(),
        body: body.to_string(),
    }
}

/// The next opening counts, as if the last one was long ago.
fn age_trial(t: &Tmp) {
    let at = t.path("apps").join("dairy").join("trial");
    let Ok(text) = std::fs::read_to_string(&at) else {
        return;
    };
    let aged: String = text
        .lines()
        .map(|l| match l.starts_with("last ") {
            true => "last 1\n".to_string(),
            false => format!("{l}\n"),
        })
        .collect();
    std::fs::write(&at, aged).unwrap();
}

fn serve(t: &Tmp) -> (Server, SocketAddr) {
    let srv = Server::start(t.path("apps"), "dairy", 0).unwrap();
    let addr = srv.addr();
    (srv, addr)
}

fn word(release: &str) -> String {
    format!("X-Kibiina-Release: {release}\r\nContent-Length: 0\r\n")
}

#[test]
fn openings_through_the_server_count_and_the_third_one_shows_the_old_version() {
    let t = Tmp::new("serve");
    let k = key(9);
    let inst = installed(&t, &k);
    inst.install_carried(&app(&k, 2, true, None), None).unwrap();
    let (_srv, a) = serve(&t);
    // Not openings: the worker filling its cache, a fetch from a page, a
    // browser guessing ahead, a HEAD, another file.
    for extra in [
        "X-Kibiina-Precache: 1\r\n",
        "Sec-Fetch-Mode: cors\r\n",
        "Sec-Purpose: prefetch\r\n",
    ] {
        for _ in 0..4 {
            age_trial(&t);
            assert!(ask(a, "GET", "/", extra).body.contains("v2"));
        }
    }
    ask(a, "HEAD", "/", "");
    ask(a, "GET", "/app.js", "");
    assert!(!t.path("apps").join("dairy").join("trial").exists());

    let navigate = "Sec-Fetch-Mode: navigate\r\n";
    for _ in 0..2 {
        age_trial(&t);
        assert!(ask(a, "GET", "/", navigate).body.contains("v2"));
    }
    age_trial(&t);
    let third = ask(a, "GET", "/", navigate);
    assert!(third.body.contains("v1"), "{}", third.body);
    assert!(third.head.contains("X-Kibiina-Version: 1"));
    assert_eq!(ask(a, "GET", "/app.js", "").body, "script 1");
    // The worker of the bad version must not stay in charge.
    assert!(
        ask(a, "GET", "/kibiina-sw.js", "")
            .body
            .contains("const TAKE_OVER = true;")
    );
}

#[test]
fn the_words_of_a_page_are_taken_only_from_this_app() {
    let t = Tmp::new("words");
    let k = key(10);
    let inst = installed(&t, &k);
    let v2 = app(&k, 2, true, None);
    inst.install_carried(&v2, None).unwrap();
    let (_srv, a) = serve(&t);
    let release = hex::encode(&id(&v2));
    // A page from somewhere else: its own origin, or no header of ours (which
    // is all a plain cross-origin form can send).
    let foreign = format!("Origin: http://evil.example\r\n{}", word(&release));
    assert_eq!(ask(a, "POST", "/.kibiina/started", &foreign).code, 403);
    assert_eq!(ask(a, "POST", "/.kibiina/started", "").code, 403);
    assert_eq!(ask(a, "OPTIONS", "/.kibiina/started", "").code, 405);
    assert_eq!(ask(a, "POST", "/index.html", &word(&release)).code, 405);
    assert_eq!(ask(a, "GET", "/.kibiina/started", "").code, 404);
    // An old page speaks for the old release only.
    let old = hex::encode(&[7; 32]);
    assert_eq!(ask(a, "POST", "/.kibiina/started", &word(&old)).code, 409);
    assert_eq!(ask(a, "POST", "/.kibiina/starting", &word(&old)).code, 409);
    // The worker's "opening" counts like an opening.
    for _ in 0..2 {
        age_trial(&t);
        assert_eq!(
            ask(a, "POST", "/.kibiina/starting", &word(&release)).code,
            204
        );
    }
    let ours = format!("Origin: http://{a}\r\n{}", word(&release));
    assert_eq!(ask(a, "POST", "/.kibiina/started", &ours).code, 204);
    for _ in 0..4 {
        age_trial(&t);
        assert!(ask(a, "GET", "/", "").body.contains("v2"));
    }
}

// --- G-235 and G-243: one page load, one version ----------------------------

#[test]
fn the_worker_keeps_one_whole_release_and_a_new_release_makes_a_new_worker() {
    let t = Tmp::new("worker");
    let k = key(11);
    let inst = Installer::open(&t.path("apps"), "dairy").unwrap();
    let v1 = try_pack(
        &k,
        1,
        None,
        &[
            ("index.html", "v1"),
            ("my photo \"a\".txt", "p"),
            ("lib/é.js", "e"),
        ],
        &[],
    )
    .unwrap();
    inst.install_carried(&v1, Some(pin(&k))).unwrap();
    let (_srv, a) = serve(&t);
    let release = hex::encode(&id(&v1));

    let start = ask(a, "GET", "/kibiina-start.js", "");
    assert!(start.head.contains("text/javascript"));
    assert!(start.body.contains(&release) && start.body.contains("kibiinaStarted"));
    let sw = ask(a, "GET", "/kibiina-sw.js", "");
    assert!(sw.head.contains("Cache-Control: no-cache"));
    assert!(sw.head.contains(&format!("X-Kibiina-Release: {release}")));
    assert!(sw.body.contains(
        r#"const FILES = ["index.html","lib/é.js","my photo \"a\".txt","kibiina-start.js"];"#
    ));
    assert!(sw.body.contains("const TAKE_OVER = false;"));
    // Every file says which release it is from, so the worker can tell a
    // switch that happens while it is filling its cache.
    let file = ask(a, "GET", "/app.js", "");
    assert_eq!(file.code, 404);
    // Names a browser writes with %xx are found (G-373).
    assert_eq!(ask(a, "GET", "/my%20photo%20%22a%22.txt", "").body, "p");
    let accent = ask(a, "GET", "/lib/%C3%A9.js", "");
    assert_eq!((accent.code, accent.body.as_str()), (200, "e"));
    assert!(
        accent
            .head
            .contains(&format!("X-Kibiina-Release: {release}"))
    );
    for bad in ["/%2e%2e/state", "/%2", "/%zz", "/%ff", "/..%2fpin"] {
        assert_eq!(ask(a, "GET", bad, "").code, 404, "{bad}");
    }

    inst.install_carried(&app(&k, 2, false, None), None)
        .unwrap();
    let next = ask(a, "GET", "/kibiina-sw.js", "").body;
    assert!(next != sw.body && !next.contains(&release));
}

#[test]
fn a_release_cannot_hold_the_two_files_the_server_makes() {
    let k = key(12);
    for name in ["kibiina-start.js", "kibiina-sw.js"] {
        assert!(try_pack(&k, 1, None, &[("index.html", "x"), (name, "x")], &[]).is_err());
    }
}

// --- G-240: secrets -----------------------------------------------------------

#[test]
fn what_looks_like_a_secret_is_not_packed_unless_the_publisher_says_so() {
    let k = key(13);
    // Put together here so this file holds no key and looks like none.
    let body = "A".repeat(64);
    let pem = format!("-----BEGIN {} KEY-----\n{body}\n", "PRIVATE");
    let in_json = format!(r#"{{"k":"-----BEGIN {} KEY-----\n{body}\n"}}"#, "PRIVATE");
    let publisher = format!("kibiina-app-key/1\n{}\n", "ab".repeat(32));
    let payment = format!("pay('{}{}')", "sk_live_", "x".repeat(24));
    for (name, text) in [
        ("config.env", "x"),
        ("certs/server.PEM", "x"),
        ("id_ed25519", "x"),
        ("service-account-1.json", "{}"),
        ("notes.txt", pem.as_str()),
        ("data.json", in_json.as_str()),
        ("old-key.txt", publisher.as_str()),
        // A locked one too: it can be guessed at by whoever has it.
        ("notes.md", "kibiina-app-key/3\nargon2id 262144 3 1\n"),
        ("pay.js", payment.as_str()),
    ] {
        let files = [("index.html", "x"), (name, text)];
        assert!(try_pack(&k, 1, None, &files, &[]).is_err(), "{name}");
        // Looked at and allowed by name.
        assert!(
            try_pack(&k, 1, None, &files, &[name.to_string()]).is_ok(),
            "{name}"
        );
    }
    // A library that reads keys names the header and holds none.
    let lib = format!("const head = '-----BEGIN {} KEY-----';", "PRIVATE");
    let ordinary = [
        ("index.html".to_string(), lib.into_bytes()),
        ("keys.js".to_string(), b"const apiKey = 'public'".to_vec()),
        ("monkey.png".to_string(), vec![0; 100]),
    ];
    assert!(find_secrets(&ordinary, &[]).is_empty());
}

// --- G-238 and G-374: through a circle ----------------------------------------

fn pair(t: &Tmp, role: Role, kinds: &[String]) -> (Profile, Profile, PathBuf) {
    let folder = t.path("shared");
    let mut a = Profile::open(&t.path("a"), "laptop").unwrap();
    a.init("farm").unwrap();
    a.set_folder(&folder).unwrap();
    a.sync().unwrap();
    let mut b = Profile::open(&t.path("b"), "phone").unwrap();
    let invite = a.invite(&b.join_request_code(), role, kinds).unwrap();
    b.join(&invite, Some(&folder)).unwrap();
    a.sync().unwrap();
    b.sync().unwrap();
    (a, b, folder)
}

#[test]
fn junk_releases_are_counted_in_one_line_each_and_do_not_block_the_real_one() {
    let t = Tmp::new("junk");
    let (mut a, mut b, folder) = pair(&t, Role::Writer, &[]);
    let store = DirBlindStore::new(folder);
    let k = key(14);
    a.app_put(&app(&k, 1, true, None)).unwrap();
    for v in 0..12 {
        b.app_put(&app(&key(99), 50 + v, true, None)).unwrap();
    }
    b.sync().unwrap();
    b.app_send_chunks(&store).unwrap();
    a.sync().unwrap();
    a.app_send_chunks(&store).unwrap();
    let inst = Installer::open(&a.apps_dir(), "dairy").unwrap();
    let r = a.app_update(&inst, Some(&store), Some(pin(&k))).unwrap();
    assert_eq!(r.outcome, Outcome::Updated { from: None, to: 1 });
    assert_eq!(r.passed_over.len(), 1, "{:?}", r.passed_over);
    assert!(
        r.passed_over[0].contains("(12 times)"),
        "{:?}",
        r.passed_over
    );
}

#[test]
fn a_member_limited_to_data_cannot_carry_a_release() {
    let t = Tmp::new("limited");
    let (mut a, mut b, folder) = pair(&t, Role::Contributor, &["farm.note".to_string()]);
    let refused = b.app_put(&app(&key(15), 1, true, None)).is_err();
    b.sync().unwrap();
    a.sync().unwrap();
    assert!(a.app_offers().unwrap().0.is_empty(), "refused: {refused}");
    drop(folder);
}

/// A store that holds the pieces but cannot be read.
struct Down(DirBlindStore);

impl BlindStore for Down {
    fn put_if_absent(&self, name: &str, bytes: &[u8]) -> Result<bool, StoreError> {
        self.0.put_if_absent(name, bytes)
    }
    fn get(&self, _: &str) -> Result<Option<Vec<u8>>, StoreError> {
        Err(StoreError::Io("no route to the hub".to_string()))
    }
    fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.0.list(prefix)
    }
}

#[test]
fn a_store_that_cannot_be_read_is_not_called_a_forged_release() {
    let t = Tmp::new("down");
    let (mut a, mut b, folder) = pair(&t, Role::Writer, &[]);
    let store = DirBlindStore::new(folder.clone());
    let k = key(16);
    a.app_put(&app(&k, 1, true, None)).unwrap();
    a.sync().unwrap();
    a.app_send_chunks(&store).unwrap();
    b.sync().unwrap();
    let inst = Installer::open(&b.apps_dir(), "dairy").unwrap();
    let err = b
        .app_update(
            &inst,
            Some(&Down(DirBlindStore::new(folder))),
            Some(pin(&k)),
        )
        .unwrap_err();
    assert!(matches!(err, Refusal::Road(_)), "{err:?}");
    // The next road finishes the job.
    let r = b.app_update(&inst, Some(&store), Some(pin(&k))).unwrap();
    assert_eq!(r.outcome, Outcome::Updated { from: None, to: 1 });
}

// --- G-375: one port for each app ---------------------------------------------

#[test]
fn two_apps_never_share_a_port() {
    let t = Tmp::new("ports");
    let apps = t.path("apps");
    for app in ["dairy", "coffee", "ledger"] {
        Installer::open(&apps, app).unwrap();
    }
    assert_eq!(choose_port(&apps, "dairy", None).unwrap(), 8787);
    remember_port(&apps, "dairy", 8787).unwrap();
    assert_eq!(choose_port(&apps, "coffee", None).unwrap(), 8788);
    remember_port(&apps, "coffee", 8788).unwrap();
    // It keeps its number, whatever starts first next time.
    assert_eq!(choose_port(&apps, "coffee", None).unwrap(), 8788);
    assert_eq!(choose_port(&apps, "dairy", None).unwrap(), 8787);
    assert_eq!(
        choose_port(&apps, "ledger", Some(8788)).unwrap_err(),
        Refusal::PortTaken(8788, "coffee".to_string())
    );
    assert_eq!(choose_port(&apps, "ledger", Some(9000)).unwrap(), 9000);
    assert_eq!(remembered_port(&apps, "ledger"), None);
    // Port 0 (any free one, for tests) is never remembered.
    remember_port(&apps, "ledger", 0).unwrap();
    assert_eq!(remembered_port(&apps, "ledger"), None);
}
