// Browser scenarios for the ledger testbed, in headless Chromium. Each "device"
// is its own browser context, so it has its own IndexedDB, as two phones would.
// Chromium is not Safari: a pass here says nothing about the iPad (S40 to S44
// still have to be run there, by hand, and recorded in docs/LAB.md).
//
//   ./scripts/web-test.sh
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const { chromium } = require("playwright");
const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..", "..", "..");

const STORE_PORT = 18787;
const APP_PORT = 18080;
const APP = `http://127.0.0.1:${APP_PORT}/`;
const STORE = `http://127.0.0.1:${STORE_PORT}`;

let browser;
let storeDir;
const servers = [];

function serve(script, args) {
  const p = spawn("node", [join(root, "tools", script), ...args], { stdio: "ignore" });
  servers.push(p);
  return p;
}

async function waitFor(url) {
  for (let i = 0; i < 50; i++) {
    try {
      await fetch(url);
      return;
    } catch {
      await new Promise((r) => setTimeout(r, 100));
    }
  }
  throw new Error(`${url} did not start`);
}

before(async () => {
  storeDir = mkdtempSync(join(tmpdir(), "kibiina-web-store-"));
  serve("blind-server.mjs", ["--dir", storeDir, "--port", String(STORE_PORT)]);
  serve("static-server.mjs", [join(root, "examples", "ledger-pwa", "dist"), String(APP_PORT)]);
  await waitFor(`${STORE}/?list=`);
  await waitFor(APP);
  browser = await chromium.launch();
});

after(async () => {
  await browser?.close();
  servers.forEach((s) => s.kill());
  rmSync(storeDir, { recursive: true, force: true });
});

/** A fresh device: its own context, so its own database. */
async function device(name) {
  const context = await browser.newContext({ serviceWorkers: "allow" });
  await context.addInitScript((label) => localStorage.setItem("kibiina.label", label), name);
  const page = await context.newPage();
  page.on("pageerror", (e) => console.error(`[${name}] page error:`, e.message));
  await page.goto(`${APP}?store=${encodeURIComponent(STORE)}`);
  await page.waitForFunction(() => window.__kibiina);
  return { name, context, page };
}

const openDetails = (page) => page.evaluate(() => document.querySelectorAll("details").forEach((d) => (d.open = true)));
const text = (page, sel) => page.locator(sel).innerText();
const rows = (page) => page.locator("#rows tr").allInnerTexts();

async function startCircle(d) {
  await d.page.click("#create");
  const words = await d.page.locator(".words li").allInnerTexts();
  await d.page.check("#written");
  await d.page.click("#done");
  await d.page.waitForSelector("#add");
  return words;
}

async function addRecord(d, kind, what, amount = "") {
  await d.page.selectOption("#kind", kind);
  await d.page.fill("#text", what);
  await d.page.fill("#amount", amount);
  await d.page.click("#add");
  await d.page.waitForFunction((w) => [...document.querySelectorAll("#rows td")].some((t) => t.textContent.includes(w)), what);
}

async function syncNow(d) {
  await d.page.click("#sync");
  await d.page.waitForFunction(() => document.getElementById("notice")?.textContent.startsWith("Done"));
}

async function letIn(owner, joiner, role = "writer") {
  const request = await text(joiner.page, "#req");
  await openDetails(owner.page);
  await owner.page.fill("#rq", request);
  await owner.page.selectOption("#role", role);
  await owner.page.click("#invite");
  await owner.page.waitForFunction(() => document.getElementById("invout")?.textContent.startsWith("kib1-inv-"));
  const invite = await text(owner.page, "#invout");
  await joiner.page.fill("#inv", invite);
  await joiner.page.click("#join");
  await joiner.page.waitForSelector("#add", { timeout: 20000 });
}

test("two devices, one circle: join by code, write, sync, both see both", async () => {
  const a = await device("owner");
  const words = await startCircle(a);
  assert.equal(words.length, 8);
  await addRecord(a, "ledger.sale", "12 litres of milk", "36000");
  await syncNow(a);

  const b = await device("manager");
  await letIn(a, b);
  await syncNow(b);
  assert.ok((await rows(b.page)).some((r) => r.includes("12 litres of milk")), "the manager sees the owner's record");
  await addRecord(b, "ledger.expense", "bought feed", "50000");
  await syncNow(b);
  await syncNow(a);
  const seenByOwner = await rows(a.page);
  assert.ok(seenByOwner.some((r) => r.includes("bought feed") && r.includes("manager")), "the owner sees the manager's record with the manager's name");
  assert.ok(seenByOwner.some((r) => r.includes("You") && r.includes("12 litres of milk")), "and their own, as You");
  assert.equal((await rows(a.page)).length, (await rows(b.page)).length);
  // Health says plainly what is wrong: one place, never tested.
  assert.match(await text(a.page, "#health"), /Not yet proven|At risk/);
  await a.context.close();
  await b.context.close();
});

