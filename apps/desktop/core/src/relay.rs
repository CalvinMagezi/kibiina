//! One engine, two askers: the tray and its window. Their request ids are kept
//! apart, so each gets its own replies and no line is rewritten.
//!
//! Lines carry secrets (words, codes, record text). Nothing here logs one.

use kibiina_engine::contract::PROTOCOL;
use kibiina_engine::json::Json;

/// The tray's ids start here. A window's stay below.
pub const TRAY_IDS: i64 = 1 << 40;

/// Each window gets this many ids, so a long command of a closed window never
/// shares an id with one of the next.
pub const WINDOW_SPAN: i64 = 1_000_000;

/// Who an engine line is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum To {
    Tray,
    Window,
    Both,
}

/// Which side an engine line goes to.
pub fn route(line: &Json) -> To {
    let by_id = |id: i64| if id >= TRAY_IDS { To::Tray } else { To::Window };
    if let Some(re) = line.get("re") {
        // A reply with no id answers a line that could not be read: ours are
        // all made by us, so only a window can have sent one.
        return re.as_int().map_or(To::Window, by_id);
    }
    line.get("params")
        .and_then(|p| p.get("for"))
        .and_then(Json::as_int)
        .map_or(To::Both, by_id)
}

/// What a line from the window is.
#[derive(Debug, PartialEq, Eq)]
pub enum FromWindow {
    /// A request to pass to the engine as it is.
    Engine,
    /// A word to the tray itself: `{"host":"..."}`.
    Host(Json),
    /// A request the window may not make. Answer it with this line.
    Refused(String),
    /// Not a message. Dropped.
    Noise,
}

/// Commands only the tray sends: they decide whether the engine lives and
/// which key it holds.
const TRAY_ONLY: &[&str] = &["engine.unlock", "engine.shutdown"];

pub fn from_window(line: &str) -> FromWindow {
    let Ok(v) = Json::parse(line) else {
        return FromWindow::Noise;
    };
    if v.get("host").is_some() {
        return FromWindow::Host(v);
    }
    let id = v.get("id").and_then(Json::as_int);
    let cmd = v.get("cmd").and_then(Json::as_str);
    match (id, cmd) {
        (Some(id), Some(cmd)) if (1..TRAY_IDS).contains(&id) => {
            if TRAY_ONLY.contains(&cmd) {
                FromWindow::Refused(refusal(id))
            } else {
                FromWindow::Engine
            }
        }
        _ => FromWindow::Noise,
    }
}

fn refusal(id: i64) -> String {
    Json::obj([
        ("v", Json::Int(PROTOCOL)),
        ("re", Json::Int(id)),
        ("ok", Json::Bool(false)),
        (
            "error",
            Json::obj([
                ("code", Json::str("request.bad")),
                ("params", Json::Obj(Vec::new())),
            ]),
        ),
    ])
    .to_string()
}

/// An object whose length is not known when the code is written.
pub fn object(fields: Vec<(&str, Json)>) -> Json {
    Json::Obj(
        fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    )
}

/// One request line.
pub fn request(id: i64, cmd: &str, params: Json) -> String {
    Json::obj([
        ("v", Json::Int(PROTOCOL)),
        ("id", Json::Int(id)),
        ("cmd", Json::str(cmd)),
        ("params", params),
    ])
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to(line: &str) -> To {
        route(&Json::parse(line).unwrap())
    }

    #[test]
    fn replies_and_progress_go_to_who_asked_and_events_to_both() {
        let mine = TRAY_IDS + 1;
        assert_eq!(to(&format!(r#"{{"v":1,"re":{mine},"ok":true}}"#)), To::Tray);
        assert_eq!(to(r#"{"v":1,"re":7,"ok":true}"#), To::Window);
        assert_eq!(to(r#"{"v":1,"re":null,"ok":false}"#), To::Window);
        assert_eq!(
            to(&format!(
                r#"{{"v":1,"event":"progress","params":{{"for":{mine}}}}}"#
            )),
            To::Tray
        );
        assert_eq!(
            to(r#"{"v":1,"event":"status.changed","params":{}}"#),
            To::Both
        );
    }

    #[test]
    fn a_window_cannot_stop_or_unlock_the_engine_or_borrow_a_tray_id() {
        assert_eq!(
            from_window(&request(1, "records.list", Json::Obj(Vec::new()))),
            FromWindow::Engine
        );
        for cmd in TRAY_ONLY {
            let line = request(3, cmd, Json::Obj(Vec::new()));
            assert!(matches!(from_window(&line), FromWindow::Refused(_)));
        }
        let high = request(TRAY_IDS, "records.list", Json::Obj(Vec::new()));
        assert_eq!(from_window(&high), FromWindow::Noise);
        assert_eq!(from_window("window drawn"), FromWindow::Noise);
        assert!(matches!(
            from_window(r#"{"host":"quit"}"#),
            FromWindow::Host(_)
        ));
    }
}
