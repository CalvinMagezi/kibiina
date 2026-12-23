//! The fixtures, the fake engine and the contract page all agree with the
//! contract tables. A real engine can be held to the same fixtures (T2).

use std::collections::BTreeSet;
use std::io::BufReader;

use kibiina_engine::contract::{self, ATTENTION, COMMANDS, EVENTS, STEPS};
use kibiina_engine::fake::{self, Fake, SCENARIOS, Scenario};
use kibiina_engine::json::Json;
use kibiina_engine::reference;

fn str_of<'a>(v: &'a Json, key: &str) -> &'a str {
    v.get(key).and_then(Json::as_str).unwrap_or_default()
}

/// Check one line the engine wrote, and name the event or command it shows.
fn check_output(line: &Json, cmd: Option<&str>, at: &str) {
    assert_eq!(
        line.get("v").and_then(Json::as_int),
        Some(1),
        "{at}: {line}"
    );
    if line.get("event").is_some() {
        let name = str_of(line, "event");
        let event = contract::event(name).unwrap_or_else(|| panic!("{at}: no event {name}"));
        let params = line
            .get("params")
            .unwrap_or_else(|| panic!("{at}: no params"));
        contract::check(event.params, params, true)
            .unwrap_or_else(|p| panic!("{at}: {name}: bad {p}: {line}"));
        if name == "progress" {
            let step = str_of(params, "step");
            assert!(STEPS.contains(&step), "{at}: unknown step {step}");
        }
        if name.starts_with("attention.") {
            let code = str_of(params, "code");
            assert!(ATTENTION.contains(&code), "{at}: unknown attention {code}");
        }
        return;
    }
    assert!(
        line.get("re").is_some(),
        "{at}: not a reply or event: {line}"
    );
    match line.get("ok").and_then(Json::as_bool) {
        Some(true) => {
            let cmd = cmd.unwrap_or_else(|| panic!("{at}: a reply before any request"));
            let command = contract::command(cmd).unwrap_or_else(|| panic!("{at}: no {cmd}"));
            let result = line
                .get("result")
                .unwrap_or_else(|| panic!("{at}: no result"));
            contract::check(command.result, result, true)
                .unwrap_or_else(|p| panic!("{at}: {cmd}: bad {p}: {line}"));
            if cmd == "circle.status" {
                if let Some(Json::Arr(reasons)) = result.get("reasons") {
                    for r in reasons {
                        let code = r.as_str().unwrap_or_default();
                        assert!(ATTENTION.contains(&code), "{at}: unknown reason {code}");
                    }
                }
            }
        }
        Some(false) => {
            let error = line
                .get("error")
                .unwrap_or_else(|| panic!("{at}: no error"));
            let code = str_of(error, "code");
            let known = contract::error_code(code).unwrap_or_else(|| panic!("{at}: {code}"));
            let Some(Json::Obj(params)) = error.get("params") else {
                panic!("{at}: {code} has no params");
            };
            let names: Vec<&str> = params.iter().map(|(k, _)| k.as_str()).collect();
            assert_eq!(names, known.params, "{at}: {code}");
        }
        None => panic!("{at}: a reply says whether it worked: {line}"),
    }
}

fn scenarios() -> Vec<(&'static str, Scenario)> {
    SCENARIOS
        .iter()
        .map(|(name, text)| (*name, fake::parse_scenario(text).unwrap()))
        .collect()
}

#[test]
fn every_fixture_follows_the_contract() {
    let mut events = BTreeSet::new();
    let mut worked = BTreeSet::new();
    for (name, s) in scenarios() {
        assert!(!s.opening.is_empty(), "{name}: engine.ready comes first");
        for line in &s.opening {
            assert_eq!(str_of(line, "event"), "engine.ready", "{name}");
            check_output(line, None, name);
        }
        for (i, x) in s.exchanges.iter().enumerate() {
            let at = format!("{name}, {} (exchange {})", x.cmd, i + 1);
            let request = contract::parse_request(&x.request.to_string())
                .unwrap_or_else(|(_, f)| panic!("{at}: {}", f.code));
            let command = contract::command(&request.cmd).unwrap_or_else(|| panic!("{at}"));
            contract::check(command.params, &request.params, true)
                .unwrap_or_else(|p| panic!("{at}: bad param {p}"));
            let mut replies = 0;
            for line in &x.answers {
                if let Some(until) = line.get("wait").and_then(Json::as_str) {
                    assert!(contract::command(until).is_some(), "{at}: wait {until}");
                    continue;
                }
                check_output(line, Some(&x.cmd), &at);
                if let Some(e) = line.get("event").and_then(Json::as_str) {
                    events.insert(e.to_string());
                    let params = line.get("params").unwrap();
                    if let Some(id) = params.get("for").and_then(Json::as_int) {
                        assert_eq!(id, request.id, "{at}: {e} points elsewhere");
                        assert!(command.events.contains(&e), "{at}: {e} is not listed");
                    }
                }
                if line.get("re").is_some() {
                    replies += 1;
                    assert_eq!(
                        line.get("re").and_then(Json::as_int),
                        Some(request.id),
                        "{at}"
                    );
                    if line.get("ok") == Some(&Json::Bool(true)) {
                        worked.insert(x.cmd.clone());
                    }
                }
            }
            assert_eq!(replies, 1, "{at}: exactly one reply");
        }
    }
    for c in COMMANDS {
        assert!(
            worked.contains(c.name),
            "no fixture shows {} working",
            c.name
        );
    }
    for e in EVENTS {
        assert!(
            events.contains(e.name) || e.name == "engine.ready",
            "no fixture shows the event {}",
            e.name
        );
    }
}