test("S43: a second window of the same device cannot write, and takes over when the first closes", async () => {
  const a = await device("lock");
  const second = await a.context.newPage();
  await second.goto(APP);
  await second.waitForFunction(() => window.__kibiina);
  assert.equal(await second.evaluate(() => window.__kibiina.isWriter), false);
  assert.match(await text(second, "#notice"), /only shows the records/);
  const refused = await second.evaluate(() => window.__kibiina.append("ledger.note", "x").then(() => "wrote", (e) => e.message));
  assert.match(refused, /Another window/);
  assert.equal(await a.page.evaluate(() => window.__kibiina.isWriter), true);
  await a.page.close();
  await second.waitForFunction(() => window.__kibiina.isWriter, null, { timeout: 10000 });
  await a.context.close();
});

test("S40: a change that never reached the database is not there after a crash, and the chain goes on without a gap", async () => {
  const a = await device("crash");
  await startCircle(a);
  await addRecord(a, "ledger.note", "kept one");
  await addRecord(a, "ledger.note", "kept two");
  // Do half a write: the engine accepts it in memory and the page dies before it is saved.
  await a.page.evaluate(() => {
    window.__kibiina.engine.add("ledger.note", "{\"text\":\"lost in the crash\"}");
  });
  await a.page.close();
  const page = await a.context.newPage();
  await page.goto(APP);
  await page.waitForFunction(() => window.__kibiina);
  const texts = await page.evaluate(() => window.__kibiina.entries().map((e) => e.text));
  assert.ok(texts.some((t) => t.includes("kept two")));
  assert.ok(!texts.some((t) => t.includes("lost in the crash")), "no half entry");
  await page.evaluate(() => window.__kibiina.append("ledger.note", "after the crash"));
  const seqs = await page.evaluate(() => window.__kibiina.entries().map((e) => e.seq));
  assert.deepEqual(seqs, [...seqs].sort((x, y) => x - y));
  assert.equal(new Set(seqs).size, seqs.length, "no repeated seq: the chain has no fork");
  await a.context.close();
});

test("S42: a full device fails loudly, saves nothing and stays consistent", async () => {
  const a = await device("quota");
  await startCircle(a);
  await addRecord(a, "ledger.note", "before the disk filled");
  const before = await a.page.evaluate(() => window.__kibiina.entries().length);
  const message = await a.page.evaluate(async () => {
    const real = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function () {
      throw new DOMException("full", "QuotaExceededError");
    };
    try {
      await window.__kibiina.append("ledger.note", "this will not fit");
      return "no error";
    } catch (e) {
      return e.message;
    } finally {
      IDBObjectStore.prototype.put = real;
    }
  });
  assert.match(message, /full|not saved/i);
  assert.equal(await a.page.evaluate(() => window.__kibiina.entries().length), before, "memory and disk agree: nothing was added");
  await a.page.evaluate(() => window.__kibiina.append("ledger.note", "after making room"));
  assert.equal(await a.page.evaluate(() => window.__kibiina.entries().length), before + 1);
  await a.context.close();
});

test("S44: installed once, the app opens with no signal, saves offline, and sends when the signal returns", async () => {
  const a = await device("offline");
  await startCircle(a);
  await a.page.evaluate(() => navigator.serviceWorker.ready);
  await a.page.waitForFunction(async () => (await caches.keys()).length > 0);
  await a.page.reload();
  await a.page.waitForFunction(() => navigator.serviceWorker.controller);
  await a.context.setOffline(true);
  await a.page.reload();
  await a.page.waitForSelector("#add", { timeout: 15000 });
  assert.equal(await a.page.locator("#net").isVisible(), true, "it says it is offline");
  await addRecord(a, "ledger.sale", "sold while offline", "9000");
  await a.context.setOffline(false);
  await syncNow(a);
  const names = await (await fetch(`${STORE}/?list=`)).json();
  assert.ok(names.length > 0, "the sealed records reached the store");
  await a.context.close();
});

test("S52 in the browser: a lost device is taken out and cannot read what comes after", async () => {
  const a = await device("owner2");
  await startCircle(a);
  const b = await device("lost-ipad");
  await letIn(a, b);
  await syncNow(a);
  await syncNow(b);
  const lost = (await b.page.evaluate(() => window.__kibiina.deviceId)).slice(0, 12);
  await openDetails(a.page);
  a.page.once("dialog", (d) => d.accept());
  await a.page.selectOption("#gone", lost);
  await a.page.click("#remove");
  await addRecord(a, "ledger.note", "written after the removal");
  await syncNow(a);
  await syncNow(b);
  const seenByLost = await b.page.evaluate(() => window.__kibiina.entries().map((e) => e.text));
  assert.ok(!seenByLost.some((t) => t.includes("written after the removal")), "the removed device reads nothing new");
  await a.context.close();
  await b.context.close();
});

