// Photographs of paper records (spec 07): S46 and the things around it, in
// headless Chromium. Chromium is not Safari: iOS camera files (HEIC), canvas
// limits and memory are not tested here and have to be tried on the iPad.
//
//   ./scripts/web-test.sh
import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { letIn, openDetails, startCircle, startEnv, syncNow } from "./helpers.mjs";

let env;
before(async () => {
  env = await startEnv(18788, 18081);
});
after(async () => {
  await env?.stop();
});

/** In the page: make a picture that looks like a page of figures, from a seed. */
const MAKE_IMAGES = `
  window.makeImage = async (seed, w = 480, h = 360, strokes = 400) => {
    const c = new OffscreenCanvas(w, h);
    const g = c.getContext("2d");
    g.fillStyle = "#f4efe0";
    g.fillRect(0, 0, w, h);
    let x = seed * 2654435761 >>> 0;
    const rnd = () => ((x = (x * 1664525 + 1013904223) >>> 0) / 2 ** 32);
    for (let i = 0; i < strokes; i++) {
      g.fillStyle = "rgba(" + Math.floor(rnd() * 90) + "," + Math.floor(rnd() * 90) + "," + Math.floor(rnd() * 90) + "," + (0.3 + rnd() * 0.7) + ")";
      g.fillRect(rnd() * w, rnd() * h, 2 + rnd() * 40, 1 + rnd() * 4);
    }
    g.fillStyle = "#222";
    g.font = "20px sans-serif";
    g.fillText("page " + seed + ": 12 litres, 4 calves", 20, 40);
    return c.convertToBlob({ type: "image/png" });
  };
`;

async function ready(d) {
  await d.page.evaluate(MAKE_IMAGES);
}

const storeNames = () => {
  // The store writes through temporary files that vanish while we look, so skip them and anything that is gone.
  const walk = (dir, base = "") =>
    readdirSync(dir)
      .filter((n) => !n.startsWith(".tmp-"))
      .flatMap((n) => {
        try {
          return statSync(join(dir, n)).isDirectory() ? walk(join(dir, n), `${base}${n}/`) : [`${base}${n}`];
        } catch (e) {
          if (e.code === "ENOENT") return [];
          throw e;
        }
      });
  return walk(env.storeDir);
};
const chunkNames = () => storeNames().filter((n) => n.startsWith("blobs/"));

/** Fail every third request that carries a piece of a picture, and say how many failed. */
async function flakyLink(context, every = 3) {
  let n = 0;
  const stats = { failed: 0 };
  await context.route("**/blobs/**", (route) => {
    if (route.request().method() === "PUT" && ++n % every === 0) {
      stats.failed++;
      return route.abort("connectionreset");
    }
    return route.continue();
  });
  return stats;
}

// A sync stops at the first piece the link refuses. Pictures are cut in 16 KB pieces
// (G-153), about four times as many pieces as with 64 KB, so more syncs are needed.
async function syncUntilSent(d, limit = 200) {
  for (let i = 0; i < limit; i++) {
    const r = await d.page.evaluate(() => window.__kibiina.sync());
    if (r.chunksPending === 0) return i + 1;
  }
  throw new Error("pieces were still waiting after many tries");
}

