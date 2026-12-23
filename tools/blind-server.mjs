#!/usr/bin/env node
// A reference blind store over HTTP, for tests and for a small server we
// already run (ADR-0010). It keeps named byte strings in a folder and knows
// nothing about circles. The contract is in packages/kibiina-web/src/http-store.ts:
//
//   GET  /?list=<prefix>[&after=<name>][&limit=<n>]
//                          JSON array of names starting with the prefix (and sorting after the name).
//                          With limit, one page, and `x-kibiina-more: 1` when names are left.
//                          Each answer has an ETag; If-None-Match gets 304.
//   GET  /<name>           the bytes, or 404. `Range: bytes=<n>-` gives the rest from byte n
//   PUT  /<name>           with If-None-Match: * writes once. 201 written, 412 taken
//
// Run: node tools/blind-server.mjs --dir <folder> [--port 8787] [--host 127.0.0.1]
//        [--token <secret>] [--max-bytes <n>] [--origin <url>]... [--site <folder>]
//
// One origin for the app and its store (--site, G-273). With --site <folder> the
// same process also serves a built app (examples/ledger-pwa/dist) at / and keeps
// the store under /store/, so a phone that opens one https link (a tunnel to this
// machine) gets the app and its shared place from one origin. No cable, no
// second address, no cross-origin call. In this mode a token is required, no
// browser page from another origin may call the store even with the token, and
// the static files are public (they hold code, never data).
//
// Safe by default, because a store on a home laptop or a spare phone is a thing
// people forget is running:
//   * It listens on 127.0.0.1 only. To serve other devices pass --host (for
//     example 0.0.0.0), and then a token of at least 16 characters is required.
//   * The token is better given as KIBIINA_STORE_TOKEN: a command line shows in
//     `ps` for every user of the machine.
//   * It checks the Host header, so a web page cannot reach a loopback store by
//     DNS rebinding. Add names for a tunnel with --allow-host.
//   * Without a token, only pages served from this machine may call it (CORS).
//     With a token, any origin may, because the token is the lock. --origin
//     (repeatable) narrows or adds origins.
//   * It stops accepting writes at --max-bytes (default 1 GiB, 0 means no limit)
//     so one bad client cannot fill the disk. It answers 507.
//   * What it holds is ciphertext, so a leak shows names, sizes and times only.

import { createHash, timingSafeEqual } from "node:crypto";
import { createServer } from "node:http";
import { mkdir, open, readFile, readdir, rm, stat } from "node:fs/promises";
import { dirname, extname, join, normalize, resolve, sep } from "node:path";
import { placeNew } from "./place.mjs";

// Flags may repeat (--origin), so collect every value per name.
const flags = new Map();
{
  const argv = process.argv.slice(2);
  for (let i = 0; i < argv.length; i++) {
    if (!argv[i].startsWith("--")) continue;
    const k = argv[i].slice(2);
    flags.set(k, [...(flags.get(k) ?? []), argv[i + 1] ?? ""]);
    i++;
  }
}
const arg = (k) => flags.get(k)?.at(-1);
const die = (msg) => {
  console.error(msg);
  process.exit(64);
};

const root = arg("dir");
if (!root) die("usage: blind-server.mjs --dir <folder> [--port 8787] [--host 127.0.0.1] [--token <secret>] [--max-bytes N] [--origin URL]");
const port = Number(arg("port") ?? 8787);
const host = arg("host") ?? "127.0.0.1";
// The environment first: arguments show in the process list.
const token = process.env.KIBIINA_STORE_TOKEN || arg("token") || "";
const maxBytes = Number(arg("max-bytes") ?? 1024 ** 3);
const site = arg("site") ? resolve(arg("site")) : "";
const STORE_PREFIX = "/store/";
if (!Number.isInteger(port) || port < 0 || port > 65535) die("--port must be a number from 0 to 65535");
if (!Number.isFinite(maxBytes) || maxBytes < 0) die("--max-bytes must be a number of bytes, or 0 for no limit");

