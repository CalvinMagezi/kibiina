//! Updating the app through the engine (ADR-0057): a release from the circle or
//! from a file, checked against the publisher, kept, handed over to install,
//! and put aside when it does not work. Real files, throwaway keys.

use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use kibiina_crypto::OsEntropy;
use kibiina_crypto::recovery::TEST_ONLY_WEAK;
use kibiina_engine::contract;
use kibiina_engine::json::Json;
use kibiina_engine::serve::{Options, serve};
use kibiina_node::Profile;
use kibiina_node::app::{Carried, KeyChange, PackInput, ReleaseKey, SpareKey, pack};

struct Pipe(Receiver<Vec<u8>>, Vec<u8>);

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.1.is_empty() {
            self.1 = self.0.recv().unwrap_or_default();
        }
        let n = self.1.len().min(buf.len());
        buf[..n].copy_from_slice(&self.1[..n]);
        self.1.drain(..n);
        Ok(n)
    }
}

struct Sink(Sender<String>, Vec<u8>);

impl Write for Sink {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.1.extend_from_slice(data);
        while let Some(at) = self.1.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.1.drain(..=at).collect();
            let _ = self
                .0
                .send(String::from_utf8_lossy(&line[..at]).into_owned());
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Engine {
    to: Option<Sender<Vec<u8>>>,
    from: Receiver<String>,
    thread: Option<JoinHandle<()>>,
    next: i64,
    raised: Vec<String>,
}

impl Engine {
    /// Start it and say hello as the Android app at `build`.
    fn start(home: &Path, pin: Option<[u8; 32]>, build: u64) -> Self {
        let mut options = Options::new(home, "0.0.0-test");
        options.argon_for_tests = Some(TEST_ONLY_WEAK);
        options.update_pin_for_tests = pin;
        let (to, input) = channel();
        let (output, from) = channel();
        let thread = std::thread::spawn(move || {
            serve(
                options,
                BufReader::new(Pipe(input, Vec::new())),
                Sink(output, Vec::new()),
            )
            .unwrap();
        });
        let mut e = Self {
            to: Some(to),
            from,
            thread: Some(thread),
            next: 0,
            raised: Vec::new(),
        };
        e.ok(
            "engine.hello",
            &format!(r#"{{"protocol":1,"app_build":{build},"app_kind":"android"}}"#),
        );
        e
    }

    fn ask(&mut self, cmd: &str, params: &str) -> Result<Json, String> {
        self.next += 1;
        let id = self.next;
        let line = format!(r#"{{"v":1,"id":{id},"cmd":"{cmd}","params":{params}}}"#);
        self.to
            .as_ref()
            .unwrap()
            .send(format!("{line}\n").into_bytes())
            .unwrap();
        loop {
            let text = self
                .from
                .recv_timeout(Duration::from_secs(60))
                .expect("the engine said nothing");
            let v = Json::parse(&text).unwrap();
            if let Some(name) = v.get("event").and_then(Json::as_str) {
                let params = v.get("params").unwrap();
                contract::check(contract::event(name).unwrap().params, params, true)
                    .unwrap_or_else(|p| panic!("{name}: bad {p}: {text}"));
                if name == "attention.raised" {
                    let code = params.get("code").and_then(Json::as_str).unwrap();
                    self.raised.push(code.to_string());
                }
                continue;
            }
            if v.get("re").and_then(Json::as_int) != Some(id) {
                continue;
            }
            if v.get("ok").and_then(Json::as_bool) == Some(true) {
                let result = v.get("result").unwrap().clone();
                contract::check(contract::command(cmd).unwrap().result, &result, true)
                    .unwrap_or_else(|p| panic!("{cmd}: bad {p}: {text}"));
                return Ok(result);
            }
            let code = v
                .get("error")
                .and_then(|e| e.get("code"))
                .and_then(Json::as_str)
                .unwrap();
            assert!(contract::error_code(code).is_some(), "{text}");
            return Err(code.to_string());
        }
    }

    fn ok(&mut self, cmd: &str, params: &str) -> Json {
        self.ask(cmd, params)
            .unwrap_or_else(|e| panic!("{cmd}: {e}"))
    }

    fn state(&mut self) -> Json {
        self.ok("update.status", "{}")
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.to = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn str_of<'a>(v: &'a Json, key: &str) -> &'a str {
    v.get(key).and_then(Json::as_str).unwrap_or_default()
}

fn num(v: &Json, key: &str) -> Option<i64> {
    v.get(key).and_then(Json::as_int)
}

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("kibiina-up-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn key(seed: u8) -> ReleaseKey {
    ReleaseKey::new(
        [seed; 32],
        SpareKey::from_seed([seed + 100; 32]).keys_hash(),
        Vec::new(),
    )
}

fn apk(version: u64) -> Vec<u8> {
    (0..40_000u64)
        .map(|i| ((i * 31 + version) % 251) as u8)
        .collect()
}

fn build(key: &ReleaseKey, app: &str, version: u64) -> Carried {
    pack(
        key,
        &PackInput {
            app,
            version,
            created_ms: 1_800_000_000_000 + version,
            prev: None,
            entry: "kibiina.apk",
            allow_secrets: &[],
        },
        vec![("kibiina.apk".to_string(), apk(version))],
        &OsEntropy,
    )
    .unwrap()
}

fn file(dir: &Tmp, name: &str, c: &Carried) -> String {
    let at = dir.0.join(name);
    std::fs::write(&at, c.encode()).unwrap();
    at.to_string_lossy().replace('\\', "/")
}

/// Put a release into the circle, as another device's sync would have.
fn put(home: &Path, c: &Carried) {
    let mut p = Profile::open(home, "this device").unwrap();
    p.app_put(c).unwrap();
}

#[test]
fn a_build_with_no_publisher_says_it_cannot_update() {
    if kibiina_engine::update::built_in_pin().is_some() {
        return; // once the owner's key is in the file, every build has one
    }
    let dir = Tmp::new("off");
    let mut e = Engine::start(&dir.0.join("home"), None, 10);
    let s = e.state();
    assert_eq!((str_of(&s, "state"), num(&s, "build")), ("off", Some(10)));
    assert_eq!(
        e.ask("update.download", r#"{"agreed_bytes":1}"#),
        Err("update.off".into())
    );
    assert_eq!(e.ask("update.prepare", "{}"), Err("update.off".into()));
}

#[test]
fn from_the_circle_to_the_installer_and_back() {
    let dir = Tmp::new("circle");
    let home = dir.0.join("home");
    let k = key(1);
    let pin = Some(k.identity().fingerprint());
    let mut e = Engine::start(&home, pin, 10);
    assert_eq!(str_of(&e.state(), "state"), "none");
    e.ok(
        "circle.create",
        r#"{"device_name":"Example phone","circle_name":"Example farm"}"#,
    );
    assert_eq!(str_of(&e.state(), "state"), "none");

    // Someone else's build and an older one change nothing.
    put(&home, &build(&key(2), "kibiina-android", 50));
    put(&home, &build(&k, "kibiina-android", 9));
    assert_eq!(str_of(&e.state(), "state"), "none");

    put(&home, &build(&k, "kibiina-android", 12));
    let s = e.state();
    assert_eq!(str_of(&s, "state"), "found");
    assert_eq!(
        (num(&s, "version"), num(&s, "bytes")),
        (Some(12), Some(40_000))
    );
    let status = e.ok("circle.status", "{}");
    let Some(Json::Arr(reasons)) = status.get("reasons") else {
        panic!("{status}");
    };
    assert!(reasons.iter().any(|r| r.as_str() == Some("update_ready")));

    // Nothing is fetched above what the person agreed to.
    assert_eq!(
        e.ask("update.download", r#"{"agreed_bytes":100}"#),
        Err("confirm.needed".into())
    );
    assert_eq!(e.ask("update.prepare", "{}"), Err("update.none".into()));
    let got = e.ok("update.download", r#"{"agreed_bytes":40000}"#);
    assert_eq!(num(&got, "version"), Some(12));
    assert_eq!(str_of(&e.state(), "state"), "ready");

    let out = e.ok("update.prepare", "{}");
    let folder = PathBuf::from(str_of(&out, "folder"));
    assert_eq!(str_of(&out, "file"), "kibiina.apk");
    assert_eq!(std::fs::read(folder.join("kibiina.apk")).unwrap(), apk(12));

    // It did not work: not offered again, but the next one is.
    e.ok("update.failed", r#"{"version":12}"#);
    let s = e.state();
    assert_eq!(
        (str_of(&s, "state"), num(&s, "failed_version")),
        ("none", Some(12))
    );
    assert!(e.raised.iter().any(|c| c == "update_rolled_back"));
    assert!(!folder.exists());
    put(&home, &build(&k, "kibiina-android", 13));
    assert_eq!(num(&e.state(), "version"), Some(13));
    e.ok("update.download", r#"{"agreed_bytes":40000}"#);
    drop(e);

    // The app installed it and started again as build 13.
    let mut e = Engine::start(&home, pin, 13);
    let s = e.state();
    assert_eq!(str_of(&s, "state"), "none");
    assert_eq!(num(&s, "failed_version"), None);
}

#[test]
fn a_file_from_any_road_is_checked_the_same_way() {
    let dir = Tmp::new("file");
    let home = dir.0.join("home");
    let k = key(3);
    let pin = Some(k.identity().fingerprint());
    let mut e = Engine::start(&home, pin, 20);
    let open = |e: &mut Engine, path: &str, pass_on: bool| {
        e.ask(
            "update.open",
            &format!(r#"{{"path":"{path}","pass_on":{pass_on}}}"#),
        )
    };

    let other = file(&dir, "other.kibapp", &build(&key(4), "kibiina-android", 30));
    assert_eq!(open(&mut e, &other, false), Err("update.untrusted".into()));
    let not_ours = file(&dir, "dairy.kibapp", &build(&k, "dairy", 30));
    assert_eq!(
        open(&mut e, &not_ours, false),
        Err("update.untrusted".into())
    );
    let old = file(&dir, "old.kibapp", &build(&k, "kibiina-android", 20));
    assert_eq!(open(&mut e, &old, false), Err("update.old".into()));
    let good = build(&k, "kibiina-android", 21);
    let mut changed = good.clone();
    changed.files[0][5] ^= 1;
    let changed = file(&dir, "changed.kibapp", &changed);
    assert_eq!(open(&mut e, &changed, false), Err("update.damaged".into()));
    std::fs::write(dir.0.join("junk.kibapp"), b"not an update").unwrap();
    let junk = dir
        .0
        .join("junk.kibapp")
        .to_string_lossy()
        .replace('\\', "/");
    assert_eq!(open(&mut e, &junk, false), Err("update.damaged".into()));
    assert_eq!(str_of(&e.state(), "state"), "none");

    // No circle is needed to update this device, but one is to pass it on.
    let good = file(&dir, "good.kibapp", &good);
    assert_eq!(open(&mut e, &good, true), Err("circle.none".into()));
    let got = open(&mut e, &good, false).unwrap();
    assert_eq!(
        got.get("for_this_device").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(str_of(&e.state(), "state"), "ready");
    open(&mut e, &good, false).expect("the same file again is fine");

    // A build for another kind of device is passed on, not installed.
    e.ok(
        "circle.create",
        r#"{"device_name":"Example phone","circle_name":"Example farm"}"#,
    );
    let mac = file(&dir, "mac.kibapp", &build(&k, "kibiina-macos-intel", 21));
    let got = open(&mut e, &mac, true).unwrap();
    assert_eq!(
        got.get("for_this_device").and_then(Json::as_bool),
        Some(false)
    );
    assert_eq!(got.get("passed_on").and_then(Json::as_bool), Some(true));
    let p = Profile::open(&home, "this device").unwrap();
    assert_eq!(p.app_offers().unwrap().0.len(), 1);
}

/// What the publisher does when keys change: the spare signs and becomes the
/// working key.
fn moved_on(seed: u8, last_good: u64) -> (KeyChange, ReleaseKey) {
    let spare = SpareKey::from_seed([seed + 100; 32]);
    let next = SpareKey::from_seed([seed + 101; 32]).keys_hash();
    let change = KeyChange::sign(
        &spare,
        key(seed).identity().keys_hash(),
        next,
        &[("kibiina-android".to_string(), last_good)],
        &OsEntropy,
    )
    .unwrap();
    let new = ReleaseKey::from_spare(&spare, next, vec![change.clone()]);
    (change, new)
}

fn open_file(e: &mut Engine, path: &str) -> Result<Json, String> {
    e.ask(
        "update.open",
        &format!(r#"{{"path":"{path}","pass_on":false}}"#),
    )
}

#[test]
fn a_replaced_key_is_refused_when_the_circle_knows_of_the_change() {
    let dir = Tmp::new("replaced-circle");
    let home = dir.0.join("home");
    let k = key(5);
    let pin = Some(k.identity().fingerprint());
    let mut e = Engine::start(&home, pin, 20);
    e.ok(
        "circle.create",
        r#"{"device_name":"Example phone","circle_name":"Example farm"}"#,
    );
    let (change, _) = moved_on(5, 25);
    Profile::open(&home, "this device")
        .unwrap()
        .app_put_change(&change)
        .unwrap();
    // Signed with the old key, which may be in a thief's hands now.
    let stolen = file(&dir, "stolen.kibapp", &build(&k, "kibiina-android", 40));
    assert_eq!(open_file(&mut e, &stolen), Err("update.untrusted".into()));
    assert_eq!(str_of(&e.state(), "state"), "none");
}

#[test]
fn a_change_of_key_seen_once_is_remembered_before_the_first_install() {
    let dir = Tmp::new("replaced-file");
    let k = key(6);
    let pin = Some(k.identity().fingerprint());
    let mut e = Engine::start(&dir.0.join("home"), pin, 20);
    let (_, new) = moved_on(6, 15);
    // Not newer than what runs, so nothing is installed, but the change in it
    // is still heard.
    let old = file(&dir, "new-key.kibapp", &build(&new, "kibiina-android", 20));
    assert_eq!(open_file(&mut e, &old), Err("update.old".into()));
    let stolen = file(&dir, "stolen.kibapp", &build(&k, "kibiina-android", 40));
    assert_eq!(open_file(&mut e, &stolen), Err("update.untrusted".into()));
    let good = file(&dir, "good.kibapp", &build(&new, "kibiina-android", 41));
    assert!(open_file(&mut e, &good).is_ok());
}
