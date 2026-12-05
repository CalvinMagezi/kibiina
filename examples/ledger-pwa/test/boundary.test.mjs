// The WebAssembly boundary under noise. In the browser a Rust panic is a trap:
// the engine stops and the page has to be reloaded. So every exported function
// must answer hostile input with an ordinary error, never a trap, and the
// engine must still work afterwards. Runs in Node against a build made for
// Node, with no browser:
//
//   ./scripts/wasm-boundary-test.sh
//
// KIBIINA_FUZZ_ROUNDS sets how many rounds each function gets (default 40).
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { test } from "node:test";

const dir = process.env.KIBIINA_WASM_NODE_DIR;
if (!dir) throw new Error("KIBIINA_WASM_NODE_DIR is not set: run ./scripts/wasm-boundary-test.sh");
const wasm = createRequire(import.meta.url)(`${dir}/kibiina_wasm.js`);
const { Engine } = wasm;
const ROUNDS = Number(process.env.KIBIINA_FUZZ_ROUNDS ?? 40);

// A small seeded generator, so a failure replays.
function rng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
const R = rng(0x6b696269);
const pick = (xs) => xs[Math.floor(R() * xs.length)];
const int = (n) => Math.floor(R() * n);

const bytes = (max = 300) => Uint8Array.from({ length: pick([0, 1, 2, 7, 16, 33, 64, int(max), int(max)]) }, () => int(256));
const WORDS = "abuse boss fly battle rubber wasp dolphin enhance";
const text = () =>
  pick([
    () => "",
    () => Array.from({ length: int(80) }, () => String.fromCharCode(32 + int(95))).join(""),
    () => Array.from({ length: int(40) }, () => String.fromCharCode(int(0xffff))).join(""), // lone surrogates too
    () => "kib1-inv-" + Array.from({ length: int(200) }, () => "abcdefghijklmnopqrstuvwxyz234567-"[int(33)]).join(""),
    () => "kib1-req-" + Array.from({ length: int(200) }, () => "abcdefghijklmnopqrstuvwxyz234567-"[int(33)]).join(""),
    () => "kib1-chk-" + Array.from({ length: int(300) }, () => "abcdefghijklmnopqrstuvwxyz234567-"[int(33)]).join(""),
    () => WORDS.split(" ").slice(0, int(10)).join(pick([" ", ",", "-", "  "])),
    () => "../".repeat(int(50)) + "x",
    () => "é".repeat(int(3000)),
  ])();
const names = () => Array.from({ length: int(6) }, () => pick([text(), "ab/cd/" + text(), "0123456789abcdef/fedcba9876543210/0000000000000001-0000000000000001.seg", "blobs/00ff00ff00ff00ff/" + "ab".repeat(32)]));
const files = () => Array.from({ length: int(6) }, () => bytes());
const damage = (b) => {
  const c = Uint8Array.from(b);
  for (let i = 0; i <= int(4); i++) if (c.length) c[int(c.length)] ^= 1 << int(8);
  return R() < 0.3 ? c.slice(0, int(c.length + 1)) : c;
};
const damageText = (t) => {
  const c = [...t];
  for (let i = 0; i <= int(3); i++) if (c.length) c[int(c.length)] = "abcdefghij234567-"[int(17)];
  return R() < 0.2 ? c.slice(0, int(c.length + 1)).join("") : c.join("");
};

function newEngine(label = "farm iPad") {
  return Engine.open(Engine.newSecrets(), label, [], [], new Uint8Array(0), [], []);
}

/** A trap is a WebAssembly.RuntimeError. Anything else is an honest refusal. */
function mustNotTrap(name, f) {
  try {
    f();
  } catch (e) {
    if (e instanceof WebAssembly.RuntimeError || /unreachable|memory access|out of bounds/i.test(String(e?.message))) {
      assert.fail(`${name} trapped: ${e.message}`);
    }
  }
}

/** After all that, the engine must still answer. */
function alive(e) {
  assert.match(e.deviceId(), /^[0-9a-f]{64}$/);
  assert.equal(typeof e.hasCircle(), "boolean");
  e.takeJournal();
}

