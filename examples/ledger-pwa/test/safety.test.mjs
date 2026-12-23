// What the browser app keeps, and what it accepts (ADR-0046, G-001, G-262,
// G-177, G-178). Headless Chromium only.
//
//   ./scripts/web-test.sh
import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { addRecord, startCircle, startEnv } from "./helpers.mjs";

let env;
before(async () => {
  env = await startEnv(18789, 18082);
});
after(async () => {
  await env?.stop();
});

/** Run in the page: every row of one object store of the ledger's database. */
async function dump(page, store) {
  return page.evaluate(async (store) => {
    const req = (r) => new Promise((res, rej) => ((r.onsuccess = () => res(r.result)), (r.onerror = () => rej(r.error))));
    const db = await req(indexedDB.open("kibiina-ledger"));
    const s = db.transaction(store).objectStore(store);
    const [keys, values] = await Promise.all([req(s.getAllKeys()), req(s.getAll())]);
    db.close();
    return keys.map((k, i) => {
      const v = values[i];
      const kind = v instanceof Uint8Array ? "plain" : v instanceof CryptoKey ? "key" : v?.kibiinaLocked === 1 ? "locked" : typeof v;
      return { name: String(k), kind, extractable: v instanceof CryptoKey ? v.extractable : undefined };
    });
  }, store);
}

const secretRows = async (page) => [
  ...(await dump(page, "device")).filter((r) => r.name === "secrets"),
  ...(await dump(page, "kv")).filter((r) => r.name.startsWith("key/")),
];

async function reopen(d) {
  await d.page.reload();
  await d.page.waitForFunction(() => window.__kibiina);
}

test("no key sits in the database in the clear, and the key that locks them cannot be exported", async () => {
  const a = await env.device("locked");
  await startCircle(a);
  assert.equal(await a.page.evaluate(() => window.__kibiina.secretsLocked), true);
  const rows = await secretRows(a.page);
  assert.ok(rows.some((r) => r.name === "secrets") && rows.some((r) => r.name === "key/0"), "the device's keys and the circle's first key");
  assert.deepEqual(rows.filter((r) => r.kind !== "locked"), []);
  const lock = (await dump(a.page, "device")).find((r) => r.name === "lock");
  assert.deepEqual([lock.kind, lock.extractable], ["key", false]);
  await a.context.close();
});

/** Put every locked value back in the clear, which is what an older version wrote. */
async function makeOld(page) {
  return page.evaluate(async () => {
    const req = (r) => new Promise((res, rej) => ((r.onsuccess = () => res(r.result)), (r.onerror = () => rej(r.error))));
    const db = await req(indexedDB.open("kibiina-ledger"));
    const key = await req(db.transaction("device").objectStore("device").get("lock"));
    const rows = [["device", "secrets"]];
    for (const n of await req(db.transaction("kv").objectStore("kv").getAllKeys())) if (n.startsWith("key/")) rows.push(["kv", n]);
    const plain = [];
    for (const [store, name] of rows) {
      const v = await req(db.transaction(store).objectStore(store).get(name));
      // This is also the honest limit: a script on this origin can ask the key to open them.
      const bytes = await crypto.subtle.decrypt({ name: "AES-GCM", iv: v.iv, additionalData: new TextEncoder().encode(`kibiina/lock/v1/${store}/${name}`) }, key, v.data);
      plain.push([store, name, new Uint8Array(bytes)]);
    }
    const tx = db.transaction(["device", "kv"], "readwrite");
    for (const [store, name, bytes] of plain) tx.objectStore(store).put(bytes, name);
    tx.objectStore("device").delete("lock");
    await new Promise((res) => (tx.oncomplete = res));
    db.close();
  });
}

