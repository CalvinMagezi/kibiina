//! The window's side of the pipe: number requests, and match each reply to what
//! it was asked for.

use std::collections::BTreeMap;

use kibiina_engine::json::Json;

use crate::relay;

/// What came in on the window's input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming<T> {
    /// A word from the tray: `{"host":"..."}`.
    Host(Json),
    /// The answer to a request, with the tag it was sent with. `Err` holds the
    /// error code and its params.
    Reply {
        id: i64,
        tag: T,
        result: Result<Json, (String, Json)>,
    },
    /// Progress and other events. `tag` is set when it belongs to a request
    /// still waiting.
    Event {
        name: String,
        params: Json,
        tag: Option<T>,
    },
}

#[derive(Debug)]
pub struct Client<T> {
    next: i64,
    waiting: BTreeMap<i64, T>,
}

impl<T: Clone + PartialEq> Client<T> {
    pub fn new(id_base: i64) -> Self {
        Self {
            next: id_base,
            waiting: BTreeMap::new(),
        }
    }

    /// The line to write for a request, and its id.
    pub fn request(&mut self, cmd: &str, params: Json, tag: T) -> (i64, String) {
        self.next += 1;
        self.waiting.insert(self.next, tag);
        (self.next, relay::request(self.next, cmd, params))
    }

    pub fn is_waiting_for(&self, tag: &T) -> bool {
        self.waiting.values().any(|t| t == tag)
    }

    /// Read one line. `None` for noise and for replies nobody waits for.
    pub fn take(&mut self, line: &str) -> Option<Incoming<T>> {
        let v = Json::parse(line).ok()?;
        if v.get("host").is_some() {
            return Some(Incoming::Host(v));
        }
        let empty = || Json::Obj(Vec::new());
        if let Some(id) = v.get("re").and_then(Json::as_int) {
            let tag = self.waiting.remove(&id)?;
            let result = if v.get("ok").and_then(Json::as_bool) == Some(true) {
                Ok(v.get("result").cloned().unwrap_or_else(empty))
            } else {
                let error = v.get("error");
                Err((
                    error
                        .and_then(|e| e.get("code"))
                        .and_then(Json::as_str)
                        .unwrap_or("internal")
                        .to_string(),
                    error
                        .and_then(|e| e.get("params"))
                        .cloned()
                        .unwrap_or_else(empty),
                ))
            };
            return Some(Incoming::Reply { id, tag, result });
        }
        let name = v.get("event").and_then(Json::as_str)?.to_string();
        let params = v.get("params").cloned().unwrap_or_else(empty);
        let tag = params
            .get("for")
            .and_then(Json::as_int)
            .and_then(|id| self.waiting.get(&id).cloned());
        Some(Incoming::Event { name, params, tag })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_find_their_question_and_strangers_are_dropped() {
        let mut c: Client<u8> = Client::new(1000);
        let (id, line) = c.request("records.list", Json::Obj(Vec::new()), 7);
        assert_eq!(id, 1001);
        assert!(line.contains(r#""id":1001"#));
        let progress = r#"{"v":1,"event":"progress","params":{"for":1001,"step":"fetch"}}"#;
        assert!(matches!(
            c.take(progress),
            Some(Incoming::Event { tag: Some(7), .. })
        ));
        assert_eq!(c.take(r#"{"v":1,"re":5,"ok":true,"result":{}}"#), None);
        let failed = r#"{"v":1,"re":1001,"ok":false,"error":{"code":"disk.full","params":{"needed_bytes":5}}}"#;
        let Some(Incoming::Reply {
            tag: 7,
            result: Err((code, _)),
            ..
        }) = c.take(failed)
        else {
            panic!("no reply")
        };
        assert_eq!(code, "disk.full");
        assert!(!c.is_waiting_for(&7));
        assert_eq!(c.take("window drawn"), None);
    }
}
