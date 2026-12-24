//! Sealed circle apps (ADR-0068): the app's code runs in a web worker, which
//! has no window. No WebRTC, no links, no navigation, no DNS prefetch exist
//! there, and the worker's page policy shuts the rest. The window shows our
//! own small page, which draws what the app asks for as plain text and fields.
//!
//! This holds on old web views and on browsers that do not know the newer
//! `webrtc` page rule (G-845), which is why it is not a matter of policy
//! words alone.

/// The policy of the page the person sees. It runs only our two scripts.
pub(super) const HOST_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
connect-src 'self'; worker-src 'self'; child-src 'self'; base-uri 'none'; \
form-action 'none'; frame-ancestors 'none'";

/// The policy of every file of a sealed app, and of the worker that runs it.
/// It may read the app's own files and nothing else.
pub(super) const APP_CSP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; \
connect-src 'self'; frame-ancestors 'none'";

/// Where our files live. A release cannot hold names under it: ours win.
const HOST_JS: &str = ".kibiina/host.js";
const HOST_CSS: &str = ".kibiina/host.css";
const WORKER_JS: &str = ".kibiina/worker.js";

/// One of our own files: its bytes, content type and page policy.
pub(super) struct Made {
    pub body: String,
    pub kind: &'static str,
    pub policy: &'static str,
}

/// What the shell itself serves for a sealed app, if `path` is one of ours.
pub(super) fn shell_file(path: &str, release: &str, entry: &str) -> Option<Made> {
    let made = |body, kind, policy| Some(Made { body, kind, policy });
    match path {
        "" | "index.html" => made(PAGE.to_string(), "text/html; charset=utf-8", HOST_CSP),
        HOST_JS => made(
            HOST.replace("@RELEASE@", release),
            "text/javascript; charset=utf-8",
            HOST_CSP,
        ),
        HOST_CSS => made(CSS.to_string(), "text/css; charset=utf-8", HOST_CSP),
        // The worker takes its policy from this answer, so it gets the app's.
        WORKER_JS => made(
            WORKER.replace("@ENTRY@", &in_a_script(entry)),
            "text/javascript; charset=utf-8",
            APP_CSP,
        ),
        _ => None,
    }
}

/// The content type of an app's file. Nothing of the app may ever run in a
/// window, so a page or a drawing is only text.
pub(super) fn app_content_type(usual: &str) -> &str {
    if usual.starts_with("text/html") || usual == "image/svg+xml" {
        "text/plain; charset=utf-8"
    } else {
        usual
    }
}