const loopback = ["127.0.0.1", "::1", "localhost"].includes(host);
if (site && token.length < 16) {
  die("--site needs a token of at least 16 characters (set KIBIINA_STORE_TOKEN): the app is meant to be reached over a tunnel, and the token is the lock on the store.");
}
if (!loopback && token.length < 16) {
  die(`refusing to listen on ${host} without a token of at least 16 characters (set KIBIINA_STORE_TOKEN). Use the default host to keep it on this machine.`);
}
if (token && token.length < 8) die("the token must be at least 8 characters");

// On loopback the Host header must name this machine, or a web page could reach the
// store by DNS rebinding. When the store is exposed on purpose, the token is the lock.
const allowedHosts = new Set(["127.0.0.1", "localhost", "[::1]", ...(flags.get("allow-host") ?? []).map((h) => h.toLowerCase())]);
// With --site the token is required and a tunnel names the machine anything it likes,
// so the check cannot know the name. The token is the lock instead.
const hostOk = (h) => !!site || !loopback || allowedHosts.has(String(h ?? "").toLowerCase().replace(/:\d+$/, ""));
const extraOrigins = new Set(flags.get("origin") ?? []);
const localOrigin = (o) => /^https?:\/\/(127\.0\.0\.1|localhost|\[::1\])(:\d+)?$/.test(o);
// Which origin, if any, to echo back to the browser.
const sameHost = (o, h) => {
  try {
    return new URL(o).host === String(h ?? "").toLowerCase();
  } catch {
    return false;
  }
};
const corsOrigin = (o, h) => {
  if (!o) return null;
  // The app's own address, as the browser sends it on a PUT from the same origin.
  if (site && sameHost(o, h)) return o;
  if (extraOrigins.size > 0) return extraOrigins.has(o) ? o : null;
  if (site) return null; // one origin only: a stranger's page may not call the store, token or not
  if (token) return o; // the token is the lock
  return localOrigin(o) ? o : null;
};

const digest = (x) => createHash("sha256").update(String(x)).digest();
const tokenOk = (header) => {
  if (!token) return true;
  const given = String(header ?? "");
  const want = `Bearer ${token}`;
  // Compare fixed-length digests so neither the length nor the content leaks by timing.
  return timingSafeEqual(digest(given), digest(want));
};

// The same rule as `validate_name` in kibiina-sync: segments of a-z 0-9 . _ -,
// none empty, none starting with a dot, at most 200 bytes in all.
const okName = (n) =>
  n.length > 0 && n.length <= 200 && n.split("/").every((s) => s.length > 0 && !s.startsWith(".") && /^[a-z0-9._-]+$/.test(s));

async function walk(dir, base = "") {
  const out = [];
  let items = [];
  try {
    items = await readdir(dir, { withFileTypes: true });
  } catch {
    return out;
  }
  for (const it of items) {
    if (it.name.startsWith(".")) continue;
    if (it.isDirectory()) out.push(...(await walk(join(dir, it.name), `${base}${it.name}/`)));
    else out.push(`${base}${it.name}`);
  }
  return out;
}

// Bytes held, so --max-bytes can refuse a write that would pass the limit.
async function sizeOf(dir) {
  let total = 0;
  let items = [];
  try {
    items = await readdir(dir, { withFileTypes: true });
  } catch {
    return 0;
  }
  for (const it of items) {
    if (it.isDirectory()) total += await sizeOf(join(dir, it.name));
    else if (it.isFile()) total += (await stat(join(dir, it.name))).size;
  }
  return total;
}
let used = await sizeOf(root);
const MAX_ONE = 16 << 20;