test("a device from before the lock keeps its identity and records, and is locked on open", async () => {
  const a = await env.device("upgraded");
  await startCircle(a);
  await addRecord(a, "ledger.sale", "from the old version", "5000");
  const id = await a.page.evaluate(() => window.__kibiina.deviceId);
  await makeOld(a.page);
  assert.ok((await secretRows(a.page)).every((r) => r.kind === "plain"));
  await reopen(a);
  assert.equal(await a.page.evaluate(() => window.__kibiina.deviceId), id);
  assert.ok((await a.page.evaluate(() => window.__kibiina.entries().map((e) => e.text))).some((t) => t.includes("from the old version")));
  assert.ok((await secretRows(a.page)).every((r) => r.kind === "locked"));
  await a.page.evaluate(() => window.__kibiina.append("ledger.note", "after the upgrade"));
  await a.context.close();
});

test("keys that cannot be opened are said so, and are not replaced with new ones", async () => {
  const a = await env.device("broken");
  await startCircle(a);
  const damage = () =>
    a.page.evaluate(async () => {
      const req = (r) => new Promise((res, rej) => ((r.onsuccess = () => res(r.result)), (r.onerror = () => rej(r.error))));
      const db = await req(indexedDB.open("kibiina-ledger"));
      const v = await req(db.transaction("device").objectStore("device").get("secrets"));
      v.data[0] ^= 1;
      const tx = db.transaction("device", "readwrite");
      tx.objectStore("device").put(v, "secrets");
      await new Promise((res) => (tx.oncomplete = res));
      db.close();
      return [...v.data];
    });
  const left = await damage();
  await a.page.reload();
  await a.page.waitForFunction(() => /can no longer open its saved keys/.test(document.getElementById("app")?.textContent ?? ""));
  const still = await a.page.evaluate(async () => {
    const req = (r) => new Promise((res) => (r.onsuccess = () => res(r.result)));
    const db = await req(indexedDB.open("kibiina-ledger"));
    return [...(await req(db.transaction("device").objectStore("device").get("secrets"))).data];
  });
  assert.deepEqual(still, left, "nothing was written over them");
  await a.context.close();
});

test("on an address with no WebCrypto the app still works, and says the keys are not locked", async () => {
  const context = await env.browser.newContext();
  await context.addInitScript(() => Object.defineProperty(Crypto.prototype, "subtle", { get: () => undefined }));
  const page = await context.newPage();
  await page.goto(env.APP);
  await page.waitForFunction(() => window.__kibiina);
  await startCircle({ page });
  assert.equal(await page.evaluate(() => window.__kibiina.secretsLocked), false);
  assert.ok((await secretRows(page)).every((r) => r.kind === "plain"));
  await context.close();
});

test("a store token left in localStorage by an older version is moved and locked", async () => {
  const context = await env.browser.newContext();
  const page = await context.newPage();
  await page.goto(env.APP);
  await page.waitForFunction(() => window.__kibiina);
  const old = JSON.stringify({ url: env.STORE, token: "an-old-token-kept-in-the-clear" });
  await page.evaluate((v) => localStorage.setItem("kibiina.store", v), old);
  await page.reload();
  await page.waitForFunction(() => window.__kibiina);
  assert.equal(await page.evaluate(() => localStorage.getItem("kibiina.store")), null);
  assert.equal(await page.evaluate(async () => (await import("./kibiina/index.js")).readSecret("ledger", "store")), old);
  assert.equal((await dump(page, "device")).find((r) => r.name === "app/store").kind, "locked");
  await context.close();
});

