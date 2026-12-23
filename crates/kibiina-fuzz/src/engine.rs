//! The engine's pipe (ADR-0051): the lines an app sends, and whole sessions of
//! commands with hostile values against a real engine (G-684).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use kibiina_crypto::recovery::TEST_ONLY_WEAK;
use kibiina_engine::contract::{self, COMMANDS, Field, Type};
use kibiina_engine::json::Json;
use kibiina_engine::serve::{Options, serve};
use kibiina_net::find::fuzzing;

use crate::take::Take;

/// Any line: reading it, writing it back, checking it against every command and
/// taking its secrets out never panics, and what is written is one line that
/// reads the same.
pub fn engine_line(data: &[u8]) {
    let line = String::from_utf8_lossy(data);
    if let Ok(value) = Json::parse(&line) {
        let written = value.to_string();
        assert!(!written.contains('\n') && !written.contains('\r'));
        assert_eq!(Json::parse(&written).as_ref(), Ok(&value));
        let params = value.get("params").unwrap_or(&value);
        for c in COMMANDS {
            let _ = contract::check(c.params, params, false);
            let _ = contract::check(c.result, params, true);
        }
    }
    let _ = contract::parse_request(&line);
    let safe = contract::redact(&line);
    assert!(!safe.contains('\n'));
}

/// How long one reply may take before the engine is taken to have lost it.
const PATIENCE: Duration = Duration::from_secs(30);
/// Commands in one session.
const MOST: usize = 12;

/// Left out: they reach for the network or end the session.
const NOT_HERE: &[&str] = &["engine.shutdown"];

struct Feed {
    rx: Receiver<Vec<u8>>,
    left: Vec<u8>,
}

