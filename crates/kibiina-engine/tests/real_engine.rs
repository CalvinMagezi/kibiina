//! The engine itself, driven through its pipe as an app drives it. The same
//! contract that holds the fixtures holds every line it writes.

use std::collections::BTreeSet;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use kibiina_crypto::recovery::TEST_ONLY_WEAK;
use kibiina_engine::contract::{self, ATTENTION, COMMANDS, STEPS};
use kibiina_engine::fake::{self, SCENARIOS};
use kibiina_engine::json::Json;
use kibiina_engine::serve::{Options, serve};
use kibiina_node::Profile;

const WAIT: Duration = Duration::from_secs(60);

struct Pipe {
    rx: Receiver<Vec<u8>>,
    left: Vec<u8>,
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left.is_empty() {
            self.left = self.rx.recv().unwrap_or_default();
        }
        let n = self.left.len().min(buf.len());
        buf[..n].copy_from_slice(&self.left[..n]);
        self.left.drain(..n);
        Ok(n)
    }
}

struct Sink {
    tx: Sender<String>,
    buf: Vec<u8>,
}

impl Write for Sink {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(data);
        while let Some(at) = self.buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=at).collect();
            let _ = self
                .tx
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
    /// Every event seen so far.
    events: Vec<(String, Json)>,
}

impl Engine {
    fn start(home: &Path) -> Self {
        Self::with(options(home))
    }

    /// A command whose reply may arrive among events of one still running.
    fn ok_between(&mut self, cmd: &str, params: &str) -> Json {
        let id = self.send(cmd, params);
        loop {
            let v = self.line();
            if let Some(name) = v.get("event").and_then(Json::as_str) {
                let params = v.get("params").cloned().unwrap();
                self.events.push((name.to_string(), params));
                continue;
            }
            if v.get("re").and_then(Json::as_int) == Some(id) {
                return v
                    .get("result")
                    .cloned()
                    .unwrap_or_else(|| panic!("{cmd}: {v}"));
            }
        }
    }

    fn with(options: Options) -> Self {
        let (to, input) = channel();
        let (output, from) = channel();
        let thread = std::thread::spawn(move || {
            serve(
                options,
                BufReader::new(Pipe {
                    rx: input,
                    left: Vec::new(),
                }),
                Sink {
                    tx: output,
                    buf: Vec::new(),
                },
            )
            .unwrap();
        });
        let mut e = Self {
            to: Some(to),
            from,
            thread: Some(thread),
            next: 100,
            events: Vec::new(),
        };
        let ready = e.line();
        assert_eq!(str_of(&ready, "event"), "engine.ready");
        e
    }

    fn write(&mut self, line: &str) {
        self.to
            .as_ref()
            .unwrap()
            .send(format!("{line}\n").into_bytes())
            .unwrap();
    }

    /// The next line, checked against the contract.
    fn line(&mut self) -> Json {
        let text = self
            .from
            .recv_timeout(WAIT)
            .expect("the engine said nothing");
        let v = Json::parse(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
        assert_eq!(v.get("v").and_then(Json::as_int), Some(1), "{text}");
        if let Some(name) = v.get("event").and_then(Json::as_str) {
            let event = contract::event(name).unwrap_or_else(|| panic!("no event {name}"));
            let params = v.get("params").unwrap();
            contract::check(event.params, params, true)
                .unwrap_or_else(|p| panic!("{name}: bad {p}: {text}"));
            if name == "progress" {
                assert!(STEPS.contains(&str_of(params, "step")), "{text}");
            }
            if name.starts_with("attention.") {
                assert!(ATTENTION.contains(&str_of(params, "code")), "{text}");
            }
        }
        v
    }

    fn send(&mut self, cmd: &str, params: &str) -> i64 {
        self.next += 1;
        let id = self.next;
        self.write(&format!(
            r#"{{"v":1,"id":{id},"cmd":"{cmd}","params":{params}}}"#
        ));
        id
    }

    /// Read until the reply to `id`, keeping the events on the way.
    fn reply(&mut self, id: i64, cmd: &str) -> Result<Json, Json> {
        loop {
            let v = self.line();
            if let Some(name) = v.get("event").and_then(Json::as_str) {
                let params = v.get("params").cloned().unwrap();
                if let Some(for_id) = params.get("for").and_then(Json::as_int) {
                    assert_eq!(for_id, id, "{v}");
                    assert!(
                        contract::command(cmd).unwrap().events.contains(&name),
                        "{cmd} does not list {name}"
                    );
                }
                self.events.push((name.to_string(), params));
                continue;
            }
            assert_eq!(v.get("re").and_then(Json::as_int), Some(id), "{v}");
            if v.get("ok").and_then(Json::as_bool) == Some(true) {
                let result = v.get("result").unwrap();
                let command = contract::command(cmd).unwrap();
                contract::check(command.result, result, true)
                    .unwrap_or_else(|p| panic!("{cmd}: bad {p}: {v}"));
                return Ok(result.clone());
            }
            let error = v.get("error").unwrap();
            let known = contract::error_code(str_of(error, "code"))
                .unwrap_or_else(|| panic!("unknown code: {v}"));
            let Some(Json::Obj(params)) = error.get("params") else {
                panic!("{v}");
            };
            let names: Vec<&str> = params.iter().map(|(k, _)| k.as_str()).collect();
            assert_eq!(names, known.params, "{v}");
            return Err(error.clone());
        }
    }

    fn ask(&mut self, cmd: &str, params: &str) -> Result<Json, Json> {
        let id = self.send(cmd, params);
        self.reply(id, cmd)
    }

    fn ok(&mut self, cmd: &str, params: &str) -> Json {
        self.ask(cmd, params)
            .unwrap_or_else(|e| panic!("{cmd}: {e}"))
    }

    fn code(&mut self, cmd: &str, params: &str) -> String {
        let e = self.ask(cmd, params).expect_err(&format!("{cmd} worked"));
        str_of(&e, "code").to_string()
    }

    fn saw(&self, event: &str) -> bool {
        self.events.iter().any(|(n, _)| n == event)
    }

    fn stop(mut self) {
        let id = self.send("engine.shutdown", "{}");
        self.reply(id, "engine.shutdown").unwrap();
        self.to = None;
        self.thread.take().unwrap().join().unwrap();
    }
}

#[path = "support/pairing.rs"]
mod pairing;

fn options(home: &Path) -> Options {
    let mut options = Options::new(home, "0.0.0-test");
    options.argon_for_tests = Some(TEST_ONLY_WEAK);
    // Any free port, on this machine only.
    options.keeper_listen_for_tests = Some("127.0.0.1:0".into());
    options.pair_listen_for_tests = Some(([127, 0, 0, 1], 0).into());
    options
}

fn str_of<'a>(v: &'a Json, key: &str) -> &'a str {
    v.get(key).and_then(Json::as_str).unwrap_or_default()
}

fn int_of(v: &Json, key: &str) -> i64 {
    v.get(key).and_then(Json::as_int).unwrap_or(-1)
}

fn list<'a>(v: &'a Json, key: &str) -> &'a [Json] {
    match v.get(key) {
        Some(Json::Arr(a)) => a,
        _ => panic!("no list {key}: {v}"),
    }
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kibiina-engine-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Give a home a shared folder, as `kibiina sync --folder` does.
fn set_folder(home: &Path, folder: &Path) {
    // A key is given only for a home that is sealed: given to a plain one,
    // opening would seal it.
    let key = kibiina_node::keyseal::is_sealed(home).then_some([0x11; 32]);
    let mut p = Profile::open_with(home, "this device", key.as_ref()).unwrap();
    p.set_folder(folder).unwrap();
}