/// A path as it may stand inside quotes in our script.
fn in_a_script(path: &str) -> String {
    path.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-' | b'/' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

const PAGE: &str = r#"<!doctype html>
<html>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Kibiina app</title>
<link rel="stylesheet" href="/.kibiina/host.css">
</head>
<body>
<p id="said" role="alert"></p>
<main id="app" aria-busy="true"></main>
<script src="/.kibiina/host.js"></script>
</body>
</html>
"#;

const CSS: &str = "body{font:1.05rem/1.45 system-ui,sans-serif;margin:0 auto;max-width:34rem;\
padding:1rem;color:#111;background:#fff}h1{font-size:1.4rem;margin:.2rem 0 .8rem}\
label{display:block;margin:.6rem 0}input,select,button{font:inherit;width:100%;box-sizing:border-box;\
padding:.6rem;margin-top:.2rem;border:1px solid #777;border-radius:.4rem}button{margin-top:.6rem;\
font-weight:600;background:#f2f2f2}ul{list-style:none;padding:0}li{border-bottom:1px solid #ddd;\
padding:.5rem 0}small{display:block;color:#555}#said:empty{display:none}\
.big{font-size:1.25rem;font-weight:600}\
@media (prefers-color-scheme:dark){body{color:#eee;background:#111}input,select,button\
{color:#eee;background:#222}small{color:#aaa}li{border-color:#333}}";

/// The page the person sees. It trusts nothing the app sends: every word is
/// set as text, every list and field is counted and cut, and no address, style
/// or HTML from the app is ever used. Written for old web views (no `?.`, no
/// arrow functions, no `replaceChildren`).
const HOST: &str = r##"// Made by Kibiina. Draws a sealed app (ADR-0068).
(function () {
  "use strict";
  var MOST = 200, LONG = 2000, FIELDS = 20;
  var lg = (navigator.language || "").slice(0, 2) === "lg";
  var words = lg
    ? { closed: "Puloguramu eno giggulire munda mu Kibiina.", broke: "Waliwo ekikyamu. Giggalewo ogiddemu." }
    : { closed: "Open this app from inside Kibiina.", broke: "Something went wrong. Close this and open the app again." };
  var app = document.getElementById("app");
  var said = document.getElementById("said");
  var key = sessionStorage.getItem("kibiina.key") || "";
  var drawn = [];
  var shown = false;
  var worker = null;

  function fail(why) {
    said.textContent = words[why];
    app.removeAttribute("aria-busy");
  }
  function cut(v, most) {
    return (typeof v === "string" || typeof v === "number") ? String(v).slice(0, most || LONG) : "";
  }
  function list(v, most) {
    return Array.isArray(v) ? v.slice(0, most) : [];
  }
  function el(name, text, cls) {
    var e = document.createElement(name);
    if (text !== undefined) e.textContent = text;
    if (cls) e.className = cls;
    return e;
  }

  function field(f) {
    var label = el("label", cut(f.label, 80));
    var kind = f.kind;
    var input = el(kind === "choice" ? "select" : "input");
    input.setAttribute("data-field", cut(f.id, 40));
    if (kind === "choice") {
      list(f.choices, MOST).forEach(function (c) {
        input.appendChild(el("option", cut(c, 80)));
      });
    } else {
      input.type = kind === "date" ? "date" : "text";
      if (kind === "number") input.setAttribute("inputmode", "decimal");
      input.setAttribute("autocomplete", "off");
      input.maxLength = Math.min(Number(f.max) > 0 ? Number(f.max) : 200, LONG);
    }
    if (f.required === true) input.required = true;
    if (f.value !== undefined) input.value = cut(f.value);
    label.appendChild(input);
    return label;
  }

  function press(id, values) {
    worker.postMessage({ k: "do", id: id, values: values });
  }

  function build(block) {
    var type = block.type;
    if (type === "title") return el("h1", cut(block.text, 120));
    if (type === "text") return el("p", cut(block.text), block.big === true ? "big" : "");
    if (type === "button") {
      var b = el("button", cut(block.text, 80));
      b.type = "button";
      b.addEventListener("click", function () { press(cut(block.id, 40), {}); });
      return b;
    }
    if (type === "form") {
      var form = el("form");
      form.setAttribute("data-form", cut(block.id, 40));
      list(block.fields, FIELDS).forEach(function (f) {
        if (f) form.appendChild(field(f));
      });
      form.appendChild(el("button", cut(block.submit, 80)));
      form.addEventListener("submit", function (event) {
        event.preventDefault();
        var values = {};
        var inputs = form.querySelectorAll("[data-field]");
        for (var i = 0; i < inputs.length; i++) {
          values[inputs[i].getAttribute("data-field")] = inputs[i].value;
        }
        said.textContent = "";
        press(cut(block.id, 40), values);
      });
      return form;
    }
    if (type === "list") {
      var ul = el("ul");
      list(block.items, MOST).forEach(function (item) {
        if (!item) return;
        var li = el("li", cut(item.text));
        if (item.note !== undefined) li.appendChild(el("small", cut(item.note, 200)));
        ul.appendChild(li);
      });
      return ul;
    }
    return el("p");
  }

  // A block that did not change keeps its element, so a form keeps what a
  // person has typed and where the cursor is.
  function signature(block) {
    if (block.type !== "form") return JSON.stringify(block);
    return JSON.stringify([block.id, block.submit, list(block.fields, FIELDS).map(function (f) {
      return f && [f.id, f.label, f.kind, f.max, f.required, f.choices];
    })]);
  }

  function draw(blocks) {
    var want = list(blocks, MOST).filter(function (b) { return b && typeof b === "object"; });
    var next = [];
    for (var i = 0; i < want.length; i++) {
      var sig = signature(want[i]);
      var old = drawn[i];
      if (old && old.sig === sig) {
        next.push(old);
        continue;
      }
      var made = { sig: sig, node: build(want[i]) };
      if (old) app.replaceChild(made.node, old.node);
      else app.appendChild(made.node);
      next.push(made);
    }
    for (var j = want.length; j < drawn.length; j++) app.removeChild(drawn[j].node);
    drawn = next;
    app.removeAttribute("aria-busy");
    if (!shown) {
      shown = true;
      fetch("/.kibiina/started", {
        method: "POST",
        headers: { "X-Kibiina-Release": "@RELEASE@", "X-Kibiina-Key": key }
      }).catch(function () {});
    }
  }

  function clear(form, name) {
    var forms = app.querySelectorAll("form");
    for (var i = 0; i < forms.length; i++) {
      if (forms[i].getAttribute("data-form") !== cut(form, 40)) continue;
      var inputs = forms[i].querySelectorAll("[data-field]");
      for (var j = 0; j < inputs.length; j++) {
        if (name === undefined || inputs[j].getAttribute("data-field") === cut(name, 40)) {
          inputs[j].value = "";
        }
      }
    }
  }

  function call(m) {
    function back(ok, value) {
      worker.postMessage({ k: "answer", n: m.n, ok: ok, value: value });
    }
    if (m.what !== "me" && m.what !== "list" && m.what !== "add") return back(false, "app.unknown_call");
    fetch("/.kibiina/call", {
      method: "POST",
      headers: { "X-Kibiina-Key": key, "X-Kibiina-Call": m.what },
      body: JSON.stringify(m.args || {})
    }).then(function (r) {
      return r.json().then(function (answer) {
        if (r.ok) return back(true, answer);
        if (answer.code === "app.closed") fail("closed");
        back(false, answer.code);
      });
    }).catch(function () { back(false, "app.closed"); });
  }

  function start() {
    worker = new Worker("/.kibiina/worker.js");
    worker.onmessage = function (event) {
      var m = event.data;
      if (!m || typeof m !== "object") return;
      if (m.k === "view") draw(m.blocks);
      else if (m.k === "say") said.textContent = cut(m.text, 200);
      else if (m.k === "clear") clear(m.form, m.field);
      else if (m.k === "call") call(m);
      else if (m.k === "broke") fail("broke");
    };
    worker.onerror = function () { fail("broke"); };
  }

  var found = /^#kibiina=([0-9a-f]{64})$/.exec(location.hash);
  var ready = Promise.resolve();
  if (found) {
    history.replaceState(null, "", location.pathname + location.search);
    ready = fetch("/.kibiina/session", { method: "POST", headers: { "X-Kibiina-Ticket": found[1] } })
      .then(function (r) { return r.ok ? r.text() : ""; })
      .then(function (k) {
        if (k) { sessionStorage.setItem("kibiina.key", k); key = k; }
      });
  }
  ready.then(function () {
    if (key) start();
    else fail("closed");
  }, function () { fail("closed"); });
})();
"##;

/// What the app's code sees: `kibiina`, and nothing of the window.
const WORKER: &str = r#"// Made by Kibiina. Runs a sealed app (ADR-0068).
(function () {
  "use strict";
  var waiting = {};
  var next = 0;
  var handlers = Object.create(null);
  var post = self.postMessage.bind(self);

  function call(what, args) {
    return new Promise(function (ok, no) {
      var n = ++next;
      waiting[n] = { ok: ok, no: no };
      post({ k: "call", n: n, what: what, args: args || {} });
    });
  }

  self.addEventListener("message", function (event) {
    var m = event.data;
    if (m.k === "answer") {
      var w = waiting[m.n];
      delete waiting[m.n];
      if (!w) return;
      if (m.ok) return w.ok(m.value);
      var error = new Error(m.value);
      error.code = m.value;
      w.no(error);
    } else if (m.k === "do") {
      var handler = handlers[m.id];
      if (handler) handler(m.values || {});
    }
  });

  self.kibiina = {
    me: function () { return call("me"); },
    list: function (options) { return call("list", options); },
    add: function (record) { return call("add", record); },
    show: function (blocks) { post({ k: "view", blocks: blocks }); },
    say: function (text) { post({ k: "say", text: text }); },
    clear: function (form, field) { post({ k: "clear", form: form, field: field }); },
    on: function (id, handler) { handlers[id] = handler; }
  };

  try {
    importScripts("/@ENTRY@");
  } catch (e) {
    post({ k: "broke" });
    throw e;
  }
})();
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_cannot_leave_its_quotes() {
        assert_eq!(in_a_script("app/main.js"), "app/main.js");
        assert_eq!(in_a_script("a\");x(\".js"), "a%22%29%3Bx%28%22.js");
        assert_eq!(in_a_script("a\\n.js"), "a%5Cn.js");
    }

    #[test]
    fn an_app_file_is_never_a_page() {
        for kind in ["text/html; charset=utf-8", "image/svg+xml"] {
            assert!(app_content_type(kind).starts_with("text/plain"));
        }
        assert_eq!(app_content_type("text/javascript"), "text/javascript");
    }

    #[test]
    fn the_worker_gets_the_apps_policy_and_the_page_runs_only_ours() {
        let worker = shell_file(WORKER_JS, "00", "app.js").unwrap();
        assert_eq!(worker.policy, APP_CSP);
        assert!(worker.body.contains("importScripts(\"/app.js\")"));
        let page = shell_file("", "00", "app.js").unwrap();
        assert_eq!(page.policy, HOST_CSP);
        assert!(!page.body.contains("app.js"));
        assert!(shell_file("app.js", "00", "app.js").is_none());
    }
}