// The built app, for --site. Files only, no listing, no dotfiles, GET and HEAD.
const siteTypes = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css", ".wasm": "application/wasm", ".json": "application/json", ".webmanifest": "application/manifest+json", ".png": "image/png", ".jpg": "image/jpeg", ".webp": "image/webp", ".svg": "image/svg+xml", ".sig": "application/octet-stream", ".txt": "text/plain; charset=utf-8" };
async function serveSite(req, res, pathname, base) {
  // Not the store's no-store: the app must be able to sit in the offline cache, and
  // must be re-checked at every open (the worker and the signed release do the rest).
  const h = {
    ...base,
    "cache-control": "no-cache",
    "referrer-policy": "no-referrer",
    "permissions-policy": "camera=(), microphone=(), geolocation=(), payment=()",
    "cross-origin-opener-policy": "same-origin",
  };
  const fail = (code, body) => {
    res.writeHead(code, { ...h, "content-type": "text/plain" });
    res.end(body);
  };
  if (req.method !== "GET" && req.method !== "HEAD") return fail(405, "no");
  let rel;
  try {
    rel = decodeURIComponent(pathname);
  } catch {
    return fail(400, "bad path");
  }
  if (rel === "/") rel = "/index.html";
  if (rel.split("/").some((seg) => seg.startsWith(".") && seg !== "")) return fail(404, "none");
  const file = normalize(join(site, rel));
  if (file !== site && !file.startsWith(site + sep)) return fail(403, "no");
  try {
    const body = await readFile(file);
    res.writeHead(200, { ...h, "content-type": siteTypes[extname(file)] ?? "application/octet-stream" });
    res.end(req.method === "HEAD" ? undefined : body);
  } catch {
    fail(404, "none");
  }
}

