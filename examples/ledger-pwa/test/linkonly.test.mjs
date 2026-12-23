// The "link only" road (G-273 to G-275): one https link gives a device the app and its
// shared place from one origin, with nothing else installed and nothing plugged in. Here
// the "tunnel" is plain loopback, which a browser also treats as secure. The second
// device is emulated as a phone (Pixel 5 screen and agent). Chromium is not the A32's
// Chrome, so a pass here is a reason to try the real phone (docs/LAB-RUN-2.md), not proof.
//
//   ./scripts/web-test.sh
import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { addRecord, letIn, openDetails, root, rows, startCircle, syncNow, text } from "./helpers.mjs";

const { chromium, devices } = createRequire(import.meta.url)("playwright");
const PORT = 18791;
const ORIGIN = `http://127.0.0.1:${PORT}`;
const TOKEN = "link-only-test-token-0123456789abcdef";
const LINK = `${ORIGIN}/#store=%2Fstore&token=${TOKEN}`;
let server, browser, dir;

before(async () => {
  dir = mkdtempSync(join(tmpdir(), "kibiina-linkonly-"));
  server = spawn("node", [join(root, "tools", "blind-server.mjs"), "--dir", dir, "--port", String(PORT), "--site", join(root, "examples", "ledger-pwa", "dist")], {
    env: { ...process.env, KIBIINA_STORE_TOKEN: TOKEN },
    stdio: "ignore",
  });
  for (let i = 0; ; i++) {
    try {
      await fetch(`${ORIGIN}/`);
      break;
    } catch {
      if (i > 50) throw new Error("the host did not start");
      await new Promise((r) => setTimeout(r, 100));
    }
  }
  browser = await chromium.launch();
});

after(async () => {
  await browser?.close();
  server?.kill();
  rmSync(dir, { recursive: true, force: true });
});

/** The store address and token, as the app keeps them: locked, and not in localStorage. */
async function savedPlace(page) {
  assert.equal(await page.evaluate(() => localStorage.getItem("kibiina.store")), null);
  return page.evaluate(async () => JSON.parse(await (await import("./kibiina/index.js")).readSecret("ledger", "store")));
}

async function open(name, url, options = {}) {
  const context = await browser.newContext({ serviceWorkers: "allow", permissions: ["clipboard-read", "clipboard-write"], ...options });
  await context.addInitScript((label) => localStorage.setItem("kibiina.label", label), name);
  const page = await context.newPage();
  const requested = [];
  page.on("request", (r) => requested.push(r.url()));
  page.on("pageerror", (e) => console.error(`[${name}] page error:`, e.message));
  await page.goto(url);
  await page.waitForFunction(() => window.__kibiina);
  return { name, context, page, requested };
}

