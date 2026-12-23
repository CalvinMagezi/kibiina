// Tests for the reference blind store. Run: node --test tools/
// Each test starts the server on a free port with its own folder.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { request } from "node:http";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, describe, it } from "node:test";
import { fileURLToPath } from "node:url";

const server = join(dirname(fileURLToPath(import.meta.url)), "blind-server.mjs");
const running = [];
const folders = [];

async function start(args = [], env = {}) {
  const dir = mkdtempSync(join(tmpdir(), "kibiina-blind-test-"));
  folders.push(dir);
  const child = spawn("node", [server, "--dir", dir, "--port", "0", ...args], {
    env: { ...process.env, KIBIINA_STORE_TOKEN: "", ...env },
    stdio: ["ignore", "ignore", "pipe"],
  });
  running.push(child);
  const line = await new Promise((resolve, reject) => {
    let text = "";
    child.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/on (http:\/\/\S+?)\/ keeping/);
      if (m) resolve(m[1]);
    });
    child.on("exit", (code) => reject(new Error(`exited ${code}: ${text}`)));
  });
  return { base: line, dir, child };
}

after(() => {
  running.forEach((c) => c.kill());
  folders.forEach((d) => rmSync(d, { recursive: true, force: true }));
});

const put = (base, name, body, headers = {}) =>
  fetch(`${base}/${name}`, { method: "PUT", body, headers: { "if-none-match": "*", ...headers } });

describe("the contract", () => {
  it("writes a name once, reads it back and lists it", async () => {
    const { base } = await start();
    assert.equal((await put(base, "a/b.seg", "one")).status, 201);
    assert.equal((await put(base, "a/b.seg", "two")).status, 412);
    assert.equal(await (await fetch(`${base}/a/b.seg`)).text(), "one");
    assert.deepEqual(await (await fetch(`${base}/?list=a/`)).json(), ["a/b.seg"]);
    assert.equal((await fetch(`${base}/missing`)).status, 404);
  });

  it("gives a long listing in pages, and says an unchanged page is unchanged", async () => {
    const { base } = await start();
    for (const n of ["a/1.seg", "a/2.seg", "a/3.seg"]) await put(base, n, "x");
    const first = await fetch(`${base}/?list=a/&limit=2`);
    assert.equal(first.headers.get("x-kibiina-more"), "1");
    assert.deepEqual(await first.json(), ["a/1.seg", "a/2.seg"]);
    const last = await fetch(`${base}/?list=a/&limit=2&after=a/2.seg`);
    assert.equal(last.headers.get("x-kibiina-more"), null);
    assert.deepEqual(await last.json(), ["a/3.seg"]);
    const again = await fetch(`${base}/?list=a/&limit=2`, { headers: { "if-none-match": first.headers.get("etag") } });
    assert.equal(again.status, 304);
  });

  it("sends the rest of a file from a given byte", async () => {
    const { base } = await start();
    await put(base, "a/b.seg", "0123456789");
    const rest = await fetch(`${base}/a/b.seg`, { headers: { range: "bytes=4-" } });
    assert.equal(rest.status, 206);
    assert.equal(rest.headers.get("content-range"), "bytes 4-9/10");
    assert.equal(await rest.text(), "456789");
    assert.equal((await fetch(`${base}/a/b.seg`, { headers: { range: "bytes=10-" } })).status, 416);
  });

  it("lists only the names after a given one, for a device that is caught up", async () => {
    const { base } = await start();
    for (const n of ["a/1.seg", "a/2.seg", "a/3.seg", "b/1.seg"]) await put(base, n, "x");
    const list = async (q) => (await fetch(`${base}/?list=${q}`)).json();
    assert.deepEqual(await list("a/&after=a/1.seg"), ["a/2.seg", "a/3.seg"]);
    assert.deepEqual(await list("a/&after=a/3.seg"), []);
    assert.deepEqual(await list("a/"), ["a/1.seg", "a/2.seg", "a/3.seg"]);
  });

  it("refuses a write that does not say put-if-absent, and bad names", async () => {
    const { base } = await start();
    assert.equal((await fetch(`${base}/x`, { method: "PUT", body: "x" })).status, 400);
    assert.equal((await put(base, "..%2Fescape", "x")).status, 400);
    assert.equal((await put(base, ".hidden", "x")).status, 400);
    assert.equal((await put(base, "UPPER", "x")).status, 400);
    assert.equal((await put(base, "%E0%A4%A", "x")).status, 400, "a broken escape is a 400, not a crash");
  });

  it("refuses a single object over 16 MiB", async () => {
    const { base } = await start();
    assert.equal((await put(base, "big", Buffer.alloc((16 << 20) + 1))).status, 413);
  });
});