test("restore: the eight words bring a blank browser back to the same records", async () => {
  const a = await device("owner3");
  const words = await startCircle(a);
  await addRecord(a, "ledger.sale", "twelve crates", "120000");
  await syncNow(a);
  const blank = await device("new-phone");
  await openDetails(blank.page);
  await blank.page.fill("#words", words.join(" "));
  await blank.page.click("#restore");
  await blank.page.waitForSelector("#add", { timeout: 60000 });
  assert.ok((await rows(blank.page)).some((r) => r.includes("twelve crates")));
  // And a wrong word opens nothing, in plain words.
  const other = await device("wrong-word");
  await openDetails(other.page);
  await other.page.fill("#words", [...words.slice(0, 7), words[0] === "zoo" ? "abandon" : "zoo"].join(" "));
  await other.page.click("#restore");
  await other.page.waitForSelector("#notice:not([hidden])");
  assert.match(await text(other.page, "#notice"), /open nothing/);
  for (const d of [a, blank, other]) await d.context.close();
});

test("a checkpoint and its proof are checked by a page that has no circle", async () => {
  const a = await device("checks");
  await startCircle(a);
  await addRecord(a, "ledger.note", "before");
  const cp = await a.page.evaluate(() => window.__kibiina.checkpoint());
  await addRecord(a, "ledger.note", "after");
  const result = await a.page.evaluate((code) => {
    const proof = window.__kibiina.proof(code);
    const ok = window.__kibiina.verifyProof(code, proof);
    proof[Math.floor(proof.length / 2)] ^= 1;
    let bad = "accepted";
    try {
      window.__kibiina.verifyProof(code, proof);
    } catch (e) {
      bad = "refused";
    }
    return { ok, bad };
  }, cp);
  assert.ok(result.ok.entriesSince >= 1);
  assert.equal(result.bad, "refused");
  await a.context.close();
});

test("a release is trusted only if signed by the pinned key", async () => {
  const a = await device("release");
  const result = await a.page.evaluate(async () => {
    const { RELEASE_PUBLIC_KEY_HEX } = await import("./config.js");
    const hex = (h) => Uint8Array.from(h.match(/../g), (b) => parseInt(b, 16));
    const get = async (n) => new Uint8Array(await (await fetch(`${n}?fresh=${Date.now()}`)).arrayBuffer());
    const manifest = await get("release.json");
    const sig = await get("release.sig");
    const key = hex(RELEASE_PUBLIC_KEY_HEX);
    const k = window.__kibiina;
    const tampered = manifest.slice();
    tampered[10] ^= 1;
    const otherKey = key.slice();
    otherKey[0] ^= 1;
    return {
      genuine: k.verifyRelease(manifest, sig, key),
      tampered: k.verifyRelease(tampered, sig, key),
      wrongKey: k.verifyRelease(manifest, sig, otherKey),
    };
  });
  assert.deepEqual(result, { genuine: true, tampered: false, wrongKey: false });
  await a.context.close();
});

test("S48: replay time of a year of records on this machine, and slowed to a cheap phone's speed", async () => {
  const a = await device("replay");
  await startCircle(a);
  // 20,000 records written in memory and saved in one go, as a long history would be.
  await a.page.evaluate(async () => {
    const k = window.__kibiina;
    for (let i = 0; i < 20000; i++) k.engine.add("ledger.sale", `{"text":"record ${i}","amount":${i}}`);
    await k.commit();
  });
  const measure = async (rate) => {
    const page = await a.context.newPage();
    const cdp = await a.context.newCDPSession(page);
    await cdp.send("Emulation.setCPUThrottlingRate", { rate });
    const t0 = Date.now();
    await page.goto(APP);
    await page.waitForFunction(() => window.__kibiina);
    const n = await page.evaluate(() => window.__kibiina.entries().length);
    const ms = Date.now() - t0;
    await page.close();
    return { n, ms };
  };
  const normal = await measure(1);
  const slow = await measure(4);
  console.error(`S48: ${normal.n} records open in ${normal.ms} ms, and in ${slow.ms} ms with the CPU slowed 4x`);
  assert.ok(normal.n >= 20000);
  assert.ok(slow.ms < 120000, "opening a year of records must not take minutes");
  await a.context.close();
});