test("a laptop and a phone join one circle from one link, and every call stays on that origin", async () => {
  const laptop = await open("laptop", LINK);
  // The secret was in the address and must not stay there.
  assert.equal(new URL(laptop.page.url()).hash, "");
  assert.equal(new URL(laptop.page.url()).search, "");
  assert.deepEqual(await savedPlace(laptop.page), { url: "/store", token: TOKEN });
  await startCircle(laptop);
  await addRecord(laptop, "ledger.sale", "20 litres to the dairy", "60000");
  await syncNow(laptop);
  await openDetails(laptop.page);
  assert.match(await text(laptop.page, "#people"), /Shared place: 127\.0\.0\.1/);

  const phone = await open("phone", LINK, devices["Pixel 5"]);
  // The long code is copied by a button, not selected by hand.
  await phone.page.click('button[data-copy="req"]');
  await phone.page.waitForFunction(() => document.getElementById("notice")?.textContent.startsWith("Copied"));
  assert.equal(await phone.page.evaluate(() => navigator.clipboard.readText()), await text(phone.page, "#req"));

  await letIn(laptop, phone);
  await syncNow(phone);
  assert.ok((await rows(phone.page)).some((r) => r.includes("20 litres to the dairy")), "the phone sees the laptop's record");
  await addRecord(phone, "ledger.expense", "bought feed", "40000");
  await syncNow(phone);
  await syncNow(laptop);
  assert.ok((await rows(laptop.page)).some((r) => r.includes("bought feed") && r.includes("phone")), "the laptop sees the phone's record");

  for (const d of [laptop, phone]) {
    const foreign = d.requested.filter((u) => !u.startsWith(ORIGIN) && !u.startsWith("data:") && !u.startsWith("blob:"));
    assert.deepEqual(foreign, [], `${d.name} called outside the one origin`);
  }
  // The store holds sealed bytes: no plain word of what was written appears in any stored name or file.
  const names = await (await fetch(`${ORIGIN}/store/?list=`, { headers: { authorization: `Bearer ${TOKEN}` } })).json();
  assert.ok(names.length > 0);
  for (const n of names) {
    assert.ok(!/dairy|feed|litres/.test(n));
    const bytes = Buffer.from(await (await fetch(`${ORIGIN}/store/${n}`, { headers: { authorization: `Bearer ${TOKEN}` } })).arrayBuffer());
    assert.ok(!bytes.includes("dairy") && !bytes.includes("litres"), `${n} is sealed`);
  }
  await laptop.context.close();
  await phone.context.close();
});

test("the shared place cannot be read or written without the token", async () => {
  assert.equal((await fetch(`${ORIGIN}/store/?list=`)).status, 401);
  assert.equal((await fetch(`${ORIGIN}/store/x`, { method: "PUT", body: "x", headers: { "if-none-match": "*" } })).status, 401);
  assert.equal((await fetch(`${ORIGIN}/store/?list=`, { headers: { authorization: "Bearer wrong-wrong-wrong" } })).status, 401);
});

test("a link cannot quietly move a device that already has a shared place", async () => {
  const d = await open("careful", LINK);
  let asked = "";
  d.page.on("dialog", async (dialog) => {
    asked = dialog.message();
    await dialog.dismiss();
  });
  await d.page.goto(`${ORIGIN}/#store=https%3A%2F%2Fother.example%2Fstore&token=x-x-x-x-x-x-x-x`);
  for (let i = 0; !asked && i < 100; i++) await new Promise((r) => setTimeout(r, 100));
  assert.match(asked, /other\.example/);
  await d.page.waitForFunction(() => window.__kibiina && location.hash === "");
  assert.deepEqual(await savedPlace(d.page), { url: "/store", token: TOKEN });
  assert.equal(new URL(d.page.url()).hash, "", "the offered secret is wiped from the address either way");
  await d.context.close();
});