fn q(path: &Path) -> String {
    Json::str(path.to_string_lossy().into_owned()).to_string()
}

const KEY: &str =
    r#"{"wrap_key":"1111111111111111111111111111111111111111111111111111111111111111"}"#;

/// Make a circle on a fresh home.
fn found(e: &mut Engine) -> Vec<String> {
    let made = e.ok(
        "circle.create",
        r#"{"device_name":"Record keeper phone","circle_name":"Example farm"}"#,
    );
    list(&made, "words")
        .iter()
        .map(|w| w.as_str().unwrap().to_string())
        .collect()
}

/// Let a second device in by the long code road.
fn join(a: &mut Engine, b: &mut Engine, role: &str) -> String {
    let asked = b.ok("join.request_code", r#"{"device_name":"Manager phone"}"#);
    let code = Json::str(str_of(&asked, "join_code")).to_string();
    let seen = a.ok("invite.check_code", &format!(r#"{{"join_code":{code}}}"#));
    assert_eq!(
        str_of(&seen, "check_number"),
        str_of(&asked, "check_number")
    );
    assert_eq!(str_of(&seen, "device_name"), "Manager phone");
    assert_eq!(
        a.code(
            "invite.with_code",
            &format!(r#"{{"join_code":{code},"role":"{role}","check_number":"000 000"}}"#)
        ),
        "code.wrong_number"
    );
    let number = str_of(&seen, "check_number");
    let got = a.ok(
        "invite.with_code",
        &format!(r#"{{"join_code":{code},"role":"{role}","check_number":"{number}"}}"#),
    );
    let invite = Json::str(str_of(&got, "invite_code")).to_string();
    let joined = b.ok(
        "join.with_invite",
        &format!(r#"{{"invite_code":{invite}}}"#),
    );
    assert_eq!(str_of(&joined, "circle_name"), "Example farm");
    str_of(&got, "device_id").to_string()
}

#[test]
fn one_circle_from_start_to_a_second_device_and_back() {
    let dir = scratch("story");
    let (ha, hb, shared) = (dir.join("a"), dir.join("b"), dir.join("shared"));
    std::fs::create_dir_all(&shared).unwrap();
    let mut a = Engine::start(&ha);

    let hello = a.ok("engine.hello", r#"{"protocol":1}"#);
    assert_eq!(hello.get("has_circle"), Some(&Json::Bool(false)));
    assert_eq!(a.code("records.list", "{}"), "circle.none");
    let status = a.ok("circle.status", "{}");
    assert_eq!(status.get("has_circle"), Some(&Json::Bool(false)));
    assert_eq!(
        a.code(
            "circle.create",
            r#"{"device_name":"this device","circle_name":"x"}"#
        ),
        "name.bad"
    );
    a.ok("engine.unlock", KEY);
    let words = found(&mut a);
    assert_eq!(words.len(), 8);
    assert!(kibiina_node::keyseal::is_sealed(&ha), "the key is sealed");
    assert_eq!(
        a.code("circle.create", r#"{"device_name":"x","circle_name":"y"}"#),
        "circle.exists"
    );

    a.ok(
        "records.add",
        r#"{"text":"Morning milk: 24 litres","kind":"farm.note"}"#,
    );
    a.ok("records.add", r#"{"text":"Cow 4 seen by the vet"}"#);
    assert!(a.saw("records.changed"));
    let page = a.ok("records.list", r#"{"limit":1}"#);
    assert_eq!(int_of(&page, "total"), 2);
    let first = list(&page, "records")[0].clone();
    assert_eq!(str_of(&first, "text"), "Cow 4 seen by the vet");
    assert_eq!(str_of(&first, "author_name"), "Record keeper phone");
    let next = str_of(&page, "next").to_string();
    let rest = a.ok("records.list", &format!(r#"{{"before":"{next}"}}"#));
    assert_eq!(list(&rest, "records").len(), 1);
    assert!(rest.get("next").is_none());
    let found_milk = a.ok("records.list", r#"{"query":"MILK"}"#);
    assert_eq!(int_of(&found_milk, "total"), 1);

    let status = a.ok("circle.status", "{}");
    assert_eq!(status.get("safe"), Some(&Json::Bool(false)), "{status}");
    assert_eq!(int_of(&status, "unsent"), 2, "nothing has left this device");
    assert_eq!(str_of(&status, "role"), "admin");
    a.ok("words.confirmed", "{}");
    let status = a.ok("circle.status", "{}");
    assert_eq!(status.get("words_checked"), Some(&Json::Bool(true)));

    // A second device, and a shared folder between them.
    let mut b = Engine::start(&hb);
    b.ok("engine.unlock", KEY);
    let bid = join(&mut a, &mut b, "writer");
    set_folder(&ha, &shared);
    set_folder(&hb, &shared);
    // A background round may have moved the records first, so these look at
    // where they are, not at which round took them.
    a.ok("sync.now", "{}");
    assert!(a.saw("sync.done") && a.saw("progress"));
    assert_eq!(int_of(&a.ok("circle.status", "{}"), "unsent"), 0);
    b.ok("sync.now", "{}");
    assert!(b.saw("records.changed"));
    assert_eq!(int_of(&b.ok("records.list", "{}"), "total"), 2);
    // The others read the founder's name, not "creator" (G-842).
    let names = b.ok("devices.list", "{}");
    assert!(
        list(&names, "devices")
            .iter()
            .any(|d| str_of(d, "name") == "Record keeper phone"),
        "{names}"
    );
    b.ok("records.add", r#"{"text":"Bought two bags of maize bran"}"#);
    // Marked as still on this phone until a shared place holds it (G-610).
    let newest_sent = |page: &Json| list(page, "records")[0].get("sent").and_then(Json::as_bool);
    b.ok("sync.now", "{}");
    assert_eq!(newest_sent(&b.ok("records.list", "{}")), Some(true));
    a.ok("sync.now", "{}");
    assert_eq!(int_of(&a.ok("records.list", "{}"), "total"), 3);

    let devices = a.ok("devices.list", "{}");
    assert_eq!(list(&devices, "devices").len(), 2);
    assert_eq!(
        a.code(
            "devices.set_role",
            &format!(r#"{{"device_id":"{}","role":"reader"}}"#, "ab".repeat(32))
        ),
        "device.unknown"
    );
    let me = str_of(&list(&devices, "devices")[0], "device_id").to_string();
    assert_eq!(
        a.code(
            "devices.remove",
            &format!(r#"{{"device_id":"{me}","confirm":true}}"#)
        ),
        "device.self"
    );
    a.ok(
        "devices.set_place",
        &format!(r#"{{"device_id":"{bid}","place":"home"}}"#),
    );
    a.ok(
        "devices.set_role",
        &format!(r#"{{"device_id":"{bid}","role":"reader"}}"#),
    );
    a.ok("sync.now", "{}");
    b.ok("sync.now", "{}");
    // The place the admin named is known on the other device too (G-537).
    let places = b.ok("devices.list", "{}");
    assert!(
        list(&places, "devices")
            .iter()
            .any(|d| d.get("place").and_then(Json::as_str) == Some("home")),
        "{places}"
    );
    assert_eq!(b.code("records.add", r#"{"text":"x"}"#), "role.not_allowed");
    assert_eq!(
        b.code(
            "devices.set_place",
            &format!(r#"{{"device_id":"{me}","place":"   "}}"#)
        ),
        "name.bad"
    );

    // The words rebuild it.
    let typed = words
        .iter()
        .map(|w| format!("\"{w}\""))
        .collect::<Vec<_>>()
        .join(",");
    let tested = a.ok("words.test", &format!(r#"{{"words":[{typed}]}}"#));
    assert_eq!(tested.get("passed"), Some(&Json::Bool(true)), "{tested}");
    assert_eq!(
        a.code("words.test", r#"{"words":["abandon","ability"]}"#),
        "words.wrong"
    );
    let typo =
        r#"{"words":["abandon","ability","cowshed","about","above","absent","absorb","abstract"]}"#;
    assert_eq!(a.code("words.test", typo), "words.unknown");

    // A blank device gets the records from the folder and the words.
    let mut c = Engine::start(&dir.join("c"));
    let restored = c.ok(
        "restore.start",
        &format!(
            r#"{{"words":[{typed}],"source":"folder","path":{},"device_name":"Spare phone"}}"#,
            q(&shared)
        ),
    );
    assert_eq!(int_of(&restored, "records"), 3);
    assert_eq!(
        c.code(
            "restore.start",
            &format!(
                r#"{{"words":[{typed}],"source":"folder","path":{}}}"#,
                q(&shared)
            )
        ),
        "circle.exists"
    );
    c.stop();

    // The reader leaves: it may not remove itself, so it stays listed.
    let left = b.ok("circle.leave", r#"{"confirm":true}"#);
    assert_eq!(left.get("still_listed"), Some(&Json::Bool(true)));
    assert_eq!(
        b.ok("circle.status", "{}").get("has_circle"),
        Some(&Json::Bool(false))
    );

    let removed = a.ok(
        "devices.remove",
        &format!(r#"{{"device_id":"{bid}","confirm":true}}"#),
    );
    assert_eq!(str_of(&removed, "key_change"), "done");
    b.stop();
    a.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Files under `home` that this process still holds, the lock file aside.
#[cfg(target_os = "linux")]
fn held_open(home: &Path) -> Vec<PathBuf> {
    let home = home.canonicalize().unwrap();
    std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .filter_map(|f| std::fs::read_link(f.ok()?.path()).ok())
        .filter(|p| p.starts_with(&home) && !p.ends_with("engine.lock"))
        .collect()
}

#[test]
fn an_admin_who_leaves_is_no_longer_listed() {
    let dir = scratch("leave");
    let (ha, hb, shared) = (dir.join("a"), dir.join("b"), dir.join("shared"));
    std::fs::create_dir_all(&shared).unwrap();
    let (mut a, mut b) = (Engine::start(&ha), Engine::start(&hb));
    found(&mut a);
    let bid = join(&mut a, &mut b, "admin");
    set_folder(&ha, &shared);
    set_folder(&hb, &shared);
    a.ok("sync.now", "{}");
    b.ok("sync.now", "{}");
    let left = b.ok("circle.leave", r#"{"confirm":true}"#);
    assert_eq!(left.get("still_listed"), Some(&Json::Bool(false)));
    // Windows cannot remove an open file, so neither worker may still hold one.
    #[cfg(target_os = "linux")]
    assert_eq!(held_open(&hb), Vec::<PathBuf>::new());
    a.ok("sync.now", "{}");
    let devices = a.ok("devices.list", "{}");
    let gone = list(&devices, "devices")
        .iter()
        .find(|d| str_of(d, "device_id") == bid)
        .unwrap();
    assert_eq!(gone.get("removed"), Some(&Json::Bool(true)), "{gone}");
    // The only admin now has no other device, but the folder holds it all.
    let preview = a.ok("circle.delete_preview", "{}");
    assert_eq!(
        preview.get("last_copy"),
        Some(&Json::Bool(false)),
        "{preview}"
    );
    a.stop();
    b.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn kept_files_travel_and_old_versions_come_back() {
    let dir = scratch("files");
    let (ha, hb, shared) = (dir.join("a"), dir.join("b"), dir.join("shared"));
    let (tree, out) = (dir.join("records"), dir.join("out"));
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::write(tree.join("herd.csv"), "cow,1\n").unwrap();
    let (mut a, mut b) = (Engine::start(&ha), Engine::start(&hb));
    found(&mut a);
    join(&mut a, &mut b, "writer");
    set_folder(&ha, &shared);
    set_folder(&hb, &shared);
    let kept = a.ok("files.keep", &format!(r#"{{"folder":{}}}"#, q(&tree)));
    assert_eq!(int_of(&kept, "files"), 1);
    let files = a.ok("files.list", "{}");
    assert_eq!(str_of(&list(&files, "files")[0], "state"), "not_sent");
    assert_eq!(list(&files, "folders").len(), 1);
    a.ok("sync.now", "{}");
    assert_eq!(
        str_of(&list(&a.ok("files.list", "{}"), "files")[0], "state"),
        "kept"
    );
    std::fs::write(tree.join("herd.csv"), "cow,1\ncow,2\n").unwrap();
    a.ok("files.keep", &format!(r#"{{"folder":{}}}"#, q(&tree)));
    a.ok("sync.now", "{}");
    b.ok("sync.now", "{}");
    let plan = b.ok("files.fetch_plan", &format!(r#"{{"folder":{}}}"#, q(&out)));
    assert_eq!(int_of(&plan, "bytes"), 0, "a folder costs no data: {plan}");
    let fetched = b.ok(
        "files.fetch",
        &format!(r#"{{"folder":{},"agreed_bytes":0}}"#, q(&out)),
    );
    assert_eq!(int_of(&fetched, "files"), 1);
    assert_eq!(
        std::fs::read_to_string(out.join("herd.csv")).unwrap(),
        "cow,1\ncow,2\n"
    );
    let versions = b.ok("files.versions", r#"{"path":"herd.csv"}"#);
    let all = list(&versions, "versions");
    assert_eq!(all.len(), 2);
    let old = str_of(&all[1], "version").to_string();
    let to = dir.join("old.csv");
    b.ok(
        "files.bring_back",
        &format!(r#"{{"path":"herd.csv","version":"{old}","to":{}}}"#, q(&to)),
    );
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "cow,1\n");
    assert_eq!(
        b.code("files.versions", r#"{"path":"none.csv"}"#),
        "file.not_found"
    );
    b.ok("files.tidy", "{}");
    let plan = a.ok("files.sweep_plan", r#"{"keep":1,"days":0}"#);
    let id = str_of(&plan, "plan_id").to_string();
    assert_eq!(
        a.code(
            "files.sweep",
            &format!(r#"{{"plan_id":"{id}","confirm":false}}"#)
        ),
        "confirm.needed"
    );
    a.ok(
        "files.sweep",
        &format!(r#"{{"plan_id":"{id}","confirm":true}}"#),
    );
    a.stop();
    b.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn files_can_be_carried_and_read_without_kibiina() {
    let dir = scratch("carry");
    let (ha, hb) = (dir.join("a"), dir.join("b"));
    let (mut a, mut b) = (Engine::start(&ha), Engine::start(&hb));
    found(&mut a);
    join(&mut a, &mut b, "writer");
    a.ok("records.add", r#"{"text":"Evening milk: 19 litres"}"#);
    let file = dir.join("farm.circle");
    let out = a.ok("transfer.export", &format!(r#"{{"to":{}}}"#, q(&file)));
    assert_eq!(int_of(&out, "records"), 1);
    let got = b.ok("transfer.import", &format!(r#"{{"from":{}}}"#, q(&file)));
    assert_eq!(int_of(&got, "new_records"), 1);
    let again = b.ok("transfer.import", &format!(r#"{{"from":{}}}"#, q(&file)));
    assert_eq!(int_of(&again, "new_records"), 0);
    assert_eq!(
        b.code(
            "transfer.import",
            &format!(r#"{{"from":{}}}"#, q(&dir.join("nothing")))
        ),
        "file.not_found"
    );
    // A folder where a file is wanted is the person's slip, not an engine fault.
    let folder = format!(r#"{{"from":{}}}"#, q(&dir));
    assert_eq!(b.code("transfer.import", &folder), "file.not_found");
    let folder = format!(r#"{{"to":{}}}"#, q(&dir));
    assert_eq!(a.code("transfer.export", &folder), "file.exists");
    let readable = dir.join("readable");
    let r = b.ok(
        "transfer.readable",
        &format!(r#"{{"to":{}}}"#, q(&readable)),
    );
    assert_eq!(int_of(&r, "records"), 1);
    let text = std::fs::read_to_string(readable.join("records.txt")).unwrap();
    assert!(text.contains("Evening milk: 19 litres"), "{text}");
    let checks = a.ok("doctor.run", "{}");
    assert!(
        list(&checks, "checks")
            .iter()
            .any(|c| str_of(c, "code") == "storage" && c.get("ok") == Some(&Json::Bool(true)))
    );
    let report = a.ok("report.build", "{}");
    let text = str_of(&report, "text");
    assert!(
        !text.contains("Example farm") && !text.contains("phone"),
        "{text}"
    );
    a.stop();
    b.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn one_engine_holds_a_home_and_a_sealed_key_stays_locked() {
    let dir = scratch("lock");
    let home = dir.join("a");
    let mut a = Engine::start(&home);
    let mut second = Engine::start(&home);
    assert_eq!(second.code("circle.status", "{}"), "home.in_use");
    drop(second.to.take());
    second.thread.take().unwrap().join().unwrap();
    a.ok("engine.unlock", KEY);
    found(&mut a);
    a.stop();

    let mut a = Engine::start(&home);
    let hello = a.ok("engine.hello", r#"{"protocol":1}"#);
    assert_eq!(hello.get("locked"), Some(&Json::Bool(true)));
    assert_eq!(a.code("records.list", "{}"), "engine.locked");
    assert_eq!(
        a.code("engine.unlock", &KEY.replace('1', "2")),
        "engine.bad_key"
    );
    assert_eq!(a.code("records.list", "{}"), "engine.locked");
    assert_eq!(
        a.ok("engine.unlock", KEY).get("has_circle"),
        Some(&Json::Bool(true))
    );
    a.ok("records.list", "{}");
    a.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_long_command_makes_others_wait_and_the_rest_answers() {
    let dir = scratch("busy");
    // The real key derivation, so that the first command is still running
    // when the next ones are read.
    let mut a = Engine::with(Options::new(&dir.join("a"), "0.0.0-test"));
    let create = a.send(
        "circle.create",
        r#"{"device_name":"Record keeper phone","circle_name":"Example farm"}"#,
    );
    let busy = a.send("sync.now", "{}");
    let started = Instant::now();
    a.write(&format!(
        r#"{{"v":1,"id":{create},"cmd":"devices.list","params":{{}}}}"#
    ));
    let cancel = a.send("engine.cancel", r#"{"target":999}"#);
    // Replies may come out of order: read all four.
    let mut seen = BTreeSet::new();
    let mut codes = Vec::new();
    while seen.len() < 4 {
        let v = a.line();
        if v.get("event").is_some() {
            continue;
        }
        let re = v.get("re").and_then(Json::as_int).unwrap();
        let code = v
            .get("error")
            .map_or("ok", |e| str_of(e, "code"))
            .to_string();
        codes.push((re, code.clone()));
        if code == "request.duplicate_id" {
            seen.insert(-re);
        } else {
            seen.insert(re);
        }
    }
    assert!(codes.contains(&(busy, "engine.busy".into())), "{codes:?}");
    assert!(
        codes.contains(&(create, "request.duplicate_id".into())),
        "{codes:?}"
    );
    assert!(codes.contains(&(create, "ok".into())), "{codes:?}");
    assert!(codes.contains(&(cancel, "ok".into())), "{codes:?}");
    assert!(started.elapsed() < WAIT);
    a.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn lines_that_are_not_requests_are_answered() {
    let dir = scratch("bad");
    let mut a = Engine::start(&dir.join("a"));
    for (line, code) in [
        ("not json".to_string(), "request.bad"),
        (
            r#"{"v":9,"id":3,"cmd":"circle.status"}"#.into(),
            "protocol.unsupported",
        ),
        (
            r#"{"v":1,"id":4,"cmd":"cows.count"}"#.into(),
            "request.unknown_command",
        ),
        (
            r#"{"v":1,"id":5,"cmd":"devices.set_role","params":{"device_id":"a","role":"boss"}}"#
                .into(),
            "request.bad_params",
        ),
        ("x".repeat(contract::MAX_LINE + 10), "request.too_long"),
    ] {
        a.write(&line);
        let v = a.line();
        assert_eq!(str_of(v.get("error").unwrap(), "code"), code, "{line:.60}");
    }
    a.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Each command the app is shown working in a fixture answers here too, with
/// a reply the contract allows: a result, or a code a screen knows.
#[test]
fn every_fixture_request_gets_an_answer_the_contract_allows() {
    let mut asked = BTreeSet::new();
    let mut unbuilt = BTreeSet::new();
    for (name, _) in SCENARIOS {
        let dir = scratch(&format!("fixtures-{name}"));
        let mut e = Engine::start(&dir.join("home"));
        found(&mut e);
        for x in fake::scenario(name).unwrap().exchanges {
            if x.cmd == "engine.shutdown" {
                continue;
            }
            let params = x
                .request
                .get("params")
                .cloned()
                .unwrap_or(Json::Obj(Vec::new()));
            asked.insert(x.cmd.clone());
            if let Err(err) = e.ask(&x.cmd, &params.to_string()) {
                if str_of(&err, "code") == "not_built" {
                    unbuilt.insert(x.cmd.clone());
                }
            }
        }
        e.stop();
        std::fs::remove_dir_all(&dir).unwrap();
    }
    let all: BTreeSet<String> = COMMANDS.iter().map(|c| c.name.to_string()).collect();
    assert_eq!(
        all.difference(&asked)
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["engine.shutdown"]
    );
    // What is not built yet, named so that the list only shrinks.
    assert_eq!(
        unbuilt.iter().map(String::as_str).collect::<Vec<_>>(),
        NOT_BUILT
    );
}

const NOT_BUILT: &[&str] = &[];

/// G-501. A picture goes on a record, shows at once on another device from the
/// tiny copy inside the record, and the whole of it comes when asked for.
#[test]
fn a_photo_on_a_record_travels_to_another_device() {
    let dir = scratch("photo");
    let (ha, hb, shared) = (dir.join("a"), dir.join("b"), dir.join("shared"));
    std::fs::create_dir_all(&shared).unwrap();
    let mut a = Engine::start(&ha);
    a.ok("engine.unlock", KEY);
    found(&mut a);
    let mut b = Engine::start(&hb);
    b.ok("engine.unlock", KEY);
    join(&mut a, &mut b, "writer");
    set_folder(&ha, &shared);
    set_folder(&hb, &shared);

    let hello = a.ok("engine.hello", r#"{"protocol":1}"#);
    assert!(list(&hello, "features").contains(&Json::str("photos")));

    let mut picture = vec![0xff, 0xd8, 0xff];
    picture.extend((0..200_000u32).map(|i| (i.wrapping_mul(31) >> 3) as u8));
    let tiny = [0xff, 0xd8, 0xff, 1, 2, 3, 4];
    let (at, thumb) = (dir.join("shot.jpg"), dir.join("tiny.jpg"));
    std::fs::write(&at, &picture).unwrap();
    std::fs::write(&thumb, tiny).unwrap();
    std::fs::write(dir.join("not.jpg"), b"words, not a picture").unwrap();

    let ask = |photo: &Path, thumb: &Path| {
        format!(
            r#"{{"text":"Cow 4 has a cut","photo_path":{},"thumb_path":{}}}"#,
            q(photo),
            q(thumb)
        )
    };
    assert_eq!(
        a.code("records.add", &ask(&dir.join("not.jpg"), &thumb)),
        "request.bad_params"
    );
    assert_eq!(
        a.code("records.add", &ask(&dir.join("gone.jpg"), &thumb)),
        "file.not_found"
    );
    assert_eq!(
        a.code("records.add", &ask(&at, &at)),
        "file.too_large",
        "the tiny copy travels inside the record"
    );
    assert_eq!(
        a.code(
            "records.add",
            &format!(r#"{{"text":"x","photo_path":{}}}"#, q(&at))
        ),
        "request.bad_params"
    );
    let id = str_of(&a.ok("records.add", &ask(&at, &thumb)), "id").to_string();
    a.ok("sync.now", "{}");
    b.ok("sync.now", "{}");

    let page = b.ok("records.list", "{}");
    let record = list(&page, "records")[0].clone();
    assert_eq!(str_of(&record, "text"), "Cow 4 has a cut");
    assert!(record.get("data").is_none(), "{record}");
    let small = std::fs::read(str_of(&record, "photo_path")).unwrap();
    assert_eq!(small, tiny);
    // The words are searched, not what says where the pieces are.
    let search = |e: &mut Engine, what: &str| {
        int_of(
            &e.ok("records.list", &format!(r#"{{"query":"{what}"}}"#)),
            "total",
        )
    };
    assert_eq!(search(&mut b, "cut"), 1);
    assert_eq!(search(&mut b, "chunks"), 0);

    let whole = b.ok("records.photo", &format!(r#"{{"id":"{id}"}}"#));
    assert_eq!(std::fs::read(str_of(&whole, "path")).unwrap(), picture);
    // Once here it needs no shared place.
    // A background round may still be writing there, and the removal then fails
    // (seen on Windows, G-854). Start no new round and wait out the last one.
    a.ok("sync.pause", "{}");
    b.ok("sync.pause", "{}");
    for left in (0..100).rev() {
        match std::fs::remove_dir_all(&shared) {
            Ok(()) => break,
            Err(_) if left > 0 => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(e) => panic!("{e}"),
        }
    }
    let again = b.ok("records.photo", &format!(r#"{{"id":"{id}"}}"#));
    assert_eq!(str_of(&again, "path"), str_of(&whole, "path"));

    // With no shared place at all, a carried file takes the picture (G-840).
    let mut second = picture.clone();
    second.extend_from_slice(b"another day");
    std::fs::write(&at, &second).unwrap();
    let id = str_of(&a.ok("records.add", &ask(&at, &thumb)), "id").to_string();
    let file = dir.join("carried.circle");
    let small = dir.join("small.circle");
    let whole_bytes = int_of(
        &a.ok("transfer.export", &format!(r#"{{"to":{}}}"#, q(&file))),
        "bytes",
    );
    let small_bytes = int_of(
        &a.ok(
            "transfer.export",
            &format!(r#"{{"to":{},"pictures":false}}"#, q(&small)),
        ),
        "bytes",
    );
    assert!(
        whole_bytes > small_bytes + 200_000,
        "{whole_bytes} {small_bytes}"
    );
    b.ok("transfer.import", &format!(r#"{{"from":{}}}"#, q(&file)));
    let got = b.ok("records.photo", &format!(r#"{{"id":"{id}"}}"#));
    assert_eq!(std::fs::read(str_of(&got, "path")).unwrap(), second);

    // Another circle's file is named as such, not "nothing new" (G-557).
    let mut c = Engine::start(&dir.join("c"));
    c.ok("engine.unlock", KEY);
    found(&mut c);
    assert_eq!(
        c.code("transfer.import", &format!(r#"{{"from":{}}}"#, q(&file))),
        "file.other_circle"
    );
    c.stop();
    a.stop();
    b.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}

/// ADR-0073. A program gives machine readable data with the words, with or
/// without a picture, and a list gives it back exactly as it was given.
#[test]
fn data_goes_on_a_record_with_or_without_a_photo() {
    let dir = scratch("data-beside");
    let mut a = Engine::start(&dir.join("a"));
    a.ok("engine.unlock", KEY);
    found(&mut a);
    let mut picture = vec![0xff, 0xd8, 0xff];
    picture.extend((0..3_000u32).map(|i| (i.wrapping_mul(31) >> 3) as u8));
    let tiny = [0xff, 0xd8, 0xff, 1, 2, 3, 4];
    let (at, thumb) = (dir.join("shot.jpg"), dir.join("tiny.jpg"));
    std::fs::write(&at, &picture).unwrap();
    std::fs::write(&thumb, tiny).unwrap();
    let paths = format!(r#""photo_path":{},"thumb_path":{}"#, q(&at), q(&thumb));
    let js = |s: &str| Json::str(s).to_string();
    let mark = kibiina_node::DATA_MARK;
    // Not JSON, with quotes, a line end and a letter beyond ASCII: kept as given.
    let sensor = "temp=21.5;note=\"wet\"\nlast=\u{e9}";

    let id_of = |r: Json| str_of(&r, "id").to_string();
    let with_both = id_of(a.ok(
        "records.add",
        &format!(r#"{{"text":"Pen 2 camera","data":{},{paths}}}"#, js(sensor)),
    ));
    let photo_alone = id_of(a.ok(
        "records.add",
        &format!(r#"{{"text":"Pen 2 camera",{paths}}}"#),
    ));
    let data_alone = id_of(a.ok(
        "records.add",
        &format!(r#"{{"text":"Pen 2 sensor","data":{}}}"#, js(sensor)),
    ));
    // The mark in the words is the older way to give data: the same bytes.
    let by_mark = id_of(a.ok(
        "records.add",
        &format!(
            r#"{{"text":{}}}"#,
            js(&format!("Pen 2 sensor{mark}{sensor}"))
        ),
    ));

    let page = a.ok("records.list", "{}");
    let find = |id: &str| {
        list(&page, "records")
            .iter()
            .find(|r| str_of(r, "id") == id)
            .unwrap_or_else(|| panic!("no record {id}"))
            .clone()
    };
    let both = find(&with_both);
    assert_eq!(str_of(&both, "text"), "Pen 2 camera");
    assert_eq!(str_of(&both, "data"), sensor);
    assert_eq!(std::fs::read(str_of(&both, "photo_path")).unwrap(), tiny);
    let alone = find(&photo_alone);
    assert_eq!(str_of(&alone, "text"), "Pen 2 camera");
    assert!(alone.get("data").is_none(), "{alone}");
    assert!(alone.get("photo_path").is_some(), "{alone}");
    let plain = find(&data_alone);
    assert_eq!(str_of(&plain, "text"), "Pen 2 sensor");
    assert_eq!(str_of(&plain, "data"), sensor);
    assert!(plain.get("photo_path").is_none(), "{plain}");
    assert_eq!(str_of(&find(&by_mark), "data"), sensor);
    // The whole picture still opens from a record that has data beside it.
    let whole = a.ok("records.photo", &format!(r#"{{"id":"{with_both}"}}"#));
    assert_eq!(std::fs::read(str_of(&whole, "path")).unwrap(), picture);

    // Each refusal names its param.
    let mut refused = |params: String, code: &str, param: &str| {
        let err = a
            .ask("records.add", &params)
            .expect_err(&format!("worked: {params}"));
        assert_eq!(str_of(&err, "code"), code, "{params}");
        let got = err
            .get("params")
            .and_then(|p| p.get("param"))
            .and_then(Json::as_str)
            .unwrap_or_default();
        assert_eq!(got, param, "{params}");
    };
    let bad = "request.bad_params";
    refused(r#"{"text":"x","data":""}"#.into(), bad, "data");
    refused(r#"{"text":"x","data":19}"#.into(), bad, "data");
    refused(
        format!(r#"{{"text":"x","data":{}}}"#, js(&format!("a{mark}b"))),
        bad,
        "data",
    );
    refused(
        format!(
            r#"{{"text":"x","data":{},{paths}}}"#,
            js(&format!("a{mark}b"))
        ),
        bad,
        "data",
    );
    // Words that hold the mark already, and data besides.
    refused(
        format!(r#"{{"text":{},"data":"y"}}"#, js(&format!("x{mark}z"))),
        bad,
        "data",
    );
    // With a picture the mark in the words is refused, as before.
    refused(
        format!(r#"{{"text":{},{paths}}}"#, js(&format!("x{mark}z"))),
        bad,
        "text",
    );
    // Words and data together stay within 32 KiB.
    let big = "d".repeat(20 * 1024);
    refused(
        format!(r#"{{"text":{},"data":{}}}"#, js(&big), js(&big)),
        "file.too_large",
        "",
    );
    a.ok(
        "records.add",
        &format!(r#"{{"text":"x","data":{}}}"#, js(&big)),
    );
    a.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_carried_file_and_the_words_bring_a_blank_device_back() {
    let dir = scratch("carried");
    let file = dir.join("farm.circle");
    let mut a = Engine::start(&dir.join("a"));
    let words = found(&mut a);
    a.ok("records.add", r#"{"text":"bought feed"}"#);
    a.ok("transfer.export", &format!(r#"{{"to":{}}}"#, q(&file)));
    a.stop();

    let words = Json::Arr(words.into_iter().map(Json::str).collect()).to_string();
    let request = format!(r#"{{"words":{words},"source":"file","path":{}}}"#, q(&file));
    let mut b = Engine::start(&dir.join("b"));
    let before = std::fs::read(&file).unwrap();
    let back = b.ok("restore.start", &request);
    assert_eq!(int_of(&back, "records"), 1, "{back}");
    // The file now holds the new device too, and nothing is left beside it.
    assert_ne!(std::fs::read(&file).unwrap(), before);
    assert!(!dir.join("farm.circle.part").exists());
    let records = b.ok("records.list", "{}");
    assert_eq!(str_of(&list(&records, "records")[0], "text"), "bought feed");
    assert_eq!(b.code("restore.start", &request), "circle.exists");
    b.stop();

    let mut c = Engine::start(&dir.join("c"));
    let missing = request.replace("farm.circle", "gone.circle");
    assert_eq!(c.code("restore.start", &missing), "file.not_found");
    c.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Sync until `done` holds: the keeper takes in what others left on its own
/// clock.
fn until(e: &mut Engine, what: &str, mut done: impl FnMut(&mut Engine) -> bool) {
    let end = Instant::now() + WAIT;
    while !done(e) {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn texts_of(e: &mut Engine) -> Vec<String> {
    let records = e.ok("records.list", "{}");
    list(&records, "records")
        .iter()
        .map(|r| str_of(r, "text").to_string())
        .collect()
}

#[test]
fn a_keeper_passes_records_between_devices_and_brings_one_back() {
    let dir = scratch("keeper");
    let (mut a, mut b) = (Engine::start(&dir.join("a")), Engine::start(&dir.join("b")));
    let words = found(&mut a);
    assert_eq!(b.code("link.check", "{}"), "keeper.unreachable");
    assert_eq!(
        b.code("link.set", r#"{"link":"not a link"}"#),
        "code.damaged"
    );
    let off = a.ok("keeper.status", "{}");
    assert_eq!(off.get("on"), Some(&Json::Bool(false)));
    join(&mut a, &mut b, "writer");

    let started = a.ok("keeper.start", r#"{"lan":true}"#);
    let line = str_of(&started, "link").to_string();
    assert!(line.starts_with("khub://"), "{started}");
    let on = a.ok("keeper.status", "{}");
    assert_eq!(on.get("on"), Some(&Json::Bool(true)), "{on}");
    let link = Json::str(line.clone()).to_string();
    let linked = b.ok("link.set", &format!(r#"{{"link":{link}}}"#));
    assert_eq!(linked.get("reachable"), Some(&Json::Bool(true)), "{linked}");

    b.ok("records.add", r#"{"text":"from the manager"}"#);
    b.ok("sync.now", "{}");
    until(&mut a, "the keeper reads what the manager left", |a| {
        texts_of(a).iter().any(|t| t == "from the manager")
    });
    a.ok("records.add", r#"{"text":"from the keeper"}"#);
    until(&mut b, "the manager gets the keeper's record", |b| {
        b.ok("sync.now", "{}");
        texts_of(b).iter().any(|t| t == "from the keeper")
    });
    // The keeper's screen names who uses it and what each has left there.
    let listed = a.ok("keeper.status", "{}");
    let rows = list(&listed, "devices");
    assert_eq!(rows.len(), 1, "{listed}");
    assert!(int_of(&rows[0], "used_bytes") > 0, "{listed}");
    assert!(
        int_of(&rows[0], "share_bytes") > int_of(&rows[0], "used_bytes"),
        "{listed}"
    );

    let status = b.ok("circle.status", "{}");
    let keeper = status.get("keeper").unwrap();
    assert_eq!(keeper.get("reachable"), Some(&Json::Bool(true)), "{status}");

    // A blank phone and the words, with only the keeper left to ask.
    let mut c = Engine::start(&dir.join("c"));
    let words = Json::Arr(words.into_iter().map(Json::str).collect()).to_string();
    let back = c.ok(
        "restore.start",
        &format!(r#"{{"words":{words},"source":"keeper","link":{link}}}"#),
    );
    assert!(int_of(&back, "records") >= 2, "{back}");

    a.ok("keeper.stop", "{}");
    assert_eq!(
        b.ok("link.check", "{}").get("reachable"),
        Some(&Json::Bool(false))
    );
    // A keeper can be cleared too: nothing of the hub stays open (G-510).
    a.ok("circle.delete_local", r#"{"confirm":true}"#);
    #[cfg(target_os = "linux")]
    assert_eq!(held_open(&dir.join("a")), Vec::<PathBuf>::new());
    a.stop();
    b.stop();
    c.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The door of a running keeper follows the circle at once, not at its next
/// round: a device let in a moment ago is answered, one just removed is not,
/// and "Sync now" works on the keeper itself (G-680, G-681).
#[test]
fn a_keeper_follows_its_circle_at_once_and_can_sync_itself() {
    let dir = scratch("keeper-follows");
    let (mut a, mut b) = (Engine::start(&dir.join("a")), Engine::start(&dir.join("b")));
    found(&mut a);
    let started = a.ok("keeper.start", r#"{"lan":true}"#);
    let link = Json::str(str_of(&started, "link")).to_string();
    a.ok("records.add", r#"{"text":"from the keeper"}"#);
    a.ok("sync.now", "{}");

    join(&mut a, &mut b, "writer");
    let linked = b.ok("link.set", &format!(r#"{{"link":{link}}}"#));
    assert_eq!(linked.get("reachable"), Some(&Json::Bool(true)), "{linked}");

    let id = list(&a.ok("devices.list", "{}"), "devices")
        .iter()
        .find(|d| d.get("me") == Some(&Json::Bool(false)))
        .map(|d| str_of(d, "device_id").to_string())
        .unwrap();
    a.ok(
        "devices.remove",
        &format!(r#"{{"device_id":"{id}","confirm":true}}"#),
    );
    assert_eq!(
        b.ok("link.check", "{}").get("reachable"),
        Some(&Json::Bool(false))
    );
    a.stop();
    b.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The two workers open a blank home at the same moment: one makes the key and
/// the database, the other finds them (G-580).
#[test]
fn asking_while_a_circle_is_being_made_does_no_harm() {
    let unlock = format!(r#"{{"wrap_key":"{}"}}"#, "5a".repeat(32));
    for round in 0..20 {
        let home = scratch(&format!("at-once-{round}"));
        let mut e = Engine::start(&home);
        let unlocked = e.send("engine.unlock", &unlock);
        e.reply(unlocked, "engine.unlock").unwrap();
        let made = e.send(
            "circle.create",
            r#"{"device_name":"Office computer","circle_name":"Example farm"}"#,
        );
        let asked: Vec<i64> = (0..4).map(|_| e.send("circle.status", "{}")).collect();
        let mut waiting: BTreeSet<i64> = asked.iter().copied().chain([made]).collect();
        while !waiting.is_empty() {
            let v = e.line();
            let Some(id) = v.get("re").and_then(Json::as_int) else {
                continue;
            };
            assert_eq!(v.get("ok").and_then(Json::as_bool), Some(true), "{v}");
            assert!(waiting.remove(&id), "{v}");
        }
        e.stop();
        std::fs::remove_dir_all(&home).unwrap();
    }
}

// --- circle apps (ADR-0058) ----------------------------------------------

use kibiina_node::app::{PackInput, ReleaseKey, SpareKey, pack, show_fingerprint};

fn publisher(seed: u8) -> ReleaseKey {
    ReleaseKey::new(
        [seed; 32],
        SpareKey::from_seed([seed + 100; 32]).keys_hash(),
        Vec::new(),
    )
}

/// A small app file for the publisher, at a version.
fn app_file(dir: &Path, key: &ReleaseKey, version: u64) -> PathBuf {
    let page = format!(
        "<!doctype html><title>dairy {version}</title><script src=\"kibiina-start.js\"></script>"
    );
    let carried = pack(
        key,
        &PackInput {
            app: "dairy",
            version,
            created_ms: 1_800_000_000_000 + version,
            prev: None,
            entry: "index.html",
            allow_secrets: &[],
        },
        vec![
            ("index.html".into(), page.into_bytes()),
            ("app.js".into(), b"// the app".to_vec()),
        ],
        &kibiina_crypto::OsEntropy,
    )
    .unwrap();
    let path = dir.join(format!("dairy-{version}.kibapp"));
    std::fs::write(&path, carried.encode()).unwrap();
    path
}

/// The port and ticket of an `apps.open` address.
fn opened(e: &mut Engine) -> (u16, String) {
    let got = e.ok("apps.open", r#"{"app":"dairy"}"#);
    let url = str_of(&got, "url");
    let rest = url.strip_prefix("http://127.0.0.1:").unwrap();
    let (port, ticket) = rest.split_once("/#kibiina=").unwrap();
    (port.parse().unwrap(), ticket.to_string())
}

fn http(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (u16, String) {
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(WAIT)).unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\n");
    if !headers.iter().any(|(k, _)| *k == "Host") {
        req.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
    }
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    s.write_all(req.as_bytes()).unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    let text = String::from_utf8_lossy(&out).into_owned();
    let status = text.split(' ').nth(1).unwrap().parse().unwrap();
    (status, text)
}

fn key_for(port: u16, ticket: &str) -> String {
    let (status, answer) = http(
        port,
        "POST",
        "/.kibiina/session",
        &[("X-Kibiina-Ticket", ticket)],
        "",
    );
    assert_eq!(status, 200, "{answer}");
    answer.rsplit("\r\n\r\n").next().unwrap().to_string()
}

/// A call as the page makes it.
fn call(port: u16, key: &str, what: &str, body: &str) -> (u16, Json) {
    let (status, answer) = http(
        port,
        "POST",
        "/.kibiina/call",
        &[("X-Kibiina-Key", key), ("X-Kibiina-Call", what)],
        body,
    );
    let body = answer.split_once("\r\n\r\n").unwrap().1;
    (status, Json::parse(body).unwrap())
}

fn app_line(e: &mut Engine) -> Json {
    let got = e.ok("apps.list", "{}");
    list(&got, "apps")[0].clone()
}

#[test]
fn a_circle_app_from_the_file_to_two_phones_and_back() {
    let dir = scratch("apps");
    let (ha, hb, shared) = (dir.join("a"), dir.join("b"), dir.join("shared"));
    std::fs::create_dir_all(&shared).unwrap();
    let mut a = Engine::start(&ha);
    a.ok("engine.unlock", KEY);
    found(&mut a);
    let mut b = Engine::start(&hb);
    b.ok("engine.unlock", KEY);
    join(&mut a, &mut b, "writer");
    set_folder(&ha, &shared);
    set_folder(&hb, &shared);

    let key = publisher(1);
    let pin = show_fingerprint(&key.identity().fingerprint());
    let v1 = app_file(&dir, &key, 1);
    let added = a.ok("apps.add_file", &format!(r#"{{"path":{}}}"#, q(&v1)));
    assert_eq!(str_of(&added, "publisher"), pin);
    assert_eq!(str_of(&app_line(&mut a), "state"), "unknown_publisher");

    // Nothing runs before a person, or an admin for them, names the publisher.
    assert_eq!(a.code("apps.open", r#"{"app":"dairy"}"#), "app.unknown");
    assert_eq!(
        a.code("apps.install", r#"{"app":"dairy"}"#),
        "app.needs_publisher"
    );
    let other = show_fingerprint(&publisher(2).identity().fingerprint());
    assert_eq!(
        a.code(
            "apps.install",
            &format!(r#"{{"app":"dairy","pin":"{other}"}}"#)
        ),
        "app.other_publisher"
    );
    assert_eq!(
        a.code("apps.install", r#"{"app":"dairy","pin":"12"}"#),
        "app.bad_publisher"
    );
    assert_eq!(
        a.code("apps.vouch", r#"{"app":"dairy"}"#),
        "app.needs_publisher"
    );
    let got = a.ok(
        "apps.install",
        &format!(r#"{{"app":"dairy","pin":"{pin}"}}"#),
    );
    assert_eq!(int_of(&got, "version"), 1);
    a.ok("apps.vouch", r#"{"app":"dairy"}"#);
    a.ok("sync.now", "{}");

    // The second phone takes it on the admin's word, and cannot speak for the circle.
    b.ok("sync.now", "{}");
    let line = app_line(&mut b);
    assert_eq!(str_of(&line, "state"), "new", "{line}");
    assert_eq!(line.get("vouched"), Some(&Json::Bool(true)));
    assert_eq!(
        b.code("apps.vouch", r#"{"app":"dairy"}"#),
        "role.not_allowed"
    );
    b.ok("apps.install", r#"{"app":"dairy"}"#);

    // The page, as the browser inside the app sees it.
    let (port, ticket) = opened(&mut b);
    let (status, page) = http(port, "GET", "/", &[], "");
    assert_eq!(status, 200);
    assert!(
        page.contains("connect-src 'self';"),
        "no network for a circle app: {page}"
    );
    assert!(page.contains("webrtc 'block'"));
    assert!(!page.contains("connect-src 'self' http"));
    let (status, script) = http(port, "GET", "/kibiina-start.js", &[], "");
    assert_eq!(status, 200);
    assert!(script.contains("window.kibiina") && !script.contains("serviceWorker"));
    // No worker of the app's own: it could go on showing a stopped version.
    assert_eq!(
        http(
            port,
            "GET",
            "/kibiina-start.js",
            &[("Service-Worker", "script")],
            ""
        )
        .0,
        403
    );

    // No key, a made-up key, a used ticket, another host or origin: all refused.
    assert_eq!(
        http(
            port,
            "POST",
            "/.kibiina/call",
            &[("X-Kibiina-Call", "list")],
            ""
        )
        .0,
        403
    );
    assert_eq!(call(port, &"0".repeat(64), "list", "{}").0, 403);
    assert_eq!(
        http(
            port,
            "POST",
            "/.kibiina/started",
            &[("X-Kibiina-Release", &"0".repeat(64))],
            ""
        )
        .0,
        403
    );
    let session = key_for(port, &ticket);
    assert_eq!(
        http(
            port,
            "POST",
            "/.kibiina/session",
            &[("X-Kibiina-Ticket", &ticket)],
            ""
        )
        .0,
        403
    );
    assert_eq!(
        http(
            port,
            "POST",
            "/.kibiina/call",
            &[
                ("Host", "evil.example.com"),
                ("X-Kibiina-Key", &session),
                ("X-Kibiina-Call", "list")
            ],
            ""
        )
        .0,
        421
    );
    assert_eq!(
        http(
            port,
            "POST",
            "/.kibiina/call",
            &[
                ("Origin", "http://example.com"),
                ("X-Kibiina-Key", &session),
                ("X-Kibiina-Call", "list")
            ],
            ""
        )
        .0,
        403
    );
    assert_eq!(http(port, "OPTIONS", "/.kibiina/call", &[], "").0, 405);

    // It writes and reads its own records and nothing else.
    b.ok("records.add", r#"{"text":"A private note","kind":"note"}"#);
    let (status, me) = call(port, &session, "me", "{}");
    assert_eq!(status, 200, "{me}");
    assert_eq!(str_of(&me, "role"), "writer");
    let (status, made) = call(
        port,
        &session,
        "add",
        r#"{"kind":"milk","text":"Cow 4: 19 litres","data":"{\"litres\":19}"}"#,
    );
    assert_eq!(status, 200, "{made}");
    let (_, listed) = call(port, &session, "list", r#"{"kind":"milk"}"#);
    assert_eq!(int_of(&listed, "total"), 1);
    let record = &list(&listed, "records")[0];
    assert_eq!(str_of(record, "text"), "Cow 4: 19 litres");
    assert_eq!(str_of(record, "data"), r#"{"litres":19}"#);
    assert_eq!(record.get("mine"), Some(&Json::Bool(true)));
    assert_eq!(
        int_of(&call(port, &session, "list", "{}").1, "total"),
        1,
        "not the private note"
    );
    for bad in [
        r#"{"kind":"../note","text":"x"}"#,
        r#"{"kind":"Milk","text":"x"}"#,
        r#"{"text":"x"}"#,
        r#"{"kind":"milk","text":"x\u001ehidden"}"#,
        r#"{"kind":"milk","text":"  "}"#,
    ] {
        assert_eq!(call(port, &session, "add", bad).0, 400, "{bad}");
    }
    assert_eq!(call(port, &session, "circle.leave", "{}").0, 404);
    let page = b.ok("records.list", r#"{"query":"Cow 4"}"#);
    assert_eq!(str_of(&list(&page, "records")[0], "kind"), "web.dairy.milk");
    assert_eq!(
        str_of(&list(&page, "records")[0], "text"),
        "Cow 4: 19 litres"
    );

    // It reaches the other phone as any record does.
    b.ok("sync.now", "{}");
    a.ok("sync.now", "{}");
    assert_eq!(
        int_of(&a.ok("records.list", r#"{"query":"Cow 4"}"#), "total"),
        1
    );

    // A new version waits for a person. Then the admin stops it for everyone.
    let v2 = app_file(&dir, &key, 2);
    a.ok("apps.add_file", &format!(r#"{{"path":{}}}"#, q(&v2)));
    a.ok("sync.now", "{}");
    b.ok("sync.now", "{}");
    let line = app_line(&mut b);
    assert_eq!(str_of(&line, "state"), "update", "{line}");
    assert_eq!(
        (int_of(&line, "version"), int_of(&line, "new_version")),
        (1, 2)
    );
    assert!(
        http(port, "GET", "/", &[], "").1.contains("dairy 1"),
        "nothing updates by itself"
    );
    let got = b.ok("apps.update", r#"{"app":"dairy"}"#);
    assert_eq!(got.get("changed"), Some(&Json::Bool(true)));
    assert!(http(port, "GET", "/", &[], "").1.contains("dairy 2"));

    // A page of version 2, left open in a browser tab.
    let (port, ticket) = opened(&mut b);
    let tab = key_for(port, &ticket);
    assert_eq!(call(port, &tab, "me", "{}").0, 200);

    a.ok("apps.stop", r#"{"app":"dairy","version":2}"#);
    a.ok("sync.now", "{}");
    b.ok("sync.now", "{}");
    assert_eq!(call(port, &tab, "me", "{}").0, 403, "its key is gone");
    assert!(
        http(port, "GET", "/", &[], "").1.contains("dairy 1"),
        "back with no one asked"
    );
    let line = app_line(&mut b);
    assert_eq!(
        (str_of(&line, "state"), int_of(&line, "version")),
        ("ready", 1),
        "{line}"
    );
    let got = b.ok("apps.update", r#"{"app":"dairy"}"#);
    assert_eq!(
        got.get("changed"),
        Some(&Json::Bool(false)),
        "a stop is not undone"
    );

    // And withdrawn.
    a.ok("apps.withdraw", r#"{"app":"dairy","confirm":true}"#);
    a.ok("sync.now", "{}");
    b.ok("sync.now", "{}");
    assert_eq!(str_of(&app_line(&mut b), "state"), "withdrawn");
    assert_eq!(b.code("apps.open", r#"{"app":"dairy"}"#), "app.withdrawn");
    assert!(
        std::net::TcpStream::connect(("127.0.0.1", port)).is_err(),
        "no longer served"
    );
    b.ok("apps.remove", r#"{"app":"dairy","confirm":true}"#);
    assert_eq!(list(&b.ok("apps.list", "{}"), "apps").len(), 0);

    a.stop();
    b.stop();
}