/// Run the fake over lines of input and give back the lines it wrote.
fn talk(scenario: &str, input: &[String]) -> Vec<Json> {
    let mut f = Fake::new(fake::scenario(scenario).unwrap());
    let mut out = Vec::new();
    let text = input.join("\n") + "\n";
    f.serve(BufReader::new(text.as_bytes()), &mut out).unwrap();
    String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| Json::parse(l).unwrap())
        .collect()
}

fn request(id: i64, cmd: &str, params: &str) -> String {
    format!(r#"{{"v":1,"id":{id},"cmd":"{cmd}","params":{params}}}"#)
}

fn error_of(line: &Json) -> &str {
    line.get("error").map_or("", |e| str_of(e, "code"))
}

#[test]
fn the_fake_answers_with_the_ids_it_was_given() {
    for (name, s) in scenarios() {
        let input: Vec<String> = s
            .exchanges
            .iter()
            .enumerate()
            .map(|(i, x)| {
                let mut r = x.request.clone();
                r.set("id", Json::Int(1000 + i as i64));
                r.to_string()
            })
            .collect();
        let out = talk(name, &input);
        let answered: BTreeSet<i64> = out
            .iter()
            .filter_map(|l| l.get("re").and_then(Json::as_int))
            .collect();
        for line in &out {
            if let Some(id) = line.get("params").and_then(|p| p.get("for")) {
                assert!(id.as_int().unwrap() >= 1000, "{name}: {line}");
            }
        }
        // `join.start` in the join scenario waits for `join.confirm`, so every
        // request is answered only once both are sent. They are.
        let shut = s.exchanges.iter().any(|x| x.cmd == "engine.shutdown");
        assert_eq!(answered.len(), input.len(), "{name}, shutdown: {shut}");
    }
}

#[test]
fn pairing_waits_for_the_person() {
    let out = talk(
        "join",
        &[
            request(7, "join.start", r#"{"ticket":"t","device_name":"Phone"}"#),
            request(8, "join.confirm", r#"{"target":7,"same":true}"#),
        ],
    );
    let lines: Vec<String> = out.iter().map(Json::to_string).collect();
    let at = |what: &str| lines.iter().position(|l| l.contains(what)).unwrap();
    assert!(at("pair.check_number") < at(r#""re":8"#));
    assert!(at(r#""re":8"#) < at(r#""re":7"#), "{lines:#?}");

    // Without the confirmation the join is still open, and can be cancelled.
    let out = talk(
        "join",
        &[
            request(7, "join.start", r#"{"ticket":"t","device_name":"Phone"}"#),
            request(8, "engine.cancel", r#"{"target":7}"#),
        ],
    );
    let last = out.last().unwrap();
    assert_eq!(last.get("re").and_then(Json::as_int), Some(7));
    assert_eq!(error_of(last), "cancelled");
}

#[test]
fn the_fake_refuses_what_an_engine_would_refuse() {
    let out = talk(
        "everyday",
        &[
            "not json".to_string(),
            request(1, "cows.count", "{}"),
            request(2, "devices.set_role", r#"{"device_id":"a","role":"boss"}"#),
            r#"{"v":9,"id":3,"cmd":"circle.status"}"#.to_string(),
            "x".repeat(contract::MAX_LINE + 10),
            request(4, "circle.status", "{}"),
            request(5, "engine.shutdown", "{}"),
            request(6, "circle.status", "{}"),
        ],
    );
    let codes: Vec<&str> = out.iter().skip(1).map(error_of).collect();
    assert_eq!(
        codes,
        [
            "request.bad",
            "request.unknown_command",
            "request.bad_params",
            "protocol.unsupported",
            "request.too_long",
            "",
            "",
        ],
        "nothing is read after shutdown"
    );
}

#[test]
fn the_word_list_is_whole() {
    let out = talk("everyday", &[request(1, "words.list", "{}")]);
    let Some(Json::Arr(words)) = out.last().unwrap().get("result").unwrap().get("words") else {
        panic!("no words");
    };
    assert_eq!(words.len(), 2048);
}

#[test]
fn the_contract_page_says_what_the_code_says() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/app/ENGINE_CONTRACT.md"
    );
    let page = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let (head, rest) = page.split_once(reference::BEGIN).expect("the begin marker");
    let (_, tail) = rest.split_once(reference::END).expect("the end marker");
    let want = format!(
        "{head}{}\n\n{}\n{}{tail}",
        reference::BEGIN,
        reference::tables().trim_end(),
        reference::END
    );
    if std::env::var_os("KIBIINA_UPDATE_DOCS").is_some() {
        std::fs::write(path, &want).unwrap();
        return;
    }
    assert!(
        page == want,
        "docs/app/ENGINE_CONTRACT.md is behind the contract. Run: \
         KIBIINA_UPDATE_DOCS=1 cargo test -p kibiina-engine"
    );
}