test("with no shared place at all, a file carries the records both ways", async () => {
  const a = await open("owner", `${ORIGIN}/`);
  const words = await startCircle(a);
  await addRecord(a, "ledger.sale", "carried by chat", "1000");
  const b = await open("keeper", `${ORIGIN}/`);
  await letIn(a, b);
  assert.ok(!(await rows(b.page)).some((r) => r.includes("carried by chat")), "nothing reached it by itself");

  await openDetails(a.page);
  const [download] = await Promise.all([a.page.waitForEvent("download"), a.page.click("#savefile")]);
  assert.match(download.suggestedFilename(), /^kibiina-records-\d{4}-\d{2}-\d{2}\.circle$/);
  const file = await download.path();

  await openDetails(b.page);
  await b.page.click("#loadfile");
  assert.match(await text(b.page, "#notice"), /Choose the file first/);
  await b.page.setInputFiles("#openfile", file);
  await b.page.click("#loadfile");
  await b.page.waitForFunction(() => document.getElementById("notice")?.textContent.startsWith("Read the file"));
  assert.ok((await rows(b.page)).some((r) => r.includes("carried by chat")), "the file brought the record");

  // And back: the keeper writes, saves a file, the owner opens it.
  await addRecord(b, "ledger.note", "answered by file");
  await openDetails(b.page);
  const [back] = await Promise.all([b.page.waitForEvent("download"), b.page.click("#savefile")]);
  await openDetails(a.page);
  await a.page.setInputFiles("#openfile", await back.path());
  await a.page.click("#loadfile");
  await a.page.waitForFunction(() => document.getElementById("notice")?.textContent.startsWith("Read the file"));
  assert.ok((await rows(a.page)).some((r) => r.includes("answered by file")));
  // Reading the same file again changes nothing.
  await a.page.setInputFiles("#openfile", await back.path());
  await a.page.click("#loadfile");
  await a.page.waitForFunction(() => /0 new/.test(document.getElementById("notice")?.textContent ?? ""));

  // Every device lost: the eight words and a saved file bring a blank one back.
  const c = await open("blank", `${ORIGIN}/`);
  await openDetails(c.page);
  await c.page.setInputFiles("#restorefile", await back.path());
  await c.page.fill("#words", [...words].reverse().join(" "));
  await c.page.click("#restore");
  await c.page.waitForFunction(() => document.getElementById("notice")?.className === "bad");
  assert.equal(await c.page.evaluate(() => window.__kibiina.hasCircle), false, "wrong words keep nothing");
  await c.page.fill("#words", words.join(" "));
  await c.page.click("#restore");
  await c.page.waitForFunction(() => document.getElementById("notice")?.textContent.startsWith("Got "));
  const got = await rows(c.page);
  assert.ok(got.some((r) => r.includes("carried by chat")) && got.some((r) => r.includes("answered by file")), "everything in the file is back");
  await c.page.reload();
  await c.page.waitForFunction(() => window.__kibiina);
  assert.equal((await rows(c.page)).length, got.length, "kept on the device");
  await addRecord(c, "ledger.note", "written after coming back");
  await c.context.close();
  await a.context.close();
  await b.context.close();
});

test("a device can be given a name before it joins, and the circle shows it", async () => {
  const a = await open("owner", `${ORIGIN}/`);
  await startCircle(a);
  // This one has no name fixed by the test: the person types it.
  const context = await browser.newContext({ serviceWorkers: "allow" });
  const page = await context.newPage();
  await page.goto(`${ORIGIN}/`);
  await page.waitForFunction(() => window.__kibiina);
  await page.fill("#devname", "Mary's phone");
  await Promise.all([page.waitForEvent("load"), page.click("#setname")]);
  await page.waitForFunction(() => window.__kibiina);
  assert.equal(await page.inputValue("#devname"), "Mary's phone");
  const b = { name: "mary", context, page };
  await letIn(a, b);
  await openDetails(a.page);
  assert.match(await text(a.page, "#people"), /Mary's phone/);
  await a.context.close();
  await context.close();
});

test("the app still opens after its host is gone", async () => {
  const origin = `http://127.0.0.1:${PORT + 1}`;
  const host = spawn("node", [join(root, "tools", "blind-server.mjs"), "--dir", join(dir, "gone"), "--port", String(PORT + 1), "--site", join(root, "examples", "ledger-pwa", "dist")], {
    env: { ...process.env, KIBIINA_STORE_TOKEN: TOKEN },
    stdio: "ignore",
  });
  for (let i = 0; i < 50; i++) await fetch(`${origin}/`).then(() => (i = 50), () => new Promise((r) => setTimeout(r, 100)));
  const d = await open("alone", `${origin}/`);
  await startCircle(d);
  await d.page.evaluate(() => navigator.serviceWorker.ready);
  // A stopped host, not the browser's offline switch: the switch hid a cache miss (G-286).
  const stopped = new Promise((r) => host.once("exit", r));
  host.kill();
  await stopped;
  await d.page.reload();
  await d.page.waitForSelector("#add", { timeout: 15000 });
  await d.context.close();
});
