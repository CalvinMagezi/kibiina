// The Kibiina guard: the service worker that decides which release of this app
// may run (ADR-0061). It keeps one whole release, checks a newer one against
// the publisher's pinned key before it offers it, switches only when every file
// is here, and goes back by itself if the new one does not start.
//
// This file should not change from one release of the app to the next. A change
// to it is a change to what decides which code runs, so treat it that way. The
// build fills in the four values below.
"use strict";
const APP = "__APP__";
const PIN = "__PIN__"; // the publisher's fingerprint, used until a release is running
// Hashes of the guard's own files, so a change to any of them changes this file.
const WASM_SHA256 = "__WASM_SHA256__";
const START_SHA256 = "__START_SHA256__";

// Paths the guard never touches: the shared place may live on this origin.
const PASS = ["store/"];
// How often an opening of the app looks for a newer release on its own.
const CHECK_EVERY_MS = 12 * 60 * 60 * 1000;
const MAX_FEED_BYTES = 2 * 1024 * 1024;
const MAX_GUARD_BYTES = 8 * 1024 * 1024;
const CSP =
  "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; " +
  "img-src 'self' data: blob:; connect-src 'self' http: https:; object-src 'none'; base-uri 'none'; " +
  "frame-ancestors 'none'; form-action 'self'";
const TYPES = {
  html: "text/html; charset=utf-8", js: "text/javascript", mjs: "text/javascript", css: "text/css",
  wasm: "application/wasm", json: "application/json", webmanifest: "application/manifest+json",
  png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", webp: "image/webp", svg: "image/svg+xml",
  ico: "image/x-icon", woff2: "font/woff2", txt: "text/plain; charset=utf-8",
};

importScripts("guard/guard.js");

const OWN_PREFIX = `kibiina-guard-${APP}-own-`;
const OWN = OWN_PREFIX + (WASM_SHA256 + START_SHA256).slice(0, 24);
const OBJECTS = `kibiina-guard-${APP}-files`;
const BOOK = `kibiina-guard-${APP}-book`;

const at = (path) => new URL(path, self.registration.scope).href;
const encodePath = (path) => path.split("/").map(encodeURIComponent).join("/");
const hex = (bytes) => Array.from(new Uint8Array(bytes), (b) => b.toString(16).padStart(2, "0")).join("");

// ---- one thing at a time -----------------------------------------------------

let queue = Promise.resolve();
/** Run `f` after every earlier change to the book, so two never interleave. */
function locked(f) {
  const next = queue.then(f, f);
  queue = next.catch(() => undefined);
  return next;
}

// ---- reading from the host, never more than asked ----------------------------

async function fetchBytes(url, max, options) {
  const res = await fetch(url, options);
  if (!res.ok) throw new Error(`${res.status} for ${url}`);
  const reader = res.body.getReader();
  const parts = [];
  let length = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    length += value.length;
    if (length > max) {
      await reader.cancel();
      throw new Error(`${url} is bigger than it should be`);
    }
    parts.push(value);
  }
  const out = new Uint8Array(length);
  let i = 0;
  for (const part of parts) {
    out.set(part, i);
    i += part.length;
  }
  return out;
}

// ---- the guard's own files ----------------------------------------------------

async function ownFile(path, want) {
  const cache = await caches.open(OWN);
  const held = await cache.match(at(path));
  if (held) return held.arrayBuffer();
  const bytes = await fetchBytes(at(`${path}?v=${want.slice(0, 16)}`), MAX_GUARD_BYTES, { cache: "no-store" });
  if (hex(await crypto.subtle.digest("SHA-256", bytes)) !== want) throw new Error(`${path} is not the guard's own file`);
  await cache.put(at(path), new Response(bytes));
  return bytes.buffer;
}

let loading;
function engine() {
  loading ??= ownFile("guard/guard_bg.wasm", WASM_SHA256)
    .then((bytes) => wasm_bindgen({ module_or_path: bytes }))
    .catch((e) => {
      loading = undefined;
      throw e;
    });
  return loading;
}

// ---- the book: what this browser has been told and what runs -------------------