test("S46: fifty photos over a flaky link arrive whole, once each, and the small pictures arrive first", async () => {
  const a = await env.device("owner");
  await startCircle(a);
  await ready(a);
  const b = await env.device("relative");
  await letIn(a, b, "writer");
  await ready(b);

  // 1. The relative photographs fifty pages while offline from the shared place's pieces
  //    (the link refuses every piece), then syncs: the records and tiny pictures still go.
  await b.context.route("**/blobs/**", (route) => (route.request().method() === "PUT" ? route.abort("connectionreset") : route.continue()));
  const refs = await b.page.evaluate(async () => {
    const k = window.__kibiina;
    const out = [];
    for (let i = 1; i <= 50; i++) {
      const blob = await window.makeImage(i);
      out.push(await k.addPhoto(blob, { kind: "ledger.old_record", caption: `page ${i}` }));
    }
    return out;
  });
  assert.equal(refs.length, 50);
  const sizes = refs.map((r) => r.size);
  assert.ok(Math.max(...sizes) < 600_000, `each picture is made small: largest ${Math.max(...sizes)} bytes`);
  assert.ok(refs.every((r) => r.thumb.length < 12_000), "the tiny picture is a few kilobytes");
  await syncNow(b);
  assert.equal(chunkNames().length, 0, "no piece has arrived, because the link refused them all");

  // 2. The owner already sees fifty small pictures, and a plain message about the full ones.
  await a.page.evaluate(() => window.__kibiina.sync());
  await a.page.waitForFunction(() => document.querySelectorAll("img.thumb").length === 50);
  const early = await a.page.evaluate(async () => {
    const rowsNow = window.__kibiina.entries().filter((e) => e.text.includes('"photo"'));
    const ref = JSON.parse(rowsNow[0].text).photo;
    try {
      await window.__kibiina.getPhoto(ref);
      return "got it";
    } catch (e) {
      return e.message;
    }
  });
  assert.match(early, /has not reached the shared place yet/);

  // 3. The link comes back, but drops every third piece. Repeated syncs finish the job.
  await b.context.unroute("**/blobs/**");
  const stats = await flakyLink(b.context, 3);
  const tries = await syncUntilSent(b);
  assert.ok(stats.failed > 10, `the link really did fail: ${stats.failed} times`);
  console.error(`S46: 50 photos, ${stats.failed} failed sends, done after ${tries} syncs`);

  // 4. Every piece is in the store exactly once, named by hash, and nothing else is there.
  const names = chunkNames();
  const allChunks = new Set(refs.flatMap((r) => r.chunks));
  assert.equal(names.length, allChunks.size, "one file per distinct piece");
  assert.ok(names.every((n) => /^blobs\/[0-9a-f]{16}\/[0-9a-f]{64}$/.test(n)), "names are only hex");

  // 5. The owner fetches a full picture, and it is exactly what was saved.
  const full = await a.page.evaluate(async () => {
    const ref = JSON.parse(window.__kibiina.entries().filter((e) => e.text.includes('"photo"'))[7].text).photo;
    const blob = await window.__kibiina.getPhoto(ref);
    const bmp = await createImageBitmap(blob);
    return { size: blob.size, want: ref.size, w: bmp.width, h: bmp.height, wantW: ref.width, type: blob.type };
  });
  assert.equal(full.size, full.want);
  assert.equal(full.w, full.wantW);
  assert.equal(full.type, "image/jpeg");
  await a.context.close();
  await b.context.close();
});

test("the same photo added twice stores its pieces once, and another circle's pieces cannot be matched to it", async () => {
  const a = await env.device("dedupe");
  await startCircle(a);
  await ready(a);
  const before = chunkNames().length;
  const [one, two] = await a.page.evaluate(async () => {
    const blob = await window.makeImage(999, 800, 600);
    const k = window.__kibiina;
    return [await k.addPhoto(blob, { kind: "ledger.old_record", caption: "first" }), await k.addPhoto(blob, { kind: "ledger.old_record", caption: "again" })];
  });
  assert.deepEqual(one.chunks, two.chunks, "same picture, same pieces");
  await syncNow(a);
  assert.equal(chunkNames().length - before, one.chunks.length, "stored once");
  await a.context.close();
});

test("a cut connection and a closed app lose nothing: the pieces go on the next sync", async () => {
  const a = await env.device("resume");
  await startCircle(a);
  await ready(a);
  const b = await env.device("far-away");
  await letIn(a, b);
  const first = chunkNames().length;
  // Let one piece through, then the link dies and the app is closed mid-way.
  let allowed = 1;
  await a.context.route("**/blobs/**", (route) =>
    route.request().method() === "PUT" && allowed-- <= 0 ? route.abort("connectionreset") : route.continue(),
  );
  const ref = await a.page.evaluate(async () => {
    const blob = await window.makeImage(5, 1600, 1200, 20000);
    return window.__kibiina.addPhoto(blob, { kind: "ledger.old_record", caption: "resume me" });
  });
  assert.ok(ref.chunks.length >= 2, `the picture has several pieces: ${ref.chunks.length}`);
  await a.page.evaluate(() => window.__kibiina.sync().catch(() => undefined));
  await a.page.close();
  await a.context.unroute("**/blobs/**");
  const page = await a.context.newPage();
  await page.goto(env.APP);
  await page.waitForFunction(() => window.__kibiina);
  const state = await page.evaluate(async (r) => ({ sent: await window.__kibiina.photoIsSent(r) }), ref);
  assert.equal(state.sent, false, "the app remembers what has not been sent");
  await page.evaluate(() => window.__kibiina.sync());
  assert.equal(await page.evaluate((r) => window.__kibiina.photoIsSent(r), ref), true);
  assert.equal(chunkNames().length - first, ref.chunks.length);
  await syncNow({ page });
  // The other device gets the whole picture.
  await b.page.evaluate(() => window.__kibiina.sync());
  const ok = await b.page.evaluate(async () => {
    const e = window.__kibiina.entries().find((x) => x.text.includes("resume me"));
    const blob = await window.__kibiina.getPhoto(JSON.parse(e.text).photo);
    return blob.size > 0;
  });
  assert.ok(ok);
  await a.context.close();
  await b.context.close();
});