test("G-177: a store's list is checked name by name, and nothing too big is read", async () => {
  const a = await env.device("careful");
  const got = await a.page.evaluate(async () => {
    const { HttpStore } = await import("./kibiina/index.js");
    const real = window.fetch;
    const answer = async (body, read) => {
      window.fetch = async () => new Response(body);
      try {
        return await read(new HttpStore("https://store.example"));
      } catch (e) {
        return `refused: ${e.name}`;
      } finally {
        window.fetch = real;
      }
    };
    let cancelled = false;
    let sent = 0;
    // An answer with no length that never ends.
    const endless = new ReadableStream({
      pull(c) {
        sent++;
        c.enqueue(new Uint8Array(1 << 20));
      },
      cancel() {
        cancelled = true;
      },
    });
    return {
      mixed: await answer(JSON.stringify(["a/ok.seg", 7, null, "a/../up", "a/UPPER", "b/not-asked", `a/${"x".repeat(300)}`]), (s) => s.list("a/")),
      notAList: await answer(JSON.stringify({ names: [] }), (s) => s.list("a/")),
      notJson: await answer("<html>sign in to this wifi</html>", (s) => s.list("a/")),
      small: await answer("hello", async (s) => (await s.get("a/ok.seg")).length),
      endless: await answer(endless, async (s) => s.get("a/ok.seg")),
      cancelled,
      sent,
    };
  });
  assert.deepEqual(got.mixed, ["a/ok.seg"]);
  assert.match(String(got.notAList), /refused: KibiinaError/);
  assert.match(String(got.notJson), /refused: KibiinaError/);
  assert.equal(got.small, 5);
  assert.equal(got.endless, null);
  assert.equal(got.cancelled, true);
  assert.ok(got.sent <= 20, `stopped near the limit, after ${got.sent} MiB`);
  await a.context.close();
});

test("G-158: a long list is read in pages, and a broken download carries on where it stopped", async () => {
  const a = await env.device("pages");
  const got = await a.page.evaluate(async () => {
    const { HttpStore } = await import("./kibiina/index.js");
    const real = window.fetch;
    const asked = [];
    const all = Array.from({ length: 450 }, (_, i) => `a/${String(i).padStart(4, "0")}.seg`);
    let breaks = 1;
    window.fetch = async (url, init) => {
      const u = new URL(url);
      asked.push(init?.headers?.range ?? u.search);
      if (u.search) {
        const after = u.searchParams.get("after") ?? "";
        const rest = all.filter((n) => n > after);
        const page = rest.slice(0, Number(u.searchParams.get("limit")));
        const headers = { etag: `"${after}"`, ...(rest.length > page.length ? { "x-kibiina-more": "1" } : {}) };
        if (init?.headers?.["if-none-match"] === headers.etag) return new Response(null, { status: 304 });
        return new Response(JSON.stringify(page), { headers });
      }
      if (breaks-- > 0) {
        let sent = false;
        return new Response(new ReadableStream({
          pull(c) {
            if (sent) return c.error(new Error("cut"));
            sent = true;
            c.enqueue(new TextEncoder().encode("0123"));
          },
        }));
      }
      return new Response("456789", { status: 206, headers: { "content-range": "bytes 4-9/10" } });
    };
    try {
      const store = new HttpStore("https://store.example");
      const first = await store.list("a/");
      const second = await store.list("a/");
      const bytes = await store.get("a/0000.seg");
      return { first: first.length, second: second.length, text: new TextDecoder().decode(bytes), asked };
    } finally {
      window.fetch = real;
    }
  });
  assert.equal(got.first, 450);
  assert.equal(got.second, 450);
  assert.equal(got.text, "0123456789");
  assert.equal(got.asked.length, 8, "three pages, twice, then the file and its rest");
  assert.equal(got.asked[7], "bytes=4-");
  await a.context.close();
});

test("G-178: the app is not served a file from another version's cache", async () => {
  const a = await env.device("versions");
  await a.page.evaluate(() => navigator.serviceWorker.ready);
  await a.page.reload();
  await a.page.waitForFunction(() => navigator.serviceWorker.controller);
  const status = await a.page.evaluate(async () => {
    const other = await caches.open("kibiina-ledger-not-accepted-yet");
    await other.put(new URL("only-in-the-new-version.js", location.href), new Response("planted"));
    const r = await fetch("only-in-the-new-version.js");
    return r.status;
  });
  assert.equal(status, 404, "it asked the host, and did not take the waiting version's copy");
  await a.context.close();
});