let tmpN = 0;
const server = createServer(async (req, res) => {
  const origin = corsOrigin(req.headers.origin, req.headers.host);
  const headers = {
    "access-control-allow-headers": "authorization, if-none-match, content-type, range",
    // What a page on another origin may read from an answer.
    "access-control-expose-headers": "etag, x-kibiina-more, content-range",
    "access-control-allow-methods": "GET, PUT, OPTIONS",
    // A page on another origin asks before every call that carries an
    // Authorization header or uses PUT. Without this the browser remembers the
    // answer for 5 seconds, so on a slow link every call pays a second round trip.
    "access-control-max-age": "7200",
    "cache-control": "no-store",
    "x-content-type-options": "nosniff",
    vary: "Origin",
    ...(origin ? { "access-control-allow-origin": origin } : {}),
  };
  const send = (code, body = "", type = "text/plain", more = {}) => {
    res.writeHead(code, { ...headers, "content-type": type, ...more });
    res.end(body);
  };
  if (!hostOk(req.headers.host)) return send(403, "unknown host");
  // A page from another site on a tokenless store gets no CORS headers, and its writes stop here too.
  if (req.headers.origin && !origin) return send(403, "origin not allowed");
  if (req.method === "OPTIONS") return send(204);
  let url;
  try {
    url = new URL(req.url, "http://x");
  } catch {
    return send(400, "bad url");
  }
  if (site) {
    // Anything outside /store/ is the app: public files, read only.
    if (!url.pathname.startsWith(STORE_PREFIX)) return serveSite(req, res, url.pathname, headers);
    url = new URL(url.pathname.slice(STORE_PREFIX.length - 1) + url.search, "http://x");
  }
  if (!tokenOk(req.headers.authorization)) return send(401, "token needed");
  let reserved = 0;
  try {
    if (req.method === "GET" && url.searchParams.has("list")) {
      const prefix = url.searchParams.get("list");
      // `after=<name>`: only names that sort after it, so a caught-up device is
      // not sent the whole directory each time.
      const after = url.searchParams.get("after") ?? "";
      let names = (await walk(root))
        .filter((n) => n.startsWith(prefix) && n > after && okName(n))
        .sort();
      const limit = Number(url.searchParams.get("limit") ?? 0);
      const more = Number.isInteger(limit) && limit > 0 && names.length > limit;
      if (more) names = names.slice(0, limit);
      const body = JSON.stringify(names);
      const etag = `"${digest(more ? `${body}+` : body).toString("hex")}"`;
      const extra = { etag, ...(more ? { "x-kibiina-more": "1" } : {}) };
      // A poll that finds nothing new costs a few hundred bytes, not the list.
      if (req.headers["if-none-match"] === etag) return send(304, "", "application/json", extra);
      return send(200, body, "application/json", extra);
    }
    let name;
    try {
      name = decodeURIComponent(url.pathname.slice(1));
    } catch {
      return send(400, "bad name");
    }
    if (!okName(name)) return send(400, "bad name");
    const path = join(root, ...name.split("/"));
    if (req.method === "GET") {
      let bytes;
      try {
        bytes = await readFile(path);
      } catch {
        return send(404, "none");
      }
      // A device that lost the link part way asks for the rest.
      const from = Number(/^bytes=(\d+)-$/.exec(req.headers.range ?? "")?.[1] ?? 0);
      if (from >= bytes.length && from > 0) {
        return send(416, "", "text/plain", { "content-range": `bytes */${bytes.length}` });
      }
      if (from > 0) {
        const range = { "content-range": `bytes ${from}-${bytes.length - 1}/${bytes.length}` };
        return send(206, bytes.subarray(from), "application/octet-stream", range);
      }
      return send(200, bytes, "application/octet-stream");
    }
    if (req.method === "PUT") {
      if (req.headers["if-none-match"] !== "*") return send(400, "put-if-absent only: send If-None-Match: *");
      const declared = Number(req.headers["content-length"] ?? 0);
      if (declared > MAX_ONE) return send(413, "too big");
      if (maxBytes > 0 && used + Math.max(declared, 0) > maxBytes) return send(507, "the store is full");
      const chunks = [];
      let size = 0;
      for await (const c of req) {
        size += c.length;
        if (size > MAX_ONE) return send(413, "too big");
        // Reserve as the bytes arrive, so many writers at once cannot pass the limit together.
        if (maxBytes > 0 && used + c.length > maxBytes) return send(507, "the store is full");
        used += c.length;
        reserved += c.length;
        chunks.push(c);
      }
      await mkdir(dirname(path), { recursive: true });
      // Write beside it, then give it the name: the name appears whole or not
      // at all, and an existing name is never replaced (place.mjs).
      const tmp = join(dirname(path), `.tmp-${process.pid}-${tmpN++}`);
      try {
        const f = await open(tmp, "w");
        await f.writeFile(Buffer.concat(chunks));
        await f.sync();
        await f.close();
        if (await placeNew(tmp, path)) {
          reserved = 0; // kept: the bytes now count for good
          return send(201, "written");
        }
        // Give the bytes back before answering: the next request may arrive at once.
        used -= reserved;
        reserved = 0;
        return send(412, "taken");
      } catch (e) {
        if (e.code === "EBUSY") return send(503, "busy, send it again");
        throw e;
      } finally {
        await rm(tmp, { force: true });
      }
    }
    return send(405, "no");
  } catch (e) {
    console.error(`request failed: ${e?.code ?? e?.name ?? "error"}`);
    return send(500, "the store could not do that");
  } finally {
    used -= reserved; // give back what a failed or refused write held
  }
});
// A slow or half-open connection must not hold the store. Uploads get long: a farm link is poor.
server.headersTimeout = 15_000;
server.requestTimeout = 10 * 60_000;
server.keepAliveTimeout = 5_000;
server.maxConnections = 128;
server.listen(port, host, () => {
  const where = server.address();
  const shown = typeof where === "object" && where ? where.port : port;
  const at = `http://${host.includes(":") ? `[${host}]` : host}:${shown}/`;
  console.error(`blind store on ${at}${site ? "store/" : ""} keeping ${root}${token ? " (token required)" : ""}`);
  if (site) console.error(`app from ${site} on ${at}`);
});
