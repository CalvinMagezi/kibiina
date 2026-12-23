//! The two files `app serve` adds beside a release (ADR-0048): a script that
//! lets the page say it started, and a service worker that keeps one whole
//! release together. They are made from the installed release, never carried
//! in it, so no publisher has to write (or can get wrong) the caching rules.

use super::install::Installed;

/// Served at the root. A release cannot hold a file of either name.
pub const START_PATH: &str = "kibiina-start.js";
pub const WORKER_PATH: &str = "kibiina-sw.js";

/// A JavaScript string literal.
fn js(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if c < ' ' || c == '\u{2028}' || c == '\u{2029}' => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `kibiina-start.js`: defines `kibiinaStarted()` and registers the worker.
/// It names the release it came with, so a page held in a cache can only ever
/// speak for itself.
pub fn start_script(release: &str) -> String {
    format!(
        r#"// Made by kibiina app serve for one release.
(function () {{
  var here = document.currentScript;
  window.kibiinaStarted = function () {{
    return fetch("/.kibiina/started", {{ method: "POST", headers: {{ "X-Kibiina-Release": {id} }} }})
      .catch(function () {{}});
  }};
  if ("serviceWorker" in navigator && !(here && here.hasAttribute("data-no-worker"))) {{
    navigator.serviceWorker.register("/{worker}").catch(function () {{}});
  }}
}})();
"#,
        id = js(release),
        worker = WORKER_PATH,
    )
}

/// The worker served when a key change took the running version out and
/// nothing is left to run: it empties the browser's copy and removes itself, so
/// the version taken out stops opening from the cache.
pub fn remove_worker_script() -> &'static str {
    r#"// Made by kibiina app serve: no version is installed.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil((async () => {
  for (const name of await caches.keys()) {
    if (name.startsWith("kibiina-")) await caches.delete(name);
  }
  await self.registration.unregister();
})()));
"#
}

/// `kibiina-sw.js`: holds every file of one release and answers only from
/// that set, so one page load never mixes two versions. A newer release makes
/// a new worker, which waits until every page of the old one is closed.
/// `take_over` is true after going back, when the old worker holds the bad
/// version and must not stay in charge.
pub fn worker_script(inst: &Installed, release: &str, take_over: bool) -> String {
    let m = &inst.opened.manifest;
    let mut files: Vec<String> = m.files.iter().map(|f| js(&f.path)).collect();
    files.push(js(START_PATH));
    format!(
        r#"// Made by kibiina app serve for one release.
const RELEASE = {id};
const ENTRY = {entry};
const FILES = [{files}];
const TAKE_OVER = {take_over};
const CACHE = "kibiina-" + RELEASE;
const at = (p) => new URL("/" + p.split("/").map(encodeURIComponent).join("/"), self.location.origin).href;
const known = new Set(FILES);

self.addEventListener("install", (event) => event.waitUntil((async () => {{
  const cache = await caches.open(CACHE);
  for (const path of FILES) {{
    const answer = await fetch(at(path), {{ cache: "no-store", headers: {{ "X-Kibiina-Precache": "1" }} }});
    // A switch half way through must not leave a mixed set.
    if (!answer.ok || answer.headers.get("X-Kibiina-Release") !== RELEASE) {{
      throw new Error("could not keep " + path);
    }}
    await cache.put(at(path), answer);
  }}
  if (TAKE_OVER) await self.skipWaiting();
}})()));

self.addEventListener("activate", (event) => event.waitUntil((async () => {{
  for (const name of await caches.keys()) {{
    if (name.startsWith("kibiina-") && name !== CACHE) await caches.delete(name);
  }}
  if (TAKE_OVER) await self.clients.claim();
}})()));

self.addEventListener("fetch", (event) => {{
  const request = event.request;
  const url = new URL(request.url);
  if (request.method !== "GET" || url.origin !== self.location.origin) return;
  let path;
  try {{ path = decodeURIComponent(url.pathname).slice(1); }} catch (e) {{ return; }}
  if (path === "") path = ENTRY;
  if (!known.has(path)) return;
  event.respondWith((async () => {{
    const held = await (await caches.open(CACHE)).match(at(path));
    if (!held) return fetch(request);
    if (request.mode === "navigate" && path === ENTRY) {{
      // The server never sees an opening answered from here, so say so.
      event.waitUntil(fetch("/.kibiina/starting", {{ method: "POST", headers: {{ "X-Kibiina-Release": RELEASE }} }})
        .catch(() => {{}}));
    }}
    return held;
  }})());
}});
"#,
        id = js(release),
        entry = js(&m.entry),
        files = files.join(","),
    )
}
