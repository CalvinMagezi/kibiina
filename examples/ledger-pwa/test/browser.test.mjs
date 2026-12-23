// Browser scenarios for the ledger testbed, in headless Chromium. Each "device"
// is its own browser context, so it has its own IndexedDB, as two phones would.
// Chromium is not Safari: a pass here says nothing about the iPad (S40 to S44
// still have to be run there, by hand, and recorded in docs/LAB.md).
//
//   ./scripts/web-test.sh
import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { addRecord, letIn, openDetails, rows, startCircle, startEnv, syncNow, text } from "./helpers.mjs";

let env;
const device = (n) => env.device(n);
const APP = () => env.APP;
const STORE = () => env.STORE;

before(async () => {
  env = await startEnv(18787, 18080);
});

after(async () => {
  await env?.stop();
});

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

test("G-326, G-327: letting in and joining both wait for the numbers, and a swapped invite shows another one", async () => {
  const owner = await device("numbers-owner");
  await startCircle(owner);
  const other = await device("numbers-stranger");
  await startCircle(other);
  const b = await device("numbers-new");
  const request = await text(b.page, "#req");
  const invite = async (d) => {
    await openDetails(d.page);
    await d.page.fill("#rq", request);
    await d.page.check("#rqok");
    await d.page.click("#invite");
    await d.page.waitForFunction(() => document.getElementById("invout")?.textContent.startsWith("kib1-inv-"));
    return [await text(d.page, "#invout"), await text(d.page, "#invoutnumber")];
  };

  await openDetails(owner.page);
  await owner.page.fill("#rq", request);
  await owner.page.click("#invite");
  await owner.page.waitForFunction(() => document.getElementById("notice").textContent.startsWith("First check their number"));
  assert.equal((await owner.page.evaluate(() => window.__kibiina.members())).length, 2, "nobody was let in");

  const [, ownNumber] = await invite(owner);
  const [swapped] = await invite(other);
  await b.page.fill("#inv", swapped);
  assert.ok(!ownNumber.includes(await text(b.page, "#invnumber")), "another circle's invite shows another number");
  await b.page.click("#join");
  await b.page.waitForFunction(() => document.getElementById("notice").textContent.startsWith("First check the invite number"));
  assert.equal(await b.page.evaluate(() => window.__kibiina.hasCircle), false, "not joined");
  for (const d of [owner, other, b]) await d.context.close();
});

test("G-092, G-353: a long history comes in parts, and a cut connection keeps what arrived", async () => {
  const a = await device("parts-owner");
  await startCircle(a);
  // Twelve syncs, so twelve files in the shared place.
  for (let i = 0; i < 12; i++) {
    await addRecord(a, "ledger.note", `row ${i}`);
    await syncNow(a);
  }
  const b = await device("parts-new");
  await b.page.evaluate(() => (window.__kibiina.opts.partFiles = 3));
  // The line drops after eight files of the history.
  let files = 0;
  await b.context.route(`${STORE()}/**`, (route) => {
    const read = route.request().method() === "GET" && !route.request().url().includes("?");
    return read && ++files > 8 ? route.abort("internetdisconnected") : route.continue();
  });
  await letIn(a, b);
  await b.page.waitForFunction(() => document.getElementById("notice")?.className === "bad", null, { timeout: 120000 });
  const kept = (await rows(b.page)).filter((r) => r.includes("row ")).length;
  assert.ok(kept > 0 && kept < 12, `part of the history is kept, got ${kept}`);
  // Kept on disk, not only on screen.
  await b.page.reload();
  await b.page.waitForFunction(() => window.__kibiina);
  assert.equal((await rows(b.page)).filter((r) => r.includes("row ")).length, kept);

  await b.context.unroute(`${STORE()}/**`);
  await b.page.evaluate(() => (window.__kibiina.opts.partFiles = 3));
  await syncNow(b);
  assert.equal((await rows(b.page)).filter((r) => r.includes("row ")).length, 12);
  assert.equal(await b.page.evaluate(() => window.__kibiina.forkCount()), 0);
  await a.context.close();
  await b.context.close();
});

