//! The fake engine: answers requests from fixtures, so an app can be built and
//! tested before the engine can do the work. It keeps no state, touches no
//! files and uses no network.
//!
//! A scenario is a `.jsonl` file of exchanges. A line with `cmd` starts an
//! exchange; the lines with `re` or `event` after it are what the engine says
//! back. Lines before the first request are said at start. A line
//! `{"wait":"<command>"}` holds the rest of an exchange until the app sends
//! that command, as pairing waits for a person. When a scenario has no
//! exchange for a command, the `everyday` scenario answers.

use std::io::{self, BufRead, Read, Write};
use std::time::Duration;

use crate::contract::{self, Failure, MAX_LINE, Request};
use crate::json::Json;

/// The scenarios built into the program.
pub const SCENARIOS: &[(&str, &str)] = &[
    ("everyday", include_str!("../fixtures/everyday.jsonl")),
    ("first_run", include_str!("../fixtures/first_run.jsonl")),
    ("join", include_str!("../fixtures/join.jsonl")),
    ("restore", include_str!("../fixtures/restore.jsonl")),
    ("trouble", include_str!("../fixtures/trouble.jsonl")),
];

/// One request and what follows it.
#[derive(Debug, Clone)]
pub struct Exchange {
    pub cmd: String,
    pub request: Json,
    pub answers: Vec<Json>,
}

#[derive(Debug, Clone, Default)]
pub struct Scenario {
    /// Said before the first request.
    pub opening: Vec<Json>,
    pub exchanges: Vec<Exchange>,
}

/// Read a scenario. Blank lines and lines starting with `#` are skipped.
pub fn parse_scenario(text: &str) -> Result<Scenario, String> {
    let mut s = Scenario::default();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let v = Json::parse(line).map_err(|e| format!("line {}: {e}", n + 1))?;
        if let Some(cmd) = v.get("cmd").and_then(Json::as_str) {
            s.exchanges.push(Exchange {
                cmd: cmd.to_string(),
                request: v.clone(),
                answers: Vec::new(),
            });
        } else if v.get("re").is_some() || v.get("event").is_some() || v.get("wait").is_some() {
            match s.exchanges.last_mut() {
                Some(x) => x.answers.push(v),
                None => s.opening.push(v),
            }
        } else {
            return Err(format!(
                "line {}: neither a request, a reply nor an event",
                n + 1
            ));
        }
    }
    Ok(s)
}

/// A built in scenario.
pub fn scenario(name: &str) -> Option<Scenario> {
    let (_, text) = SCENARIOS.iter().find(|(n, _)| *n == name)?;
    // The fixtures are checked by a test, so this cannot fail in a release.
    parse_scenario(text).ok()
}

struct Held {
    id: i64,
    until: String,
    rest: Vec<Json>,
}

/// Replays one scenario.
pub struct Fake {
    main: Scenario,
    fallback: Scenario,
    /// How often each command was asked, to walk through repeated exchanges.
    asked: std::collections::BTreeMap<String, usize>,
    /// The rest of an exchange that waits for another command.
    held: Option<Held>,
    /// Wait between lines, so a screen shows progress.
    pub delay: Duration,
}

impl Fake {
    pub fn new(main: Scenario) -> Self {
        Self {
            main,
            fallback: scenario("everyday").unwrap_or_default(),
            asked: std::collections::BTreeMap::new(),
            held: None,
            delay: Duration::ZERO,
        }
    }

    /// What is said before the first request.
    pub fn opening(&self) -> &[Json] {
        if self.main.opening.is_empty() {
            &self.fallback.opening
        } else {
            &self.main.opening
        }
    }