const bookUrl = (key) => at(`__guard__/${key}`);
async function readBook(key) {
  const res = await (await caches.open(BOOK)).match(bookUrl(key));
  return res ? new Uint8Array(await res.arrayBuffer()) : null;
}
const readText = async (key) => new TextDecoder().decode((await readBook(key)) ?? new Uint8Array());
const writeBook = async (key, body) => (await caches.open(BOOK)).put(bookUrl(key), new Response(body));
const removeBook = async (key) => (await caches.open(BOOK)).delete(bookUrl(key));

async function heldReleases() {
  const cache = await caches.open(BOOK);
  const out = [];
  for (const request of await cache.keys()) {
    if (request.url.startsWith(bookUrl("release/"))) out.push(new Uint8Array(await (await cache.match(request)).arrayBuffer()));
  }
  return out;
}

async function openGuard() {
  await engine();
  return new wasm_bindgen.Guard(APP, PIN, await readText("state"), await readText("trial"), await heldReleases());
}

/** What is being served, kept in memory until something changes. */
let view = null;

async function save(guard) {
  await writeBook("state", guard.stateText());
  await writeBook("trial", guard.trialText());
  view = null;
}

async function getView() {
  if (view) return view;
  return locked(async () => {
    if (view) return view;
    const guard = await openGuard();
    const running = JSON.parse(guard.running());
    const before = JSON.parse(guard.before());
    const takenOut = guard.takenOut();
    guard.free();
    const byId = new Map();
    for (const release of [running, before]) if (release) byId.set(release.id, release);
    // Set only when whole: others read it without waiting.
    view = { running, before, takenOut, byId, runningAsks: await asks(running), beforeAsks: await asks(before) };
    return view;
  });
}

// ---- files by their hash ------------------------------------------------------

const objectUrl = (hash) => at(`__guard__/file/${hash}`);
const typeOf = (path) => TYPES[path.slice(path.lastIndexOf(".") + 1).toLowerCase()] ?? "application/octet-stream";

async function stored(hash) {
  return (await caches.open(OBJECTS)).match(objectUrl(hash));
}

/** Fetch one file of a release, check it against the signed list and keep it. */
async function fetchFile([path, size, hash]) {
  await engine();
  const bytes = await fetchBytes(at(`${encodePath(path)}?h=${hash.slice(0, 16)}`), size, { cache: "no-store" });
  if (!wasm_bindgen.fileOk(bytes, size, hash)) throw new Error(`${path} does not match the signed list`);
  await (await caches.open(OBJECTS)).put(objectUrl(hash), new Response(bytes));
  return bytes;
}

/** Every file of `release` that is not here yet. A cut resumes where it stopped. */
async function download(release) {
  for (const file of release.files) if (!(await stored(file[2]))) await fetchFile(file);
}

async function asks(release) {
  if (!release) return false;
  const entry = release.files.find((f) => f[0] === release.entry);
  const held = entry && (await stored(entry[2]));
  return Boolean(held) && wasm_bindgen.promises(new Uint8Array(await held.arrayBuffer()));
}

// ---- looking for a newer release ------------------------------------------------

let looking = Promise.resolve();

/** Ask the host for a release, one asker at a time. Never switches, except to obey a key change. */
function check(force) {
  looking = looking.then(() => look(force), () => look(force));
  return looking;
}

async function look(force) {
  if (!force && Date.now() - Number((await readText("checked")) || 0) < CHECK_EVERY_MS) return { result: "not-yet" };
  let feed;
  try {
    feed = await fetchBytes(at("release.kib"), MAX_FEED_BYTES, { cache: "no-cache" });
  } catch {
    return { result: "unreachable" };
  }
  const answer = await locked(async () => {
    const guard = await openGuard();
    const offered = JSON.parse(guard.offer(feed));
    offered.signed = guard.taken();
    await save(guard);
    guard.free();
    return offered;
  });
  await writeBook("checked", String(Date.now()));
  if (answer.moved) {
    await removeBook("pending");
    await tell({ type: "reload" });
  }
  if (!answer.take) {
    if (answer.refused === "current") {
      await removeBook("refused");
      await removeBook("pending");
      return { result: "current" };
    }
    await writeBook("refused", answer.refused);
    await tell({ type: "update-refused", code: answer.refused });
    return { result: "refused", code: answer.refused, why: answer.why };
  }
  await removeBook("refused");
  try {
    await download(answer.take);
  } catch (e) {
    return { result: "unfinished", why: e.message };
  }
  await writeBook("pending", answer.signed);
  await tell({ type: "update-ready", version: answer.take.version });
  return { result: "ready", version: answer.take.version };
}