const calls = (e, other) => ({
  join: () => e.join(pick([text(), damageText(other?.invite ?? "kib1-inv-aaaaa")])),
  invite: () => e.invite(pick([text(), damageText(other?.request ?? "kib1-req-aaaa")]), pick(["admin", "writer", "contributor", "reader", text()]), names().slice(0, 3)),
  add: () => e.add(pick(["farm.note", text()]), text()),
  remove: () => e.remove(pick([text(), "ab".repeat(32), e.deviceId()])),
  setPlace: () => e.setPlace(pick([text(), e.deviceId()]), text()),
  syncWanted: () => e.syncWanted(names()),
  syncRun: () => e.syncRun(names(), names(), files()),
  importBundle: () => e.importBundle(pick([bytes(), damage(other?.bundle ?? bytes())])),
  restoreBegin: () => e.restoreBegin(pick([text(), WORDS, damageText(WORDS)])),
  restoreAdopt: () => e.restoreAdopt(names(), names(), files()),
  restoreFinish: () => e.restoreFinish(),
  restoreCheck: () => e.restoreCheck(),
  restoreClaim: () => e.restoreClaim(names(), names(), files()),
  restoreTest: () => e.restoreTest(pick([text(), WORDS]), names(), names(), files()),
  replaceRecovery: () => e.replaceRecovery(),
  blobSeal: () => e.blobSeal(bytes(5000)),
  blobOpen: () => e.blobOpen(int(5), pick([0, 1, 100, -1, NaN, 2 ** 40, 2 ** 70, Infinity]), pick([text(), "ab".repeat(32)]), pick([[], ["ab".repeat(32)], names()]), files()),
  blobChunkOk: () => e.blobChunkOk(pick([text(), "ab".repeat(32)]), bytes()),
  blobDir: () => e.blobDir(pick([0, 1, 4294967295, int(10)])),
  proof: () => e.proof(pick([text(), damageText(other?.checkpoint ?? "kib1-chk-aaaa")])),
  verifyProof: () => wasm.verifyProof(pick([text(), damageText(other?.checkpoint ?? "kib1-chk-aaaa")]), pick([bytes(), damage(other?.proofBytes ?? bytes())])),
  verifyRelease: () => wasm.verifyRelease(bytes(), bytes(), pick([bytes(), new Uint8Array(32)])),
  list: () => e.list(),
  members: () => e.members(),
  status: () => e.status(),
  forkCount: () => e.forkCount(),
  checkpoint: () => e.checkpoint(),
  exportBundle: () => e.exportBundle(),
  syncPrefixes: () => e.syncPrefixes(),
  takeUploads: () => e.takeUploads(),
  takeJournal: () => e.takeJournal(),
});

function hammer(label, e, other) {
  const all = calls(e, other);
  for (const [name, f] of Object.entries(all)) {
    for (let i = 0; i < ROUNDS; i++) mustNotTrap(`${label}: ${name}`, f);
  }
  alive(e);
}

test("every export refuses noise without a trap, on a blank device", () => {
  hammer("blank", newEngine());
});

test("and on a device that is in a circle, with real codes and files damaged", () => {
  const a = newEngine("farm iPad");
  a.init("farm");
  a.add("farm.note", "milk 12");
  const b = newEngine("phone");
  const request = b.joinRequestCode();
  const invite = a.invite(request, "writer", []);
  const checkpoint = a.checkpoint();
  const other = {
    request,
    invite,
    checkpoint,
    bundle: a.exportBundle(),
    proofBytes: a.proof(checkpoint),
  };
  // The honest road still works...
  assert.equal(b.join(invite), "farm");
  assert.match(wasm.verifyProof(checkpoint, other.proofBytes), /"authors"/);
  // ...and then both devices take noise and damaged copies of the real things.
  hammer("member", b, other);
  hammer("admin", a, other);
  // Still the same circle, still readable.
  assert.ok(a.list().length > 2);
});

test("a store that lists a name we cannot use does not stop the sync for good", () => {
  const a = newEngine();
  a.init("farm");
  const bad = ["../x", "UPPER/case", "a//b", ".hidden", "ok\u0000name", "é"];
  // The honest names after the bad ones must still be handled: no reload, no stuck engine.
  mustNotTrap("syncRun with bad names", () => a.syncRun(bad, [], []));
  alive(a);
  // A second try with an honest listing must work.
  const r = JSON.parse(a.syncRun([], [], []));
  assert.equal(typeof r.stored, "number");
});
