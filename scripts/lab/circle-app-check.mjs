// A circle app in a real browser (ADR-0058): the engine serves the sample milk
// log, the page saves a record through window.kibiina, and the page cannot
// reach anything else. Opt in: needs Playwright and a browser.
//
//   cargo build -p kibiina-cli
//   node scripts/lab/circle-app-check.mjs
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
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
const file = join(dir, "milk-log-1.kibapp");
// A throwaway key: the passphrase comes down the pipe.
const input = "throwaway lab passphrase for one run\n";
const quiet = { input, stdio: ["pipe", "ignore", "inherit"] };
execFileSync(bin, ["app", "key", "new", key], quiet);
execFileSync(bin, ["app", "pack", join(root, "examples/milk-log"), "--app", "milk-log",
  "--version", "1", "--key", key, "--out", file], quiet);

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

// Somewhere a page must not be able to reach.
let reached = 0;
const outside = createServer((_, res) => { reached++; res.end("x"); });
await new Promise((up) => outside.listen(0, "127.0.0.1", up));
const elsewhere = `http://127.0.0.1:${outside.address().port}/`;

let browser;
try {
  await ask("circle.create", { device_name: "Record keeper phone", circle_name: "Example farm" });
  const added = await ask("apps.add_file", { path: file });
  await ask("apps.install", { app: "milk-log", pin: added.publisher });
  const { url } = await ask("apps.open", { app: "milk-log" });

  browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 360, height: 720 } });
  const problems = [];
  page.on("pageerror", (e) => problems.push(e.message));
  await page.goto(url);
  await page.getByText("Record keeper phone").waitFor();
  if (page.url().includes("kibiina=")) fail("the ticket stayed in the address");
  await page.getByLabel("Cow").fill("4");
  await page.getByLabel("Litres").fill("19");
  await page.getByRole("button", { name: "Save" }).click();
  await page.getByText("Today: 19 litres").waitFor();
  const records = (await ask("records.list", {})).records;
  if (records[0]?.text !== "Cow 4: 19 litres" || records[0]?.kind !== "web.milk-log.milk") {
    fail("the record did not arrive: " + JSON.stringify(records));
  }
  // A reload keeps the tab's key; the used ticket is gone from the address.
  await page.reload();
  await page.getByText("Today: 19 litres").waitFor();

  // The box: no network, no inline script, no eval.
  const tried = await page.evaluate(async (elsewhere) => {
    const out = {};
    out.fetch = await fetch(elsewhere).then(() => "reached", () => "blocked");
    out.image = await new Promise((done) => {
      const i = new Image();
      i.onload = () => done("reached");
      i.onerror = () => done("blocked");
      i.src = elsewhere + "i.png";
    });
    navigator.sendBeacon && navigator.sendBeacon(elsewhere, "x");
    try { new WebSocket(elsewhere.replace("http", "ws")); out.socket = "made"; } catch { out.socket = "blocked"; }
    const s = document.createElement("script");
    s.textContent = "window.inline = true";
    document.body.append(s);
    out.inline = window.inline ? "ran" : "blocked";
    // Even one of the app's own files may not become a worker.
    out.worker = await navigator.serviceWorker.register("app.js").then(() => "made", () => "refused");
    out.workers = (await navigator.serviceWorker.getRegistrations()).length;
    return out;
  }, elsewhere);
  await page.waitForTimeout(500);
  if (tried.fetch !== "blocked" || tried.image !== "blocked" || tried.inline !== "blocked" || tried.worker !== "refused" || tried.workers !== 0) {
    fail("the box leaks: " + JSON.stringify(tried));
  }
  if (reached !== 0) fail(`the page reached outside ${reached} time(s)`);

  // Another tab without the ticket gets the files and nothing else.
  const other = await (await browser.newContext()).newPage();
  await other.goto(new URL("/", url).href);
  await other.getByText("Open this app from inside Kibiina.").waitFor();
  if (problems.length) fail("page errors: " + problems.join("; "));
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
  console.log("circle app check: ok");
} finally {
  await browser?.close();
  outside.close();
  engine.stdin.end();
  await new Promise((done) => engine.on("exit", done));
  rmSync(dir, { recursive: true, force: true });
}
