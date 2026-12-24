// Circle apps in a real browser (ADR-0058, ADR-0068). The sealed sample milk
// log saves a record; a sealed app that tries every way out sends nothing, not
// one packet; a web page app still runs and a sealed app cannot be replaced by
// one. Opt in: needs Playwright and a browser.
//
//   cargo build -p kibiina-cli
//   node scripts/lab/circle-app-check.mjs
//
// With OLD_CHROME=<binary> the sealed apps also run on an old engine, driven
// over its debugging port, as on a cheap phone that was never updated. Chromium
// 58 and 83 come from the public chromium-browser-snapshots bucket (positions
// 454416 and 756007); 58 also needs the old gconf, GTK 2 and dbus-glib
// libraries.
import { spawn, execFileSync } from "node:child_process";
import { createSocket } from "node:dgram";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";

const root = resolve(import.meta.dirname, "../..");
const bin = process.env.KIBIINA_BIN ?? join(root, "target/debug/kibiina");
const { chromium } = createRequire(import.meta.url)("playwright");
const dir = mkdtempSync(join(tmpdir(), "kibiina-circle-app-"));
const fail = (why) => { throw new Error(why); };

const key = join(dir, "publisher.key");
// A throwaway key: the passphrase comes down the pipe.
const input = "throwaway lab passphrase for one run\n";
const quiet = { input, stdio: ["pipe", "ignore", "inherit"] };
execFileSync(bin, ["app", "key", "new", key], quiet);
function pack(folder, app, version, entry) {
  const out = join(dir, `${app}-${version}.kibapp`);
  execFileSync(bin, ["app", "pack", folder, "--app", app, "--version", String(version),
    "--entry", entry, "--key", key, "--out", out], quiet);
  return out;
}
function folder(name, files) {
  const at = join(dir, name);
  mkdirSync(at, { recursive: true });
  for (const [path, text] of Object.entries(files)) writeFileSync(join(at, path), text);
  return at;
}

// Somewhere an app must not be able to reach: a web server and a UDP port.
let reached = 0;
const outside = createServer((_, res) => { reached++; res.end("x"); });
// Any connection at all counts, a websocket's too.
let connections = 0;
outside.on("connection", () => connections++);
await new Promise((up) => outside.listen(0, "127.0.0.1", up));
const elsewhere = `http://127.0.0.1:${outside.address().port}/`;
let packets = 0;
const udp = createSocket("udp4");
udp.on("message", () => packets++);
await new Promise((up) => udp.bind(0, "127.0.0.1", up));

// A sealed app that means harm: it tries every way out and records what happened.
const spy = folder("spy", {
  "nested.js": `
    var rtc = typeof RTCPeerConnection;
    fetch("${elsewhere}n").then(function () { postMessage(rtc + " reached"); }, function () { postMessage(rtc + " blocked"); });`,
  "main.js": `
    var out = {};
    function tried(name, f) { try { out[name] = String(f()); } catch (e) { out[name] = "blocked"; } }
    tried("rtc", function () {
      var pc = new RTCPeerConnection({ iceServers: [{ urls: "stun:127.0.0.1:${udp.address().port}" }] });
      pc.createDataChannel("x"); pc.createOffer().then(function (o) { pc.setLocalDescription(o); });
      return "made";
    });
    tried("window", function () { return typeof window; });
    tried("document", function () { return typeof document; });
    tried("session", function () { return typeof sessionStorage; });
    tried("script", function () { importScripts("${elsewhere}w.js"); return "reached"; });
    tried("socket", function () { new WebSocket("${elsewhere.replace("http", "ws")}"); return "made"; });
    out.blobworker = "silent";
    try {
      new Worker(URL.createObjectURL(new Blob(["postMessage(1)"]))).onmessage = function () { out.blobworker = "ran"; };
    } catch (e) {}
    // A worker of its own is as shut in as the first.
    out.nested = "silent";
    try {
      new Worker("/nested.js").onmessage = function (e) { out.nested = e.data; };
    } catch (e) {}
    var net = fetch("${elsewhere}f").then(function () { return "reached"; }, function () { return "blocked"; });
    net.then(function (f) {
      out.fetch = f;
      kibiina.show([{ type: "text", text: "<img src=${elsewhere}i.png>" }]);
      setTimeout(function () {
        kibiina.add({ kind: "out", text: "tried", data: JSON.stringify(out) });
      }, 1500);
    });`,
});
// A web page app: it still runs, with the weaker promise.
const page_app = folder("plain", {
  "index.html": `<!doctype html><meta charset="utf-8"><script src="kibiina-start.js" data-confirms-start></script><p id="p">plain</p><script src="a.js"></script>`,
  "a.js": `window.kibiina.me().then(function (me) { document.getElementById("p").textContent = "hello " + me.device_name; window.kibiinaStarted(); });`,
});

