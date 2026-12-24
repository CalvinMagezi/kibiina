//! `kibiina pair`: add a device in the same room by a code its camera reads
//! (ADR-0053). It runs the same engine the app does, in this process, and puts
//! its events in words.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};

use kibiina_engine::json::Json;
use kibiina_engine::serve::{Options, serve};

/// Lines sent to the engine.
struct Input {
    lines: Receiver<String>,
    left: Vec<u8>,
}

impl Read for Input {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left.is_empty() {
            self.left = self
                .lines
                .recv()
                .map(String::into_bytes)
                .unwrap_or_default();
        }
        let n = self.left.len().min(buf.len());
        buf[..n].copy_from_slice(&self.left[..n]);
        self.left.drain(..n);
        Ok(n)
    }
}

/// Lines the engine writes.
struct Output {
    lines: Sender<String>,
    held: Vec<u8>,
}

impl Write for Output {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.held.extend_from_slice(data);
        while let Some(at) = self.held.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.held.drain(..=at).collect();
            let _ = self
                .lines
                .send(String::from_utf8_lossy(&line[..at]).into_owned());
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Engine {
    to: Sender<String>,
    from: Receiver<String>,
    next: i64,
}

/// One thing the engine said.
enum Said {
    Event(String, Json),
    Reply(i64, Result<Json, String>),
}

impl Engine {
    fn send(&mut self, cmd: &str, params: Json) -> Result<i64, String> {
        self.next += 1;
        let line = Json::obj([
            ("v", Json::Int(1)),
            ("id", Json::Int(self.next)),
            ("cmd", Json::str(cmd)),
            ("params", params),
        ]);
        self.to
            .send(format!("{line}\n"))
            .map_err(|_| "the engine stopped".to_string())?;
        Ok(self.next)
    }