impl Read for Feed {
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

struct Lines {
    tx: Sender<Vec<u8>>,
    buf: Vec<u8>,
}

impl Write for Lines {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(data);
        while let Some(at) = self.buf.iter().position(|b| *b == b'\n') {
            let mut line: Vec<u8> = self.buf.drain(..=at).collect();
            line.pop();
            let _ = self.tx.send(line);
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Run a session: `drive` writes lines and reads what comes back. Returns once
/// the engine has ended.
fn session(home: &Path, drive: impl FnOnce(&Sender<Vec<u8>>, &Receiver<Vec<u8>>)) {
    let mut options = Options::new(home, "0.0.0-fuzz");
    options.argon_for_tests = Some(TEST_ONLY_WEAK);
    options.keeper_listen_for_tests = Some("127.0.0.1:0".into());
    let (to, input) = channel();
    let (output, from) = channel();
    let engine = std::thread::spawn(move || {
        let input: Box<dyn BufRead> = Box::new(BufReader::new(Feed {
            rx: input,
            left: Vec::new(),
        }));
        serve(
            options,
            input,
            Lines {
                tx: output,
                buf: Vec::new(),
            },
        )
    });
    drive(&to, &from);
    drop(to);
    engine
        .join()
        .expect("the engine did not panic")
        .expect("the engine ended cleanly");
}

/// Wait for the reply to `id`, reading past events. Every line must be JSON.
fn reply(from: &Receiver<Vec<u8>>, id: i64) -> Json {
    loop {
        let line = from
            .recv_timeout(PATIENCE)
            .unwrap_or_else(|_| panic!("no reply to request {id}: a worker is stuck or died"));
        let text = String::from_utf8(line).expect("the engine writes UTF-8");
        let v = Json::parse(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
        if v.get("re").and_then(Json::as_int) == Some(id) {
            return v;
        }
    }
}

fn send(to: &Sender<Vec<u8>>, id: i64, cmd: &str, params: Json) {
    let line = Json::obj([
        ("v", Json::Int(contract::PROTOCOL)),
        ("id", Json::Int(id)),
        ("cmd", Json::str(cmd)),
        ("params", params),
    ]);
    let _ = to.send(format!("{line}\n").into_bytes());
}

/// A home in a circle with a record, made once and copied for each session.
struct Template {
    home: PathBuf,
    words: Vec<String>,
    device: String,
}

fn scratch() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("kib-fuzz-engine-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    dir
}

fn template() -> &'static Template {
    static TEMPLATE: OnceLock<Template> = OnceLock::new();
    TEMPLATE.get_or_init(|| {
        let home = scratch();
        let (mut words, mut device) = (Vec::new(), String::new());
        session(&home, |to, from| {
            let params = Json::obj([
                ("device_name", Json::str("Fuzz computer")),
                ("circle_name", Json::str("Fuzz farm")),
            ]);
            send(to, 1, "circle.create", params);
            let made = reply(from, 1);
            let result = made.get("result").expect("a circle");
            device = result
                .get("device_id")
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_string();
            if let Some(Json::Arr(w)) = result.get("words") {
                words = w
                    .iter()
                    .filter_map(|w| w.as_str().map(str::to_string))
                    .collect();
            }
            send(
                to,
                2,
                "records.add",
                Json::obj([("text", Json::str("seed"))]),
            );
            reply(from, 2);
        });
        assert_eq!(words.len(), 8, "the template has its words");
        Template {
            home,
            words,
            device,
        }
    })
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a folder");
    for e in std::fs::read_dir(from).expect("the template").flatten() {
        let path = e.path();
        let target = to.join(e.file_name());
        if path.is_dir() {
            copy(&path, &target);
        } else if e.file_type().is_ok_and(|t| t.is_file()) {
            std::fs::copy(&path, &target).expect("a copy");
        }
    }
}

/// Text a hostile host might send.
fn text(t: &mut Take) -> String {
    const PIECES: &[&str] = &[
        "",
        " ",
        "a",
        "Maize",
        "../",
        "/",
        "\\",
        "\0",
        "\n",
        "\u{2028}",
        "é",
        "𝔎",
        "..",
        ".circle",
        "khub://",
        "kibiina:",
        "-",
        "%00",
        "1",
        "99999999999999999999",
    ];
    let n = t.u8() % 6;
    let mut s: String = (0..n)
        .map(|_| PIECES[usize::from(t.u8()) % PIECES.len()])
        .collect();
    if t.u8() % 16 == 0 {
        s = s.repeat(2_000);
    }
    s
}

/// A path under `root`, however hostile the name is. `..` can climb at most as
/// far as the levels made for it, so nothing is written outside the session.
fn path(t: &mut Take, root: &Path) -> String {
    const NAMES: &[&str] = &[
        "a",
        "b.circle",
        "..",
        ".",
        "home",
        "state.db",
        "device.key",
        "",
        "x/y",
        "é",
    ];
    let mut p = root.join("l1/l2/l3/l4");
    for _ in 0..t.u8() % 4 {
        p = p.join(NAMES[usize::from(t.u8()) % NAMES.len()]);
    }
    p.to_string_lossy().into_owned()
}

fn value(t: &mut Take, f: &Field, root: &Path, made: &Template) -> Json {
    // Now and then the wrong type altogether.
    if t.u8() % 24 == 0 {
        return match t.u8() % 4 {
            0 => Json::Null,
            1 => Json::Int(-1),
            2 => Json::Arr(vec![Json::Obj(Vec::new())]),
            _ => Json::str(text(t)),
        };
    }
    match f.name {
        "path" | "to" | "from" | "folder" | "photo_path" => return Json::Str(path(t, root)),
        "words" => {
            let mut words = made.words.clone();
            match t.u8() % 4 {
                0 => words.swap(0, 1),
                1 => words.truncate(usize::from(t.u8() % 8)),
                2 => words[usize::from(t.u8() % 8)] = text(t),
                _ => {}
            }
            return Json::Arr(words.into_iter().map(Json::Str).collect());
        }
        // Never a line that could reach anywhere.
        "link" => {
            return Json::str(
                ["", "khub://", "not a link", "khub://ff:ff@"][usize::from(t.u8() % 4)],
            );
        }
        "device_id" | "author_id" if t.u8() % 3 > 0 => return Json::str(made.device.clone()),
        _ => {}
    }
    match f.ty {
        Type::Bool => Json::Bool(t.u8() % 2 == 0),
        Type::Uint => Json::Int(match t.u8() % 5 {
            0 => 0,
            1 => 1,
            2 => i64::from(t.u16()),
            3 => i64::MAX,
            _ => i64::from(t.u8()),
        }),
        Type::OneOf(words) => Json::str(words[usize::from(t.u8()) % words.len()]),
        Type::Strs => Json::Arr((0..t.u8() % 4).map(|_| Json::Str(text(t))).collect()),
        _ => Json::Str(text(t)),
    }
}

fn params(t: &mut Take, fields: &[Field], root: &Path, made: &Template) -> Json {
    let mut out = Vec::new();
    for f in fields {
        if !f.required && t.u8() % 2 == 0 {
            continue;
        }
        out.push((f.name.to_string(), value(t, f, root, made)));
    }
    Json::Obj(out)
}

/// A dozen commands with hostile values, one at a time. Every one gets exactly
/// its reply, the engine does not panic, and it stops when its input ends.
pub fn engine_session(data: &[u8]) {
    let made = template();
    let root = scratch();
    let home = root.join("home");
    copy(&made.home, &home);
    let mut t = Take::new(data);
    session(&home, |to, from| {
        for id in 1..=MOST as i64 {
            if t.is_done() {
                break;
            }
            let c = &COMMANDS[usize::from(t.u8()) % COMMANDS.len()];
            if NOT_HERE.contains(&c.name) {
                continue;
            }
            let p = params(&mut t, c.params, &root, made);
            let shown = p.to_string();
            send(to, id, c.name, p);
            let got = reply(from, id);
            if got.get("ok") == Some(&Json::Bool(true)) {
                let result = got.get("result").expect("a result");
                if let Err(field) = contract::check(c.result, result, true) {
                    panic!(
                        "{}: the reply does not keep the contract at {field}: {got}",
                        c.name
                    );
                }
            } else {
                let code = got
                    .get("error")
                    .and_then(|e| e.get("code"))
                    .and_then(Json::as_str)
                    .expect("an error code");
                assert!(
                    contract::ERRORS.iter().any(|e| e.code == code),
                    "{}: {code} is not in the contract",
                    c.name
                );
                assert_ne!(
                    code, "internal",
                    "{}: a fault inside the engine with {shown}",
                    c.name
                );
            }
        }
    });
    let _ = std::fs::remove_dir_all(&root);
}

/// A packet to the door that answers devices looking for their hub (ADR-0052):
/// only a right question from a near address is answered, and with less than
/// was sent.
pub fn find_packet(data: &[u8]) {
    let mut t = Take::new(data);
    let near = IpAddr::from([192, 168, 1, t.u8()]);
    let from = if t.u8() % 4 == 0 {
        IpAddr::from([203, 0, 113, t.u8()])
    } else {
        near
    };
    let mut nonce = [0; 16];
    for b in &mut nonce {
        *b = t.u8();
    }
    let right = fuzzing::forge(nonce);
    let mut packet = right.to_vec();
    let ops = t.u8() % 3;
    packet = crate::take::damage(packet, &mut t, ops);
    if t.u8() % 4 == 0 {
        packet = t.rest();
    }
    if let Some(answer) = fuzzing::answers(&packet, from) {
        assert!(
            answer.len() < packet.len(),
            "an answer is smaller than its question"
        );
        assert_eq!(from, near, "a far address is not answered");
        // The first 16 bytes are the nonce, the rest its tag: nothing else passes.
        assert_eq!(
            packet,
            fuzzing::forge(packet[..16].try_into().expect("a nonce"))
        );
    }
}