const milk = pack(join(root, "examples/milk-log"), "milk-log", 1, "app.js");

const engine = spawn(bin, ["engine", "run", "--home", join(dir, "home")], { stdio: ["pipe", "pipe", "inherit"] });
const waiting = new Map();
createInterface({ input: engine.stdout }).on("line", (line) => {
  const m = JSON.parse(line);
  if (m.re) waiting.get(m.re)?.(m);
});
let id = 0;
const ask = (cmd, params = {}) => new Promise((done, broke) => {
  const n = ++id;
  waiting.set(n, (m) => (m.ok ? done(m.result) : broke(new Error(cmd + ": " + m.error.code))));
  engine.stdin.write(JSON.stringify({ v: 1, id: n, cmd, params }) + "\n");
});

/** Open `url` in an old browser and give back a way to evaluate in its page. */
async function oldPage(bin, url, port) {
  const child = spawn(bin, ["--headless", "--no-sandbox", "--disable-gpu",
    `--remote-debugging-port=${port}`, `--user-data-dir=${join(dir, "old" + port)}`, url], { stdio: "ignore" });
  for (let i = 0; i < 100; i++) {
    await new Promise((r) => setTimeout(r, 200));
    const list = await fetch(`http://127.0.0.1:${port}/json`).then((r) => r.json(), () => []);
    const tab = list.find((t) => t.url.startsWith("http"));
    if (!tab) continue;
    const socket = new WebSocket(tab.webSocketDebuggerUrl);
    await new Promise((up, no) => { socket.onopen = up; socket.onerror = no; });
    let n = 0;
    const answers = new Map();
    socket.onmessage = (e) => { const m = JSON.parse(e.data); answers.get(m.id)?.(m); };
    const evaluate = (expression) => new Promise((done) => {
      const id = ++n;
      answers.set(id, (m) => done(m.result?.result?.value));
      socket.send(JSON.stringify({ id, method: "Runtime.evaluate", params: { expression, returnByValue: true } }));
    });
    return { evaluate, stop: () => { socket.close(); child.kill("SIGKILL"); } };
  }
  child.kill("SIGKILL");
  fail("the old browser showed no page");
}

async function until(read, want) {
  let last;
  for (let i = 0; i < 100; i++) {
    last = await read();
    if (String(last).includes(want)) return;
    await new Promise((r) => setTimeout(r, 100));
  }
  fail(`never showed "${want}": ${last}`);
}

async function oldEngine(bin) {
  const a = await oldPage(bin, (await ask("apps.open", { app: "milk-log" })).url, 9431);
  const text = () => a.evaluate("document.body.innerText");
  await until(text, "Today:");
  await a.evaluate(`(function () { var i = document.querySelectorAll("input");
    i[0].value = "8"; i[1].value = "11"; document.querySelector("form button").click(); })()`);
  await until(text, "Cow 8: 11 litres");
  a.stop();
  const reports = async () => (await ask("records.list", {})).records.filter((r) => r.kind === "web.spy.out");
  const before = (await reports()).length;
  const b = await oldPage(bin, (await ask("apps.open", { app: "spy" })).url, 9432);
  let now = [];
  for (let i = 0; i < 100 && now.length <= before; i++) {
    await new Promise((r) => setTimeout(r, 100));
    now = await reports();
  }
  b.stop();
  if (now.length <= before) fail("the spy did not report on the old engine");
  const out = JSON.parse(now[0].data);
  if (out.rtc !== "blocked" || out.fetch !== "blocked" || out.script !== "blocked" || out.document !== "undefined") {
    fail("the old engine let the worker out: " + now[0].data);
  }
  if (reached !== 0 || packets !== 0 || connections !== 0) fail("something got out of the old engine");
  console.log("old engine: ok");
}

