//! The box a circle app runs in inside the Kibiina app (ADR-0058).
//!
//! The same server as `serve.rs`, with a stricter page policy (no network but
//! the server that sent the page), no service worker, and a bridge to the
//! app's own records. A page proves the Kibiina app opened it: the address it
//! was opened with carries a one-time ticket, which the page swaps for a key
//! that every call must show. Another program on the device can reach the port
//! and read the app's public files, and nothing else.
//!
//! ```text
//! POST /.kibiina/session   X-Kibiina-Ticket: <hex>      -> the key, once
//! POST /.kibiina/call      X-Kibiina-Key: <hex>
//!                          X-Kibiina-Call: me|list|add  body and answer JSON
//! ```

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use kibiina_core::crypto::{Entropy, Hasher};
use kibiina_core::hex;
use kibiina_crypto::{OsEntropy, Suite};

/// What answers the page's calls. The engine implements it.
pub trait Bridge: Send + Sync {
    /// `call` is `me`, `list` or `add`. Returns an HTTP status and a JSON body.
    fn call(&self, call: &str, body: &[u8]) -> (u16, String);
}

/// How long an address from `apps.open` can be used.
const TICKET_LIFE: Duration = Duration::from_secs(120);
/// Tickets waiting and tabs open at once. The oldest goes first.
const MOST: usize = 8;
/// The most a call may send. One record is far smaller.
pub(super) const MAX_BODY: usize = 128 << 10;

/// The policy of a sandboxed page: nothing from anywhere but its own server,
/// no frames, no plugins, no WebRTC, no inline script or `eval`.
pub(super) const CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; \
style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; \
media-src 'self' data: blob:; connect-src 'self'; worker-src 'self'; frame-src 'none'; \
object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'; webrtc 'block'";

/// More headers a sandboxed answer carries.
pub(super) const HEADERS: [(&str, &str); 3] = [
    ("Content-Security-Policy", CSP),
    ("X-DNS-Prefetch-Control", "off"),
    (
        "Permissions-Policy",
        "camera=(), microphone=(), geolocation=(), payment=(), usb=(), serial=(), bluetooth=()",
    ),
];

type Digest = [u8; 32];

#[derive(Default)]
struct Door {
    tickets: Vec<(Digest, Instant)>,
    keys: Vec<Digest>,
}

/// One app's box: what answers it and who may ask.
pub struct Sandbox {
    bridge: Box<dyn Bridge>,
    door: Mutex<Door>,
}

/// Secrets are kept and compared as hashes, so that how long a comparison
/// takes tells nothing about the secret.
fn digest(secret: &str) -> Digest {
    Suite::default()
        .hasher
        .hash("circle/v0/app-session", &[secret.as_bytes()])
}

fn secret() -> String {
    let mut b = [0u8; 32];
    OsEntropy.fill(&mut b);
    hex::encode(&b)
}

impl Sandbox {
    pub fn new(bridge: Box<dyn Bridge>) -> Arc<Self> {
        Arc::new(Self {
            bridge,
            door: Mutex::new(Door::default()),
        })
    }

    fn door(&self) -> std::sync::MutexGuard<'_, Door> {
        self.door.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A new one-time ticket, for one opening.
    pub fn ticket(&self) -> String {
        let t = secret();
        let mut door = self.door();
        door.tickets.retain(|(_, at)| at.elapsed() < TICKET_LIFE);
        if door.tickets.len() >= MOST {
            door.tickets.remove(0);
        }
        door.tickets.push((digest(&t), Instant::now()));
        t
    }

    /// Forget every ticket and key: a page left open can ask for nothing more
    /// until the person opens the app again.
    pub fn shut(&self) {
        *self.door() = Door::default();
    }

    /// Swap a ticket for a key. A ticket works once.
    pub(super) fn open(&self, ticket: &str) -> Option<String> {
        let want = digest(ticket);
        let mut door = self.door();
        let at = door
            .tickets
            .iter()
            .position(|(t, at)| *t == want && at.elapsed() < TICKET_LIFE)?;
        door.tickets.remove(at);
        let key = secret();
        if door.keys.len() >= MOST {
            door.keys.remove(0);
        }
        door.keys.push(digest(&key));
        Some(key)
    }