/** Make the downloaded release the running one. */
async function apply() {
  const now = await getView();
  return locked(async () => {
    const signed = await readBook("pending");
    if (!signed) return { result: "nothing" };
    const guard = await openGuard();
    let version;
    try {
      version = guard.switch(signed, now.runningAsks, now.beforeAsks);
    } catch (e) {
      guard.free();
      await removeBook("pending");
      return { result: "refused", why: e.message };
    }
    // The release before the pointer to it: a cut leaves the old one running.
    await writeBook(`release/${await digest(signed)}`, signed);
    await save(guard);
    guard.free();
    await removeBook("pending");
    await prune();
    return { result: "switched", version };
  });
}

const digest = async (bytes) => hex(await crypto.subtle.digest("SHA-256", bytes));

/** Keep the running release, the one to go back to and a pending one. */
async function prune() {
  const state = await readText("state");
  const named = state.split("\n").flatMap((l) => (/^(current|previous) [0-9a-f]{64}$/.test(l) ? [l.split(" ")[1]] : []));
  await engine();
  const book = await caches.open(BOOK);
  const keepFiles = new Set();
  const signed = await heldReleases();
  const pending = await readBook("pending");
  if (pending) signed.push(pending);
  for (const bytes of signed) {
    const release = JSON.parse(wasm_bindgen.describe(bytes));
    if (!release) continue;
    if (named.includes(release.id) || (pending && (await digest(pending)) === (await digest(bytes)))) {
      for (const file of release.files) keepFiles.add(objectUrl(file[2]));
    } else {
      await book.delete(bookUrl(`release/${await digest(bytes)}`));
    }
  }
  const files = await caches.open(OBJECTS);
  for (const request of await files.keys()) if (!keepFiles.has(request.url)) await files.delete(request);
}

/** A first install: there is no running version to protect, so take what the pin allows. */
async function firstInstall() {
  const found = await check(true);
  if (found.result === "ready") await apply();
  if (!(await getView()).running) throw new Error(`no release could be installed: ${found.result} ${found.why ?? found.code ?? ""}`);
}

async function goBack() {
  return locked(async () => {
    const guard = await openGuard();
    try {
      const version = guard.rollback();
      await save(guard);
      return { result: "switched", version };
    } catch (e) {
      return { result: "refused", why: e.message };
    } finally {
      guard.free();
    }
  });
}

async function tell(message) {
  for (const client of await self.clients.matchAll({ type: "window" })) client.postMessage({ kibiina: true, ...message });
}

// ---- the worker's life -----------------------------------------------------------

self.addEventListener("install", (event) => {
  event.waitUntil(
    (async () => {
      await ownFile("kibiina-start.js", START_SHA256);
      await engine();
      if (!(await getView()).running) await firstInstall();
      // No skipWaiting: a changed guard takes over only when every page is closed.
    })(),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      for (const name of await caches.keys()) {
        if ((name.startsWith(OWN_PREFIX) && name !== OWN) || name.startsWith("kibiina-ledger-")) await caches.delete(name);
      }
      await self.clients.claim();
    })(),
  );
});

// ---- serving -----------------------------------------------------------------------

/** Which release a page that is already open was served. */
const pages = new Map();

self.addEventListener("fetch", (event) => {
  const request = event.request;
  const url = new URL(request.url);
  const scope = new URL(self.registration.scope);
  if (request.method !== "GET" || url.origin !== scope.origin || !url.pathname.startsWith(scope.pathname)) return;
  let path;
  try {
    path = decodeURIComponent(url.pathname.slice(scope.pathname.length));
  } catch {
    return;
  }
  // The shared place may be asked for with fetch(). Nothing under it is ever run.
  if (request.destination === "" && PASS.some((p) => path.startsWith(p))) return;
  // Everything else comes from the release, the guard's own files included: a
  // page is never handed a script from the host that the publisher did not sign.
  event.respondWith(serve(event, path).catch((e) => note("This app could not start.", e.message)));
});