test("a damaged piece in the store is refused, never shown, and the good piece works again", async () => {
  const a = await env.device("tamper");
  await startCircle(a);
  await ready(a);
  const b = await env.device("reader");
  await letIn(a, b);
  const before = new Set(chunkNames());
  const ref = await a.page.evaluate(async () => {
    const blob = await window.makeImage(77, 700, 500);
    return window.__kibiina.addPhoto(blob, { kind: "ledger.old_record", caption: "tamper" });
  });
  await syncNow(a);
  await b.page.evaluate(() => window.__kibiina.sync());
  const mine = chunkNames().filter((n) => !before.has(n));
  assert.equal(mine.length, ref.chunks.length);
  const file = join(env.storeDir, mine[0]);
  const good = readFileSync(file);
  const bad = Buffer.from(good);
  bad[10] ^= 1;
  writeFileSync(file, bad);
  const refused = await b.page.evaluate(async (r) => {
    try {
      await window.__kibiina.getPhoto(r);
      return "shown";
    } catch (e) {
      return e.message;
    }
  }, ref);
  assert.match(refused, /damaged/);
  writeFileSync(file, good);
  const worked = await b.page.evaluate(async (r) => (await window.__kibiina.getPhoto(r)).size, ref);
  assert.equal(worked, ref.size, "after the piece is put right, the picture opens");
  await a.context.close();
  await b.context.close();
});

test("a device set to hold only so many pictures says so in plain words", async () => {
  const a = await env.device("budget");
  await startCircle(a);
  await ready(a);
  const message = await a.page.evaluate(async () => {
    window.__kibiina.opts.maxBlobBytes = 1000;
    const blob = await window.makeImage(3);
    try {
      await window.__kibiina.addPhoto(blob, { kind: "ledger.old_record" });
      return "added";
    } catch (e) {
      return e.message;
    }
  });
  assert.match(message, /as many pictures as it is set to hold/);
  await a.context.close();
});

test("S55 for photographs: the store sees hex names, the word blobs and sizes, and nothing readable", async () => {
  const a = await env.device("audit");
  await startCircle(a);
  await ready(a);
  await a.page.evaluate(async () => {
    const blob = await window.makeImage(11);
    await window.__kibiina.addPhoto(blob, { kind: "ledger.old_record", caption: "a very identifiable caption" });
    await window.__kibiina.sync();
  });
  // A JPEG made by the browser starts ff d8 ff e0 00 10 "JFIF" 00. Three bytes alone (ff d8 ff)
  // turn up by chance in random ciphertext about once in 16 million bytes, which made this test
  // fail now and then. The whole header cannot turn up by chance, and a plain file would begin with it.
  const jfif = Buffer.from([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46, 0x00]);
  for (const n of storeNames()) {
    assert.ok(/^(blobs\/)?[0-9a-f/-]+(\.seg|\.ptr)?$/.test(n), `name ${n}`);
    const bytes = readFileSync(join(env.storeDir, n));
    assert.ok(!bytes.includes("identifiable"), "no caption in the clear");
    assert.ok(!bytes.includes(jfif), "no picture header in the clear");
    assert.ok(!bytes.subarray(0, 3).equals(jfif.subarray(0, 3)), "no file starts like a picture");
  }
  await a.context.close();
});

// Getting the records back is not getting the data back: the pictures are read
// from the shared place after a restore, so check their bytes on a blank browser.
test("restore brings the pictures back to a blank browser, byte for byte", async () => {
  const a = await env.device("photo-owner");
  const words = await startCircle(a);
  await ready(a);
  // Passed as text, which the page's content security policy allows and eval does not.
  const DIGEST = `window.digest = async (blob) => Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", await blob.arrayBuffer()))).join(",");`;
  await a.page.evaluate(DIGEST);
  const sent = await a.page.evaluate(async () => {
    const k = window.__kibiina;
    const ref = await k.addPhoto(await window.makeImage(31, 1200, 900, 6000), { kind: "ledger.old_record", caption: "keep me" });
    return { pieces: ref.chunks.length, digest: await window.digest(await k.getPhoto(ref)) };
  });
  assert.ok(sent.pieces >= 2, `the picture has several pieces: ${sent.pieces}`);
  await syncUntilSent(a);
  await syncNow(a);
  await a.context.close();

  const blank = await env.device("photo-new-phone");
  await openDetails(blank.page);
  await blank.page.fill("#words", words.join(" "));
  await blank.page.click("#restore");
  await blank.page.waitForSelector("#add", { timeout: 60000 });
  await blank.page.evaluate(DIGEST);
  const got = await blank.page.evaluate(async () => {
    const k = window.__kibiina;
    const e = k.entries().find((x) => x.text.includes("keep me"));
    return window.digest(await k.getPhoto(JSON.parse(e.text).photo));
  });
  assert.equal(got, sent.digest);
  await blank.context.close();
});
