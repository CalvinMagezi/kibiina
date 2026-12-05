// Tests for the reference blind store. Run: node --test tools/
// Each test starts the server on a free port with its own folder.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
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