function reply(body, path, release, extra = {}) {
  return new Response(body, {
    headers: {
      "Content-Type": typeOf(path),
      "Content-Security-Policy": CSP,
      "X-Content-Type-Options": "nosniff",
      "Referrer-Policy": "no-referrer",
      "Cache-Control": "no-cache",
      "X-Kibiina-Release": release,
      ...extra,
    },
  });
}

/** A page of the guard's own, for when there is no release it may run. */
function note(title, detail) {
  const text = (s) => String(s).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
  return new Response(
    `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">` +
      `<title>${text(title)}</title><h1>${text(title)}</h1><p>Your records on this device are safe. ` +
      `Ask the person who looks after this app.</p><p>${text(detail)}</p>`,
    { status: 503, headers: { "Content-Type": TYPES.html, "Content-Security-Policy": CSP } },
  );
}

async function serve(event, path) {
  const navigating = event.request.mode === "navigate";
  let now = await getView();
  if (!now.running) {
    // The browser cleared the app's files (or a key change took them out): try the host again.
    await firstInstall().catch(() => undefined);
    now = await getView();
  }
  if (!now.running) {
    return note("This app has no version it may run.", now.takenOut ? `Version ${now.takenOut} was stopped by its publisher.` : "Connect to the internet and open it again.");
  }
  if (navigating && (path === "" || path === now.running.entry)) {
    now = await opening(now);
    event.waitUntil(check(false).catch(() => undefined));
  }
  const release = (!navigating && now.byId.get(pages.get(event.clientId))) || now.running;
  if (navigating) pages.set(event.resultingClientId, release.id);
  if (path === "") path = release.entry;
  if (path === "kibiina-start.js") {
    const script = new TextDecoder().decode(await ownFile("kibiina-start.js", START_SHA256));
    return reply(script.replace("__RELEASE__", release.id), path, release.id);
  }
  const file = release.files.find((f) => f[0] === path);
  if (!file) return new Response("This is not part of the app.", { status: 404 });
  const held = await stored(file[2]);
  return reply(held ? held.body : await fetchFile(file), path, release.id);
}

/** Count an opening of a version that has not yet said it started. */
async function opening(now) {
  return locked(async () => {
    const guard = await openGuard();
    const wentBack = guard.opening(Date.now(), now.runningAsks, now.beforeAsks);
    await save(guard);
    guard.free();
    if (wentBack) await removeBook("pending");
  }).then(getView);
}

// ---- what the page may ask -----------------------------------------------------------

async function status() {
  const now = await getView();
  const pending = await readBook("pending");
  await engine();
  return {
    running: now.running && { id: now.running.id, version: now.running.version },
    before: now.before && now.before.version,
    pending: pending && JSON.parse(wasm_bindgen.describe(pending))?.version,
    takenOut: now.takenOut || undefined,
    refused: (await readText("refused")) || undefined,
  };
}

async function answer(message) {
  switch (message?.type) {
    case "status":
      return status();
    case "check":
      return check(true);
    case "apply": {
      const out = await apply();
      if (out.result === "switched") await tell({ type: "reload" });
      return out;
    }
    case "rollback": {
      const out = await goBack();
      if (out.result === "switched") await tell({ type: "reload" });
      return out;
    }
    case "started":
      return locked(async () => {
        const guard = await openGuard();
        const known = guard.started(String(message.release));
        await save(guard);
        guard.free();
        return { known };
      });
    default:
      return { result: "unknown" };
  }
}

self.addEventListener("message", (event) => {
  event.waitUntil(
    (async () => {
      let out;
      try {
        out = await answer(event.data);
      } catch (e) {
        out = { result: "error", why: e.message };
      }
      event.ports[0]?.postMessage(out);
    })(),
  );
});