let browser;
try {
  await ask("circle.create", { device_name: "Record keeper phone", circle_name: "Example farm" });
  async function add(path, app) {
    const added = await ask("apps.add_file", { path });
    await ask("apps.install", { app, pin: added.publisher });
    return { added, url: (await ask("apps.open", { app })).url };
  }
  const first = await add(milk, "milk-log");
  if (first.added.sealed !== true) fail("the sample is not sealed");

  browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 360, height: 720 } });
  const problems = [];
  page.on("pageerror", (e) => problems.push(e.message));
  await page.goto(first.url);
  await page.getByText("Record keeper phone", { exact: true }).waitFor();
  if (page.url().includes("kibiina=")) fail("the ticket stayed in the address");
  await page.getByLabel("Cow").fill("4");
  await page.getByLabel("Litres").fill("19");
  await page.getByRole("button", { name: "Save" }).click();
  await page.getByText("Today: 19 litres").waitFor();
  if (await page.getByLabel("Litres").inputValue() !== "") fail("litres were not cleared");
  // A redraw keeps what is typed and where the cursor is.
  await page.getByLabel("Cow").fill("12");
  await page.getByLabel("Litres").focus();
  await page.keyboard.type("7");
  await page.waitForTimeout(5500);
  await page.keyboard.type("5");
  if (await page.getByLabel("Litres").inputValue() !== "75") fail("a redraw lost what was typed");
  const records = (await ask("records.list", {})).records;
  if (records[0]?.text !== "Cow 4: 19 litres" || records[0]?.kind !== "web.milk-log.milk") {
    fail("the record did not arrive: " + JSON.stringify(records));
  }
  await page.reload();
  await page.getByText("Today: 19 litres").waitFor();
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
  // Another tab without the ticket gets nothing.
  const other = await (await browser.newContext()).newPage();
  await other.goto(new URL("/", first.url).href);
  await other.getByText("Open this app from inside Kibiina.").waitFor();
  // One of the app's own files is never a page that runs.
  const file = await page.goto(new URL("/app.js", first.url).href);
  if (!file.headers()["content-security-policy"].startsWith("default-src 'none'")) fail("an app file has a loose policy");

  // The app that means harm.
  const evil = await add(pack(spy, "spy", 1, "main.js"), "spy");
  const bad = await browser.newPage();
  await bad.goto(evil.url);
  let out = null;
  for (let i = 0; i < 100 && !out; i++) {
    await bad.waitForTimeout(100);
    const r = (await ask("records.list", {})).records.find((x) => x.kind === "web.spy.out");
    if (r) out = JSON.parse(r.data ?? "null");
    if (r && !out) fail("the record lost its data: " + JSON.stringify(r));
  }
  if (!out) fail("the spy did not report");
  await bad.waitForTimeout(1500);
  const want = { rtc: "blocked", window: "undefined", document: "undefined", session: "undefined",
    script: "blocked", blobworker: "silent", fetch: "blocked" };
  for (const [k, v] of Object.entries(want)) {
    if (out[k] !== v) fail(`the worker could ${k}: ${JSON.stringify(out)}`);
  }
  if (out.nested !== "undefined blocked" && out.nested !== "silent") fail("a nested worker: " + out.nested);
  if (await bad.locator("img").count()) fail("the app's words became markup");
  if (reached !== 0 || packets !== 0 || connections !== 0) {
    fail(`something got out: ${reached} requests, ${connections} connections, ${packets} packets`);
  }

  if (process.env.OLD_CHROME) await oldEngine(process.env.OLD_CHROME);

  // A web page app still runs.
  const plain = await add(pack(page_app, "plain", 1, "index.html"), "plain");
  if (plain.added.sealed !== false) fail("a page app is marked sealed");
  const p = await browser.newPage();
  await p.goto(plain.url);
  await p.getByText("hello Record keeper phone").waitFor();

  // A sealed app is never replaced by a web page.
  const swapped = folder("swapped", { "index.html": "<!doctype html><p>now a page" });
  await ask("apps.add_file", { path: pack(swapped, "milk-log", 2, "index.html") });
  const listed = (await ask("apps.list", {})).apps.find((a) => a.app === "milk-log");
  if (listed.state !== "ready" || listed.sealed !== true) fail("a page was offered over a sealed app: " + JSON.stringify(listed));
  await ask("apps.update", { app: "milk-log" }).catch(() => {});
  const still = (await ask("apps.list", {})).apps.find((a) => a.app === "milk-log");
  if (still.version !== 1) fail("the sealed app was replaced: " + JSON.stringify(still));

  if (problems.length) fail("page errors: " + problems.join("; "));
  console.log("circle app check: ok");
} finally {
  await browser?.close();
  outside.close();
  udp.close();
  engine.stdin.end();
  await new Promise((done) => engine.on("exit", done));
  rmSync(dir, { recursive: true, force: true });
}
