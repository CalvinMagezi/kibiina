// Updates of the browser app (ADR-0061): the guard takes only a whole, newer
// release from the pinned publisher, keeps the old one until every file is
// here, and goes back by itself when the new one does not start. Each test
// publishes versions into its own copy of the built app.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, extname, join, normalize } from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const { chromium } = require("playwright");
const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const built = join(root, "examples", "ledger-pwa", "dist");
const kibiina = join(root, "target", "debug", "kibiina");
const key = process.env.KIBIINA_APP_KEY;
// Key files are locked (ADR-0060): the throwaway passphrase goes in on standard input.
const passphrase = `${process.env.KIBIINA_THROWAWAY_PASSPHRASE}\n`;
const publisher = (args) => execFileSync(kibiina, args, { input: passphrase, stdio: ["pipe", "ignore", "ignore"] });
const PORT = 8953;
// The guard's own files: in the built folder, never part of a release.
const GUARD_FILES = new Set(["sw.js", "guard", "release.kib", "kibiina-start.js"]);

let browser;
let server;
let site;
let work;
/** Every path the host was asked for: what an update costs a phone. */
let asked = [];

const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".wasm": "application/wasm", ".webmanifest": "application/manifest+json", ".png": "image/png" };

before(async () => {
  assert.ok(key, "KIBIINA_APP_KEY is set by scripts/web-test.sh");
  work = mkdtempSync(join(tmpdir(), "kibiina-guard-"));
  site = join(work, "site");
  cpSync(built, site, { recursive: true });
  server = createServer((req, res) => {
    const path = new URL(req.url, "http://x").pathname;
    asked.push(path);
    const file = normalize(join(site, path === "/" ? "index.html" : path));
    try {
      if (!file.startsWith(site)) throw new Error("outside");
      const body = readFileSync(file);
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream", "cache-control": "no-cache" });
      res.end(body);
    } catch {
      res.writeHead(404);
      res.end("none");
    }
  });
  await new Promise((resolve) => server.listen(PORT, "127.0.0.1", resolve));
  browser = await chromium.launch();
});

after(async () => {
  await browser?.close();
  server?.close();
  rmSync(work, { recursive: true, force: true });
});

/** Put the built app back, as version 100 signed by the pinned key. */
function reset() {
  cpSync(built, site, { recursive: true, force: true });
}

/**
 * Publish `version`: the built app with `change` applied to it, signed and laid
 * on the host. `onHost` can then spoil what the host serves.
 */
function publish(version, change, { signer = key, witness, onHost } = {}) {
  const app = mkdtempSync(join(work, "app-"));
  cpSync(built, app, { recursive: true, filter: (from) => !GUARD_FILES.has(from.slice(built.length + 1)) });
  change(app);
  const file = join(app, "..", `v${version}-${Math.random().toString(36).slice(2)}.kibapp`);
  publisher(["app", "pack", app, "--app", "ledger", "--version", String(version), "--key", signer, "--out", file]);
  if (witness) publisher(["app", "approve", file, "--key", witness, "--out", file]);
  execFileSync("node", [join(root, "scripts", "web-release.mjs"), file, join(site, "release.kib")]);
  cpSync(app, site, { recursive: true, force: true });
  onHost?.(site);
}

const retitle = (title) => (dir) => {
  const page = join(dir, "index.html");
  writeFileSync(page, readFileSync(page, "utf8").replace(/<title>[^<]*<\/title>/, `<title>${title}</title>`));
};

/** A browser that has installed the app and is served by the guard. */
async function install(prepare) {
  reset();
  prepare?.();
  const context = await browser.newContext({ serviceWorkers: "allow" });
  const page = await context.newPage();
  await page.goto(`http://127.0.0.1:${PORT}/`);
  await page.waitForFunction(() => navigator.serviceWorker.controller);
  await page.reload();
  await page.waitForFunction(() => window.__kibiina);
  return { context, page };
}

const check = (page) => page.evaluate(() => window.kibiinaGuard.check());
const status = (page) => page.evaluate(() => window.kibiinaGuard.status());

/** Apply what is pending and wait for the page the guard reloads. */
async function apply(page, title) {
  await page.click("#update-go");
  await page.waitForFunction((t) => document.title === t, title);
}

test("a signed update is offered, fetches only what changed, and switches when asked", async () => {
  const a = await install();
  publish(101, retitle("Ledger two"));
  asked = [];
  const found = await check(a.page);
  assert.equal(found.result, "ready", JSON.stringify(found));
  assert.equal(await a.page.title(), "Kibiina ledger", "nothing changes before the person says so");
  await a.page.waitForSelector("#update-go", { state: "visible" });
  await apply(a.page, "Ledger two");
  assert.deepEqual(asked.filter((p) => p !== "/sw.js").sort(), ["/index.html", "/release.kib"], "only what changed is fetched");
  await a.page.waitForFunction(async () => (await window.kibiinaGuard.status()).running.version === 101);
  // Offline, the new version still opens.
  await a.context.setOffline(true);
  await a.page.reload();
  await a.page.waitForFunction(() => window.__kibiina);
  assert.equal(await a.page.title(), "Ledger two");
  await a.context.close();
});