test("S43: a second window of the same device cannot write, and takes over when the first closes", async () => {
  const a = await device("lock");
  const second = await a.context.newPage();
  await second.goto(APP());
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

test("G-120: without Web Locks, only one window writes, and one that slept through a take-over cannot", async () => {
  const a = await device("nolock");
  // As on a plain http address or an old browser: no Web Locks.
  await a.context.addInitScript(() => delete Navigator.prototype.locks);
  await a.page.reload();
  await a.page.waitForFunction(() => window.__kibiina?.isWriter);
  assert.equal(await a.page.evaluate(() => "locks" in navigator), false);
  await startCircle(a);
  await addRecord(a, "ledger.note", "from the first window");

  const second = await a.context.newPage();
  await second.goto(APP());
  await second.waitForFunction(() => window.__kibiina);
  assert.equal(await second.evaluate(() => window.__kibiina.isWriter), false);
  assert.match(await text(second, "#notice"), /only shows the records/);

  // The first window stops saying it is there, as a frozen one would. It does not know.
  await a.page.evaluate(() => clearInterval(window.__kibiina.beat));
  await second.waitForFunction(() => window.__kibiina.isWriter, null, { timeout: 40000 });
  await second.evaluate(() => window.__kibiina.append("ledger.note", { text: "from the second window" }));

  const late = await a.page.evaluate(() => window.__kibiina.append("ledger.note", { text: "too late" }).then(() => "wrote", (e) => e.message));
  assert.match(late, /Another window/);
  assert.equal(await a.page.evaluate(() => window.__kibiina.isWriter), false);
  const kept = await second.evaluate(() => window.__kibiina.entries().map((e) => JSON.parse(e.text).text));
  assert.deepEqual(kept.sort(), ["from the first window", "from the second window"]);
  // And the first window now shows what the second wrote.
  assert.equal(await a.page.evaluate(() => window.__kibiina.entries().length), 2);
  assert.equal(await second.evaluate(() => window.__kibiina.forkCount()), 0);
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
  await page.goto(APP());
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
  const names = await (await fetch(`${STORE()}/?list=`)).json();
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
  // The notice first says "Getting your records back": wait for the answer, not the first words.
  await other.page.waitForFunction(() => /open nothing/.test(document.getElementById("notice")?.textContent ?? ""), null, { timeout: 120000 });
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

test("S48: replay time of a year of records on this machine, and slowed to a cheap phone's speed", async () => {
  const a = await device("replay");
  await startCircle(a);
  // 20,000 records written in memory and saved in one go, as a long history would be.
  await a.page.evaluate(async () => {
    const k = window.__kibiina;
    for (let i = 0; i < 20000; i++) k.engine.add("ledger.sale", `{"text":"record ${i}","amount":${i}}`);
    await k.commit();
  });
  // Closed, so that the window measured is the one that writes.
  await a.page.close();
  const measure = async (rate) => {
    const page = await a.context.newPage();
    const cdp = await a.context.newCDPSession(page);
    await cdp.send("Emulation.setCPUThrottlingRate", { rate });
    const t0 = Date.now();
    await page.goto(APP());
    await page.waitForFunction(() => window.__kibiina);
    const ms = Date.now() - t0;
    const n = await page.evaluate(() => window.__kibiina.entries().length);
    // Only a page of them is drawn (G-090), the newest first, and more on asking.
    assert.equal(await page.locator("#rows tr").count(), 100);
    assert.equal(await page.locator("#count").innerText(), String(n));
    assert.match(await page.locator("#rows tr").first().innerText(), /record 19999/);
    await page.click("#older");
    await page.waitForFunction(() => document.querySelectorAll("#rows tr").length === 200);
    // Opening alone keeps the note of what was checked, so the next open checks another slice.
    const note = await page.evaluate(async () => {
      await window.__kibiina.chain;
      return Array.from(await window.__kibiina.db.one("kv", "snapshot/v1"));
    });
    await page.close();
    return { n, ms, note };
  };
  const normal = await measure(1);
  const slow = await measure(4);
  console.error(`S48: ${normal.n} records open in ${normal.ms} ms, and in ${slow.ms} ms with the CPU slowed 4x`);
  assert.ok(normal.n >= 20000);
  assert.notDeepEqual(slow.note, normal.note, "a second open wrote its own note");
  assert.ok(slow.ms < 120000, "opening a year of records must not take minutes");
  await a.context.close();
});

test("G-030 in the browser: two blank devices restoring at the same moment take turns and nothing forks", async () => {
  const a = await device("owner-race");
  const words = await startCircle(a);
  await addRecord(a, "ledger.sale", "before the loss", "1");
  await syncNow(a);
  const b = await device("phone-one");
  const c = await device("phone-two");
  const results = await Promise.all(
    [b, c].map((d) => d.page.evaluate((w) => window.__kibiina.restore(w).then((r) => r.entries, (e) => `failed: ${e.message}`), words.join(" "))),
  );
  assert.ok(results.every((r) => typeof r === "number"), `both restored: ${results}`);
  await syncNow(a);
  assert.equal(await a.page.evaluate(() => window.__kibiina.forkCount()), 0, "no fork anywhere");
  const members = await a.page.evaluate(() => window.__kibiina.members().filter((m) => m.role === "admin").length);
  assert.ok(members >= 3, `the owner and both restored devices are admins: ${members}`);
  for (const d of [b, c]) {
    await d.page.evaluate(() => window.__kibiina.sync());
    assert.equal(await d.page.evaluate(() => window.__kibiina.forkCount()), 0);
    assert.ok((await rows(d.page)).some((r) => r.includes("before the loss")));
  }
  for (const d of [a, b, c]) await d.context.close();
});

test("G-034 in the browser: lost words are replaced, the old card is refused, the new one works", async () => {
  const a = await device("owner-words");
  const oldWords = await startCircle(a);
  await addRecord(a, "ledger.sale", "kept through the change", "1");
  await syncNow(a);
  await openDetails(a.page);
  await a.page.check("#newwords-ok");
  await a.page.click("#newwords");
  await a.page.waitForSelector(".words li");
  const newWords = await a.page.locator(".words li").allInnerTexts();
  assert.equal(newWords.length, 8);
  assert.notDeepEqual(newWords, oldWords);
  await a.page.check("#written");
  await a.page.click("#done");
  await a.page.waitForSelector("#add");
  await syncNow(a);

  const old = await device("old-card");
  const refused = await old.page.evaluate((w) => window.__kibiina.restore(w).then(() => "restored", (e) => e.message), oldWords.join(" "));
  assert.match(refused, /old recovery words/);
  assert.equal(await old.page.evaluate(() => window.__kibiina.hasCircle), false, "nothing was taken from the store");

  const fresh = await device("new-card");
  await openDetails(fresh.page);
  await fresh.page.fill("#words", newWords.join(" "));
  await fresh.page.click("#restore");
  await fresh.page.waitForSelector("#add", { timeout: 60000 });
  assert.ok((await rows(fresh.page)).some((r) => r.includes("kept through the change")));
  // Other devices stop first: a heartbeat landing between the owner's sync and the listing would be a difference of the moment, not of the words.
  await fresh.context.close();
  await old.context.close();
  const test = await a.page.evaluate((w) => window.__kibiina.restoreTest(w).then((r) => r, (e) => e.message), newWords.join(" "));
  assert.equal(test.equal, true, JSON.stringify(test));
  await a.context.close();
});