describe("safe by default", () => {
  it("will not listen on a public address without a token", async () => {
    await assert.rejects(start(["--host", "0.0.0.0"]), /without a token/);
    await assert.rejects(start(["--host", "0.0.0.0", "--token", "short"]), /without a token/);
  });

  it("listens on loopback by default", async () => {
    const { base } = await start();
    assert.match(base, /^http:\/\/127\.0\.0\.1:\d+$/);
  });

  it("refuses a Host header that is not this machine, which stops DNS rebinding", async () => {
    const { base } = await start();
    const port = new URL(base).port;
    const status = (host) =>
      new Promise((resolve, reject) => {
        const r = request({ host: "127.0.0.1", port, path: "/?list=", headers: { host } }, (res) => {
          res.resume();
          resolve(res.statusCode);
        });
        r.on("error", reject);
        r.end();
      });
    assert.equal(await status(`attacker.example:${port}`), 403);
    assert.equal(await status(`localhost:${port}`), 200);
    assert.equal(await status(`127.0.0.1:${port}`), 200);
  });

  it("tells the browser to remember its permission check for two hours", async () => {
    const { base } = await start();
    const pre = await fetch(`${base}/x`, {
      method: "OPTIONS",
      headers: { origin: "http://127.0.0.1:8080", "access-control-request-method": "PUT" },
    });
    assert.equal(pre.status, 204);
    assert.equal(pre.headers.get("access-control-max-age"), "7200");
  });

  it("keeps a tokenless store away from pages of other sites", async () => {
    const { base } = await start();
    const other = await put(base, "x", "x", { origin: "https://evil.example" });
    assert.equal(other.status, 403);
    const own = await fetch(`${base}/?list=`, { headers: { origin: "http://127.0.0.1:8080" } });
    assert.equal(own.status, 200);
    assert.equal(own.headers.get("access-control-allow-origin"), "http://127.0.0.1:8080");
  });

  it("with a token, answers any origin but only to the right token", async () => {
    const token = "a-long-enough-test-token";
    const { base } = await start([], { KIBIINA_STORE_TOKEN: token });
    const origin = "https://app.example";
    assert.equal((await fetch(`${base}/?list=`, { headers: { origin } })).status, 401);
    assert.equal((await fetch(`${base}/?list=`, { headers: { origin, authorization: "Bearer nope" } })).status, 401);
    const ok = await fetch(`${base}/?list=`, { headers: { origin, authorization: `Bearer ${token}` } });
    assert.equal(ok.status, 200);
    assert.equal(ok.headers.get("access-control-allow-origin"), origin);
  });

  it("limits origins when asked", async () => {
    const { base } = await start(["--origin", "https://app.example"]);
    assert.equal((await fetch(`${base}/?list=`, { headers: { origin: "https://app.example" } })).status, 200);
    assert.equal((await fetch(`${base}/?list=`, { headers: { origin: "https://other.example" } })).status, 403);
  });
});