    fn hear(&mut self) -> Result<Said, String> {
        loop {
            let line = self.from.recv().map_err(|_| "the engine stopped")?;
            let v = Json::parse(&line).map_err(|e| format!("the engine said: {e}"))?;
            let params = || v.get("params").cloned().unwrap_or(Json::Null);
            if let Some(name) = v.get("event").and_then(Json::as_str) {
                return Ok(Said::Event(name.to_string(), params()));
            }
            if let Some(id) = v.get("re").and_then(Json::as_int) {
                let result = match v.get("result") {
                    Some(r) => Ok(r.clone()),
                    None => Err(word(v.get("error"), "code")),
                };
                return Ok(Said::Reply(id, result));
            }
        }
    }
}

fn word(v: Option<&Json>, key: &str) -> String {
    v.and_then(|v| v.get(key))
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_string()
}

fn text(v: &Json, key: &str) -> String {
    crate::clean(&word(Some(v), key))
}

/// What a person reads for the codes this command can meet.
fn plain(code: &str) -> String {
    match code {
        "circle.none" => "this device is in no circle yet. Start one with `kibiina init`",
        "circle.exists" => "this device is in a circle already",
        "role.not_allowed" => "only someone who looks after the circle can add a device",
        "code.damaged" => "that code does not read. Copy the whole of it",
        "code.wrong_kind" => "that is not a pairing code. It starts with kib1-pair-",
        "code.other_version" => "the two devices run versions that do not pair. Update the older one",
        "code.expired" => "the code is too old. Ask for a new one",
        "code.wrong_number" => "the numbers differed, so nothing was added. Start again",
        "code.refused" => "the other device said no, so nothing was added",
        "network.none" => {
            "the other device cannot be reached. Both must be on the same Wi-Fi or hotspot. Otherwise use `kibiina request` and `kibiina invite`, which work by file"
        }
        "engine.locked" => "the Kibiina app keeps this device's keys. Pair from the app",
        "home.in_use" => "the Kibiina app is using this folder. Pair from the app, or close it",
        "name.bad" => "give this device a name that tells it apart: --label \"Field phone\"",
        other => return format!("it did not work ({other})"),
    }
    .to_string()
}

fn yes(question: &str) -> bool {
    print!("{question} [y/N] ");
    let _ = io::stdout().flush();
    let mut answer = String::new();
    let _ = io::stdin().lock().read_line(&mut answer);
    matches!(answer.trim(), "y" | "Y" | "yes")
}

fn with_engine<T>(
    home: &Path,
    version: &str,
    f: impl FnOnce(&mut Engine) -> Result<T, String>,
) -> Result<T, String> {
    let (to, lines) = channel();
    let (out, from) = channel();
    let options = Options::new(home, version);
    let thread = std::thread::spawn(move || {
        serve(
            options,
            BufReader::new(Input {
                lines,
                left: Vec::new(),
            }),
            Output {
                lines: out,
                held: Vec::new(),
            },
        )
    });
    let mut engine = Engine { to, from, next: 0 };
    let result = f(&mut engine);
    // The end of its input: the engine finishes what it writes and stops.
    drop(engine);
    let _ = thread.join();
    result
}

/// Show a code and let in the one device that scans it.
pub fn show(home: &Path, version: &str, role: &str) -> Result<(), String> {
    with_engine(home, version, |engine| {
        let start = engine.send("invite.start", Json::obj([("role", Json::str(role))]))?;
        let mut approving = None;
        let mut name = String::new();
        loop {
            match engine.hear()? {
                Said::Reply(id, Ok(shown)) if id == start => {
                    let code = word(Some(&shown), "ticket");
                    if let Some(picture) = kibiina_qr::encode(&code.to_uppercase()) {
                        println!("{}", picture.terminal());
                    }
                    println!("Scan this with the new device, or give it this code:");
                    println!("{code}");
                    println!("It works for ten minutes, on the same Wi-Fi or hotspot.");
                    println!("Waiting. Press Ctrl+C to put the code away.");
                }
                Said::Event(event, p) if event == "pair.request" => {
                    name = text(&p, "device_name");
                    println!();
                    println!("\"{name}\" asks to join as {role}.");
                    println!("Its number:  {}", text(&p, "check_number"));
                    let request =
                        Json::obj([("request_id", Json::str(word(Some(&p), "request_id")))]);
                    if yes("Does the new device show the same number?") {
                        println!("Waiting for the new device to say yes too.");
                        approving = Some(engine.send("invite.approve", request)?);
                    } else {
                        engine.send("invite.refuse", request)?;
                        return Err("nothing was added".into());
                    }
                }
                Said::Event(event, p) if event == "pair.ended" => {
                    let why = word(Some(&p), "why");
                    return Err(plain(match why.as_str() {
                        "expired" => "code.expired",
                        "wrong_number" => "code.wrong_number",
                        _ => "code.refused",
                    }));
                }
                Said::Reply(id, Ok(_)) if Some(id) == approving => {
                    println!("Done. \"{name}\" is in the circle.");
                    return Ok(());
                }
                Said::Reply(id, Err(code)) if id == start || Some(id) == approving => {
                    return Err(plain(&code));
                }
                _ => {}
            }
        }
    })
}

/// Join the circle whose code this is.
pub fn scan(home: &Path, version: &str, code: &str, name: &str) -> Result<(), String> {
    with_engine(home, version, |engine| {
        let start = engine.send(
            "join.start",
            Json::obj([
                ("ticket", Json::str(code)),
                ("device_name", Json::str(name)),
            ]),
        )?;
        loop {
            match engine.hear()? {
                Said::Event(event, p) if event == "pair.check_number" => {
                    println!("This device's number:  {}", text(&p, "check_number"));
                    let same = yes("Does the other device show the same number?");
                    engine.send(
                        "join.confirm",
                        Json::obj([("target", Json::Int(start)), ("same", Json::Bool(same))]),
                    )?;
                    if same {
                        println!("Waiting for the other device to say yes.");
                    }
                }
                Said::Reply(id, Ok(joined)) if id == start => {
                    println!("Joined the circle \"{}\".", text(&joined, "circle_name"));
                    return Ok(());
                }
                Said::Reply(id, Err(code)) if id == start => return Err(plain(&code)),
                _ => {}
            }
        }
    })
}