    /// The lines that answer one request line, and whether to stop after them.
    pub fn answer(&mut self, line: &str) -> (Vec<Json>, bool) {
        let request = match contract::parse_request(line) {
            Ok(r) => r,
            Err((id, f)) => return (vec![contract::failed(id, &f)], false),
        };
        let fail = |f: Failure| (vec![contract::failed(Some(request.id), &f)], false);
        let Some(command) = contract::command(&request.cmd) else {
            return fail(Failure::new("request.unknown_command"));
        };
        if let Err(param) = contract::check(command.params, &request.params, true) {
            return fail(Failure::with(
                "request.bad_params",
                "param",
                Json::Str(param),
            ));
        }
        // Cancelling what is held answers it, as the engine would.
        if request.cmd == "engine.cancel" {
            let target = request.params.get("target").and_then(Json::as_int);
            if let Some(held) = self.held.take_if(|h| Some(h.id) == target) {
                let found = Json::obj([("found", Json::Bool(true))]);
                let out = vec![
                    contract::reply(request.id, found),
                    contract::failed(Some(held.id), &Failure::new("cancelled")),
                ];
                return (out, false);
            }
        }
        // The word list is real, so suggestions work.
        if request.cmd == "words.list" {
            let words = kibiina_backup::words::all()
                .into_iter()
                .map(Json::str)
                .collect();
            let result = Json::obj([("words", Json::Arr(words))]);
            return (vec![contract::reply(request.id, result)], false);
        }
        let mut answers = self.replay(&request);
        let released = self.held.take_if(|h| h.until == request.cmd);
        if let Some(at) = answers.iter().position(|a| a.get("wait").is_some()) {
            let rest = answers.split_off(at);
            let until = rest[0]
                .get("wait")
                .and_then(Json::as_str)
                .unwrap_or_default();
            self.held = Some(Held {
                id: request.id,
                until: until.to_string(),
                rest: rest[1..].to_vec(),
            });
        }
        if let Some(held) = released {
            answers.extend(held.rest);
        }
        (answers, request.cmd == "engine.shutdown")
    }

    fn replay(&mut self, request: &Request) -> Vec<Json> {
        let count = self.asked.entry(request.cmd.clone()).or_insert(0);
        let nth = *count;
        *count += 1;
        let pick = |s: &Scenario| {
            let all: Vec<&Exchange> = s
                .exchanges
                .iter()
                .filter(|x| x.cmd == request.cmd)
                .collect();
            all.get(nth)
                .or_else(|| all.last())
                .map(|x| x.answers.clone())
        };
        let Some(mut answers) = pick(&self.main).or_else(|| pick(&self.fallback)) else {
            return vec![contract::failed(
                Some(request.id),
                &Failure::new("not_built"),
            )];
        };
        for line in &mut answers {
            address(line, request.id);
        }
        answers
    }

    /// Serve requests from `input` until it ends or `engine.shutdown`.
    pub fn serve(&mut self, mut input: impl BufRead, mut output: impl Write) -> io::Result<()> {
        for line in self.opening() {
            writeln!(output, "{line}")?;
        }
        output.flush()?;
        while let Some(line) = read_line(&mut input)? {
            let (answers, stop) = match line {
                Line::Text(t) if t.trim().is_empty() => continue,
                Line::Text(t) => self.answer(&t),
                Line::TooLong => (
                    vec![contract::failed(None, &Failure::new("request.too_long"))],
                    false,
                ),
                Line::NotText => (
                    vec![contract::failed(None, &Failure::new("request.bad"))],
                    false,
                ),
            };
            for a in answers {
                if !self.delay.is_zero() {
                    std::thread::sleep(self.delay);
                }
                writeln!(output, "{a}")?;
                output.flush()?;
            }
            if stop {
                break;
            }
        }
        Ok(())
    }
}

/// Point a fixture line at the request being answered.
fn address(line: &mut Json, id: i64) {
    if line.get("re").is_some() {
        line.set("re", Json::Int(id));
    }
    if let Some(params) = line.get("params") {
        if params.get("for").is_some() {
            let mut params = params.clone();
            params.set("for", Json::Int(id));
            line.set("params", params);
        }
    }
}

/// One line from the pipe.
enum Line {
    Text(String),
    TooLong,
    NotText,
}

/// Read one line without ever holding more than [`MAX_LINE`] of it.
fn read_line(input: &mut impl BufRead) -> io::Result<Option<Line>> {
    let mut buf = Vec::new();
    let limit = MAX_LINE as u64 + 2;
    if input.by_ref().take(limit).read_until(b'\n', &mut buf)? == 0 {
        return Ok(None);
    }
    let ended = buf.last() == Some(&b'\n');
    if ended {
        buf.pop();
    }
    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    if buf.len() > MAX_LINE {
        if !ended {
            skip_line(input)?;
        }
        return Ok(Some(Line::TooLong));
    }
    Ok(Some(match String::from_utf8(buf) {
        Ok(s) => Line::Text(s),
        Err(_) => Line::NotText,
    }))
}

fn skip_line(input: &mut impl BufRead) -> io::Result<()> {
    loop {
        let chunk = input.fill_buf()?;
        if chunk.is_empty() {
            return Ok(());
        }
        match chunk.iter().position(|b| *b == b'\n') {
            Some(at) => {
                input.consume(at + 1);
                return Ok(());
            }
            None => {
                let n = chunk.len();
                input.consume(n);
            }
        }
    }
}