describe("storage limit", () => {
  it("stops taking writes at --max-bytes and says so", async () => {
    const { base } = await start(["--max-bytes", "1000"]);
    assert.equal((await put(base, "one", Buffer.alloc(600))).status, 201);
    assert.equal((await put(base, "two", Buffer.alloc(600))).status, 507);
    // A refused write gives back what it held, so a small one still fits.
    assert.equal((await put(base, "three", Buffer.alloc(300))).status, 201);
  });

  it("counts what is already on disk when it starts", async () => {
    const first = await start(["--max-bytes", "1000"]);
    assert.equal((await put(first.base, "kept", Buffer.alloc(900))).status, 201);
    first.child.kill();
    await new Promise((r) => first.child.on("exit", r));
    const dir = first.dir;
    const second = await new Promise((resolve, reject) => {
      const child = spawn("node", [server, "--dir", dir, "--port", "0", "--max-bytes", "1000"], { stdio: ["ignore", "ignore", "pipe"] });
      running.push(child);
      let text = "";
      child.stderr.on("data", (d) => {
        text += d;
        const m = text.match(/on (http:\/\/\S+?)\/ keeping/);
        if (m) resolve(m[1]);
      });
      child.on("exit", (c) => reject(new Error(`exited ${c}`)));
    });
    assert.equal((await put(second, "more", Buffer.alloc(200))).status, 507);
  });

  it("a repeated name does not eat the quota", async () => {
    const { base } = await start(["--max-bytes", "1000"]);
    assert.equal((await put(base, "same", Buffer.alloc(500))).status, 201);
    for (let i = 0; i < 5; i++) assert.equal((await put(base, "same", Buffer.alloc(400))).status, 412);
    assert.equal((await put(base, "other", Buffer.alloc(400))).status, 201);
  });
});

describe("errors say little", () => {
  it("does not repeat paths or stack traces", async () => {
    const { base } = await start();
    const r = await fetch(`${base}/%00`);
    const text = await r.text();
    assert.ok(!text.includes("/tmp") && !text.includes("at "), text);
  });
});

describe("one origin for the app and its store (--site, G-273)", () => {
  const token = "a-long-test-token-0123456789";
  const siteDir = () => {
    const d = mkdtempSync(join(tmpdir(), "kibiina-blind-site-"));
    folders.push(d);
    writeFileSync(join(d, "index.html"), "<p>app</p>");
    writeFileSync(join(d, "app.js"), "export {}");
    writeFileSync(join(d, ".secret"), "no");
    mkdirSync(join(d, "kibiina"));
    writeFileSync(join(d, "kibiina", "x.wasm"), "\0asm");
    return d;
  };
  const begin = async () => {
    const s = await start(["--site", siteDir()], { KIBIINA_STORE_TOKEN: token });
    return { ...s, origin: s.base.replace(/\/store$/, "") };
  };
  const auth = { authorization: `Bearer ${token}` };

  it("refuses to start without a token, because a tunnel makes it public", async () => {
    await assert.rejects(start(["--site", siteDir()]), /--site needs a token/);
  });

  it("serves the app without a token, with the right types and safe headers", async () => {
    const { origin } = await begin();
    const page = await fetch(`${origin}/`);
    assert.equal(page.status, 200);
    assert.equal(await page.text(), "<p>app</p>");
    assert.match(page.headers.get("content-type"), /text\/html/);
    assert.equal(page.headers.get("referrer-policy"), "no-referrer");
    assert.equal(page.headers.get("x-content-type-options"), "nosniff");
    assert.equal(page.headers.get("cache-control"), "no-cache");
    assert.equal((await fetch(`${origin}/kibiina/x.wasm`)).headers.get("content-type"), "application/wasm");
    assert.equal((await fetch(`${origin}/nope.js`)).status, 404);
  });

  it("never serves dotfiles, a path outside the folder, or a write", async () => {
    const { origin } = await begin();
    assert.equal((await fetch(`${origin}/.secret`)).status, 404);
    assert.equal((await fetch(`${origin}/%2e%2e/%2e%2e/etc/passwd`)).status, 404);
    assert.equal((await fetch(`${origin}/..%2f..%2fetc%2fpasswd`)).status, 404);
    assert.equal((await fetch(`${origin}/app.js`, { method: "PUT", body: "x", headers: auth })).status, 405);
  });

  it("keeps the store under /store/ and still demands the token there", async () => {
    const { origin } = await begin();
    assert.equal((await fetch(`${origin}/store/a/b.seg`)).status, 401);
    assert.equal((await fetch(`${origin}/store/?list=`)).status, 401);
    assert.equal((await fetch(`${origin}/store/a/b.seg`, { method: "PUT", body: "one", headers: { "if-none-match": "*", ...auth } })).status, 201);
    assert.equal((await fetch(`${origin}/store/a/b.seg`, { method: "PUT", body: "two", headers: { "if-none-match": "*", ...auth } })).status, 412);
    assert.equal(await (await fetch(`${origin}/store/a/b.seg`, { headers: auth })).text(), "one");
    assert.deepEqual(await (await fetch(`${origin}/store/?list=a/`, { headers: auth })).json(), ["a/b.seg"]);
    // The store is not also at the root: that is the app's.
    assert.equal((await fetch(`${origin}/a/b.seg`, { headers: auth })).status, 404);
  });

  it("answers its own page but no other origin, even with the right token", async () => {
    const { origin } = await begin();
    const host = new URL(origin).host;
    const same = await fetch(`${origin}/store/?list=`, { headers: { ...auth, origin: `https://${host}` } });
    assert.equal(same.status, 200);
    assert.equal(same.headers.get("access-control-allow-origin"), `https://${host}`);
    const other = await fetch(`${origin}/store/?list=`, { headers: { ...auth, origin: "https://elsewhere.example" } });
    assert.equal(other.status, 403);
    const pre = await fetch(`${origin}/store/x`, { method: "OPTIONS", headers: { origin: "https://elsewhere.example", "access-control-request-method": "PUT" } });
    assert.equal(pre.headers.get("access-control-allow-origin"), null);
  });

  it("accepts the Host a tunnel gives it", async () => {
    const { origin } = await begin();
    const { port } = new URL(origin);
    const status = await new Promise((resolve, reject) => {
      const r = request({ host: "127.0.0.1", port, path: "/store/?list=", headers: { host: "random-words.tunnel.example", ...auth } }, (res) => {
        res.resume();
        resolve(res.statusCode);
      });
      r.on("error", reject);
      r.end();
    });
    assert.equal(status, 200);
  });
});