test("another publisher, an older version and a spoiled file are all refused", async () => {
  const a = await install();
  const stranger = join(work, "stranger.key");
  publisher(["app", "key", "new", stranger]);

  publish(500, retitle("From a stranger"), { signer: stranger });
  assert.deepEqual([(await check(a.page)).code], ["wrong-publisher"]);
  await a.page.waitForFunction(() => /NOT signed by us/.test(document.getElementById("guard-text").textContent));

  publish(99, retitle("Old"));
  assert.equal((await check(a.page)).code, "older");

  publish(102, retitle("Spoiled"), {
    onHost: (dir) => writeFileSync(join(dir, "index.html"), "<title>Planted</title><script src=x.js></script>"),
  });
  assert.equal((await check(a.page)).result, "unfinished");

  writeFileSync(join(site, "release.kib"), "not a release");
  assert.equal((await check(a.page)).code, "damaged");

  await a.page.reload();
  await a.page.waitForFunction(() => window.__kibiina);
  assert.equal(await a.page.title(), "Kibiina ledger");
  const s = await status(a.page);
  assert.equal(s.running.version, 100);
  assert.ok(!s.pending);
  await a.context.close();
});

test("a file the release does not name is not served, even if the host has it", async () => {
  const a = await install();
  writeFileSync(join(site, "planted.js"), "self.planted = true;");
  mkdirSync(join(site, "store"), { recursive: true });
  writeFileSync(join(site, "store", "planted.js"), "self.planted = true;");
  const got = await a.page.evaluate(async () => {
    const run = (src) =>
      new Promise((resolve) => {
        const script = document.createElement("script");
        script.src = src;
        script.onload = () => resolve("ran");
        script.onerror = () => resolve("refused");
        document.body.append(script);
      });
    return [(await fetch("planted.js")).status, (await fetch("guard/guard.js")).status, await run("planted.js"), await run("store/planted.js")];
  });
  assert.deepEqual(got, [404, 404, "refused", "refused"]);
  await a.context.close();
});

test("an update cut short leaves the old version and finishes on the next try", async () => {
  const a = await install();
  // Files are fetched in the release's order, so this one is asked for last.
  publish(103, (dir) => {
    retitle("Ledger three")(dir);
    writeFileSync(join(dir, "zz-note.txt"), "a new file");
  }, { onHost: (dir) => rmSync(join(dir, "zz-note.txt")) });
  assert.equal((await check(a.page)).result, "unfinished");
  await a.page.reload();
  await a.page.waitForFunction(() => window.__kibiina);
  assert.equal(await a.page.title(), "Kibiina ledger");
  writeFileSync(join(site, "zz-note.txt"), "a new file");
  asked = [];
  assert.equal((await check(a.page)).result, "ready");
  assert.ok(!asked.includes("/index.html"), "what already arrived is not fetched again");
  await a.context.close();
});

test("a version that does not start is put aside after two openings, with no signal", async () => {
  const a = await install();
  publish(104, (dir) => {
    retitle("Broken")(dir);
    writeFileSync(join(dir, "app.js"), "throw new Error('broken on purpose');");
  });
  assert.equal((await check(a.page)).result, "ready");
  await apply(a.page, "Broken");
  await a.context.setOffline(true);
  // Openings closer than 20 seconds count once (ADR-0048).
  for (let i = 0; i < 2; i++) {
    await a.page.waitForTimeout(21_000);
    await a.page.reload();
  }
  await a.page.waitForFunction(() => window.__kibiina);
  assert.equal(await a.page.title(), "Kibiina ledger");
  await a.page.waitForFunction(() => /did not work/.test(document.getElementById("guard-text").textContent));
  // The bad version is not offered again.
  await a.context.setOffline(false);
  assert.equal((await check(a.page)).code, "went-back");
  await a.context.close();
});

test("a person can go back one version, and a newer one is still taken", async () => {
  const a = await install();
  publish(105, retitle("Ledger five"));
  await check(a.page);
  await apply(a.page, "Ledger five");
  await a.page.waitForSelector("#guard-back", { state: "visible" });
  a.page.once("dialog", (d) => d.accept());
  await a.page.click("#guard-back");
  await a.page.waitForFunction(() => document.title === "Kibiina ledger");
  assert.equal((await check(a.page)).code, "went-back");
  publish(106, retitle("Ledger six"));
  assert.equal((await check(a.page)).result, "ready");
  await apply(a.page, "Ledger six");
  await a.context.close();
});

/** What a key command prints, without the spaces and line ends. */
const read = (args) => execFileSync(kibiina, args, { input: passphrase, stdio: ["pipe", "pipe", "ignore"] }).toString().replace(/\s/g, "");

test("with a second signer, an update runs only once they approve it (ADR-0063)", async () => {
  const dir = mkdtempSync(join(work, "two-"));
  const witness = join(dir, "witness.key");
  const signer = join(dir, "publisher.key");
  publisher(["app", "key", "new", witness]);
  publisher(["app", "key", "new", signer, "--witness", read(["app", "key", "witness-id", witness])]);
  const pin = read(["app", "key", "show", signer]);
  // A browser whose guard pins that publisher, installed from an approved release.
  const a = await install(() => {
    const sw = join(site, "sw.js");
    writeFileSync(sw, readFileSync(sw, "utf8").replace(/const PIN = "[0-9a-f]{64}"/, `const PIN = "${pin}"`));
    publish(100, () => {}, { signer, witness });
  });
  assert.equal((await status(a.page)).running.version, 100);

  publish(101, retitle("One signer"), { signer });
  assert.equal((await check(a.page)).code, "not-approved");
  await a.page.waitForFunction(() => /second signer/.test(document.getElementById("guard-text").textContent));
  assert.equal(await a.page.title(), "Kibiina ledger");

  publish(101, retitle("Two signers"), { signer, witness });
  assert.equal((await check(a.page)).result, "ready");
  await apply(a.page, "Two signers");
  await a.context.close();
});