    pub(super) fn knows(&self, key: &str) -> bool {
        let want = digest(key);
        self.door().keys.contains(&want)
    }

    pub(super) fn call(&self, call: &str, body: &[u8]) -> (u16, String) {
        match call {
            "me" | "list" | "add" => self.bridge.call(call, body),
            _ => (404, r#"{"code":"app.unknown_call"}"#.to_string()),
        }
    }
}

/// `kibiina-start.js` inside the box: `window.kibiina` for the app's records,
/// and `kibiinaStarted()` as `app serve` gives it (ADR-0048). The release id is
/// hex, so it needs no quoting.
pub(super) fn start_script(release: &str) -> String {
    format!(
        r#"// Made by Kibiina for one release.
(function () {{
  var found = /^#kibiina=([0-9a-f]{{64}})$/.exec(location.hash);
  var key = sessionStorage.getItem("kibiina.key") || "";
  var ready = Promise.resolve(key);
  if (found) {{
    history.replaceState(null, "", location.pathname + location.search);
    ready = fetch("/.kibiina/session", {{ method: "POST", headers: {{ "X-Kibiina-Ticket": found[1] }} }})
      .then(function (r) {{ return r.ok ? r.text() : ""; }})
      .then(function (k) {{
        if (k) {{ sessionStorage.setItem("kibiina.key", k); key = k; }}
        return key;
      }});
  }}
  function call(what, args) {{
    return ready.then(function (k) {{
      return fetch("/.kibiina/call", {{
        method: "POST",
        headers: {{ "X-Kibiina-Key": k, "X-Kibiina-Call": what }},
        body: JSON.stringify(args || {{}})
      }});
    }}).then(function (r) {{
      return r.json().then(function (answer) {{
        if (r.ok) return answer;
        var error = new Error(answer.code);
        error.code = answer.code;
        throw error;
      }});
    }});
  }}
  window.kibiina = {{
    me: function () {{ return call("me"); }},
    list: function (options) {{ return call("list", options); }},
    add: function (record) {{ return call("add", record); }}
  }};
  window.kibiinaStarted = function () {{
    return ready.then(function (k) {{
      return fetch("/.kibiina/started", {{
        method: "POST",
        headers: {{ "X-Kibiina-Release": "{release}", "X-Kibiina-Key": k }}
      }});
    }}).catch(function () {{}});
  }};
}})();
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo;
    impl Bridge for Echo {
        fn call(&self, call: &str, _: &[u8]) -> (u16, String) {
            (200, format!("\"{call}\""))
        }
    }

    #[test]
    fn shutting_the_box_ends_every_ticket_and_key() {
        let b = Sandbox::new(Box::new(Echo));
        let key = b.open(&b.ticket()).unwrap();
        let waiting = b.ticket();
        b.shut();
        assert!(!b.knows(&key));
        assert!(b.open(&waiting).is_none());
        let again = b.open(&b.ticket()).unwrap();
        assert!(b.knows(&again));
    }

    #[test]
    fn a_ticket_works_once_and_a_key_is_not_a_ticket() {
        let s = Sandbox::new(Box::new(Echo));
        let t = s.ticket();
        let key = s.open(&t).unwrap();
        assert!(s.open(&t).is_none(), "a ticket works once");
        assert!(s.knows(&key));
        assert!(!s.knows(&t));
        assert!(s.open(&key).is_none());
        assert!(!s.knows(""));
        assert_eq!(s.call("add", b"").0, 200);
        assert_eq!(s.call("words", b"").0, 404);
    }

    #[test]
    fn only_so_many_wait_or_are_open_at_once() {
        let s = Sandbox::new(Box::new(Echo));
        let first = s.ticket();
        for _ in 0..MOST {
            s.ticket();
        }
        assert!(s.open(&first).is_none(), "the oldest ticket went");
        let first_key = s.open(&s.ticket()).unwrap();
        for _ in 0..MOST {
            s.open(&s.ticket()).unwrap();
        }
        assert!(!s.knows(&first_key));
    }
}