// What Android does: every hard link is refused, and not as "exists" (G-270, G-294).
const noLinks = `data:text/javascript,${encodeURIComponent(
  'import fs from "node:fs/promises"; import { syncBuiltinESMExports } from "node:module";' +
    'fs.link = async () => { throw Object.assign(new Error("refused"), { code: "EPERM" }); }; syncBuiltinESMExports();',
)}`;

describe("a place that refuses hard links (G-294)", () => {
  const begin = () => start([], { NODE_OPTIONS: `--import=${noLinks}` });

  it("still writes a name once and never replaces it", async () => {
    const { base, dir } = await begin();
    assert.equal((await put(base, "a/b.seg", "one")).status, 201);
    assert.equal((await put(base, "a/b.seg", "two")).status, 412);
    assert.equal(await (await fetch(`${base}/a/b.seg`)).text(), "one");
    assert.deepEqual(readdirSync(join(dir, "a")), ["b.seg"], "no claim or staged file is left");
  });

  it("lets exactly one of many writers at once win", async () => {
    const { base, dir } = await begin();
    const replies = await Promise.all(Array.from({ length: 24 }, (_, i) => put(base, "one.seg", `writer ${i}`)));
    const codes = replies.map((r) => r.status);
    assert.equal(codes.filter((c) => c === 201).length, 1, codes.join(","));
    assert.ok(codes.every((c) => c === 201 || c === 412 || c === 503), codes.join(","));
    assert.equal(await (await fetch(`${base}/one.seg`)).text(), `writer ${codes.indexOf(201)}`);
    assert.deepEqual(readdirSync(dir), ["one.seg"]);
  });

  it("takes over a claim a stopped writer left, but not a young one", async () => {
    const { base, dir } = await begin();
    const claim = join(dir, ".claim-x.seg");
    writeFileSync(claim, "");
    assert.equal((await put(base, "x.seg", "later")).status, 503, "a young claim is a writer at work");
    const old = new Date(Date.now() - 60_000);
    utimesSync(claim, old, old);
    assert.equal((await put(base, "x.seg", "later")).status, 201);
  });
});
