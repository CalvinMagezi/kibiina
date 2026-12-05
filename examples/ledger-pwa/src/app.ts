// A small ledger on Kibiina. It is a testbed: it shows the library doing what a
// real app (the farm's, in its own repository) will ask of it, in plain words.
import * as wasm from "../../../packages/kibiina-web/pkg/kibiina_wasm.js";
import { HttpStore, Kibiina, KibiinaError } from "../../../packages/kibiina-web/src/index.js";
import type { BlindStoreClient, EntryView, Member, PhotoRef } from "../../../packages/kibiina-web/src/index.js";
import { RELEASE_PUBLIC_KEY_HEX } from "./config.js";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const app = $("app");
const esc = (s: string) => s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c] as string);
const fromHex = (h: string) => Uint8Array.from(h.match(/../g) ?? [], (b) => parseInt(b, 16));

function notice(text: string, bad = false): void {
  const n = $("notice");
  n.textContent = text;
  n.className = bad ? "bad" : "";
  n.hidden = text === "";
}

// Where the circle is kept: set once with ?store=<url> (and optionally &token=), then remembered.
function storeFromPage(): BlindStoreClient | undefined {
  const q = new URLSearchParams(location.search);
  try {
    if (q.get("store")) localStorage.setItem("kibiina.store", JSON.stringify({ url: q.get("store"), token: q.get("token") ?? undefined }));
    const saved = JSON.parse(localStorage.getItem("kibiina.store") ?? "null") as { url: string; token?: string } | null;
    return saved ? new HttpStore(saved.url, saved.token) : undefined;
  } catch {
    return undefined;
  }
}

let k: Kibiina;
let showWords: string[] | null = null;

/**
 * A page opened from a plain http address on the local network (a laptop's
 * Wi-Fi number) is not a secure context. The browser then has no service
 * worker (so no offline use and no install), no Web Locks (so two windows can
 * both write) and no WebCrypto digest. Say so, on screen, because a phone has
 * no console. Opened from https, or from localhost, none of this applies (G-120).
 */
function warnIfInsecure(): void {
  if (window.isSecureContext) return;
  const box = $("insecure");
  box.textContent =
    "This address is not secure, so this app cannot work offline and two windows could write at once. Open it from an https address, or from localhost.";
  box.hidden = false;
}

/**
 * Ask the browser to keep this app's records when the phone runs low on
 * space. Chrome decides without a question (an installed app is granted).
 * Without it a phone that is nearly full may clear the page's storage (G-121).
 */
async function keepStorage(): Promise<void> {
  try {
    if (navigator.storage?.persist && !(await navigator.storage.persisted())) await navigator.storage.persist();
  } catch {
    // Not every browser has it. The recovery words remain the backstop.
  }
}

async function main(): Promise<void> {
  warnIfInsecure();
  void keepStorage();
  registerWorker();
  addEventListener("online", paintNet);
  addEventListener("offline", paintNet);
  paintNet();
  const store = storeFromPage();
  k = await Kibiina.open({
    name: "ledger",
    wasm: wasm as never,
    wasmUrl: new URL("kibiina/pkg/kibiina_wasm_bg.wasm", location.href),
    label: localStorage.getItem("kibiina.label") ?? "this device",
    store,
  });
  (window as unknown as { __kibiina: Kibiina }).__kibiina = k;
  k.onChange(render);
  if (store) k.startAutoSync(30_000, (e) => notice(e instanceof KibiinaError ? e.message : "Could not sync just now.", false));
  render();
}

function paintNet(): void {
  $("net").hidden = navigator.onLine;
}

function render(): void {
  const before = mounted;
  if (!k.isWriter) notice("This window only shows the records. Another window of this app is the one that writes.");
  else if ($("notice").textContent?.startsWith("This window only shows")) notice("");
  if (showWords) {
    mounted = false;
    return paintWords();
  }
  if (!k.hasCircle) {
    mounted = false;
    return paintStart();
  }
  void before;
  paintLedger();
}

function paintStart(): void {
  $("health").hidden = true;
  app.innerHTML = `
    <section class="card"><h2>Start a circle</h2>
      <p>Do this once, on the device of the person who looks after the records.</p>
      <label for="tag">What is it for?</label><input id="tag" value="farm" maxlength="40">
      <button id="create" type="button">Start</button></section>
    <section class="card"><h2>Join a circle</h2>
      <p>1. Give this code to the person who looks after the circle.</p>
      <div class="code" id="req">${esc(k.requestCode())}</div>
      <p>2. Paste what they send back.</p>
      <textarea id="inv" placeholder="kib1-inv-..." aria-label="The invite you were sent"></textarea>
      <button id="join" type="button">Join</button>
      <details><summary>I need to get it back after losing a device</summary>
        <label for="words">The eight words from the card</label><input id="words" autocomplete="off" autocapitalize="off" spellcheck="false">
        <button id="restore" type="button">Get my records back</button></details></section>`;
  $("create").onclick = () => run(async () => {
    const { words } = await k.createCircle(($("tag") as HTMLInputElement).value.trim() || "farm");
    showWords = words;
    render();
  });
  $("join").onclick = () => run(async () => {
    await k.join(($("inv") as HTMLTextAreaElement).value);
    notice("Joined. Getting the records.");
    await k.sync();
    notice("");
  });
  $("restore").onclick = () => run(async () => {
    notice("Getting your records back. This can take a minute.");
    const r = await k.restore(($("words") as HTMLInputElement).value);
    notice(`Got ${r.entries} entries back.`);
  });
}

function paintWords(): void {
  app.innerHTML = `<section class="card"><h2>Write these eight words down now</h2>
    <p>They are the only way to get the records back if every device is lost. They are shown once and not kept. Keep the paper away from this device.</p>
    <ol class="words">${showWords!.map((w) => `<li>${esc(w)}</li>`).join("")}</ol>
    <label class="check"><input type="checkbox" id="written"> I have written them down</label>
    <button id="done" type="button" disabled>Continue</button></section>`;
  const box = $("written") as HTMLInputElement;
  box.onchange = () => (($("done") as HTMLButtonElement).disabled = !box.checked);
  $("done").onclick = () => {
    showWords = null;
    if (k["opts"].store) void run(() => k.sync());
    render();
  };
}

function who(members: Member[], id: string): string {
  const m = members.find((x) => x.device === id);
  return id === k.deviceId ? "You" : m ? m.label : id.slice(0, 8);
}

let mounted = false;

/** The ledger screen is built once, so a change from outside never wipes what someone is typing. */
function paintLedger(): void {
  if (!mounted) mountLedger();
  updateLedger();
}

function mountLedger(): void {
  mounted = true;
  app.innerHTML = `
    <section class="card"><h2>Add a record</h2>
      <label for="kind">What kind</label>
      <select id="kind"><option value="ledger.sale">Sale</option><option value="ledger.expense">Expense</option><option value="ledger.note">Note</option><option value="ledger.old_record">Old record</option></select>
      <label for="text">What happened</label><input id="text" maxlength="200">
      <label for="amount">Amount (optional)</label><input id="amount" inputmode="decimal">
      <button id="add" type="button">Save</button></section>
    <section class="card"><h2>Add a photo of a page</h2>
      <p>Take a picture of a page of an old record book. It is made smaller and sent when there is a connection.</p>
      <label for="photo">The picture</label><input id="photo" type="file" accept="image/*">
      <label for="caption">Which page is it (optional)</label><input id="caption" maxlength="200">
      <button id="addphoto" type="button">Save the photo</button></section>
    <section><h2>Records <span class="pill" id="count">0</span></h2>
      <button id="sync" type="button" class="quiet">Sync now</button>
      <table><thead><tr><th>When</th><th>Who</th><th>Kind</th><th>Record</th></tr></thead><tbody id="rows"></tbody></table></section>
    <details><summary>People and safety</summary>
      <div id="people"></div>
      <h2>Let someone in</h2>
      <label for="rq">Their code</label><textarea id="rq" placeholder="kib1-req-..."></textarea>
      <label for="role">What they may do</label><select id="role"><option value="writer">Add and read records</option><option value="contributor">Add old records only</option><option value="reader">Read only</option></select>
      <button id="invite" type="button">Make an invite</button><div class="code" id="invout" hidden></div>
      <h2>The recovery card was lost</h2>
      <p>If every device still works, make new words. The old card stops working and the key changes.</p>
      <label class="check"><input type="checkbox" id="newwords-ok"> I will write the new words down and destroy the old card</label>
      <button id="newwords" type="button" class="quiet">Make new words</button>
      <h2>A device was lost</h2>
      <label for="gone">Which one</label><select id="gone"></select>
      <button id="remove" type="button" class="quiet">Take it out</button></details>`;
  $("add").onclick = () => run(async () => {
    const text = ($("text") as HTMLInputElement).value.trim();
    if (!text) return;
    const amount = ($("amount") as HTMLInputElement).value.trim();
    await k.append(($("kind") as HTMLSelectElement).value, amount ? { text, amount: Number(amount) } : { text });
    ($("text") as HTMLInputElement).value = "";
    ($("amount") as HTMLInputElement).value = "";
  });
  $("addphoto").onclick = () => run(async () => {
    const file = ($("photo") as HTMLInputElement).files?.[0];
    if (!file) {
      notice("Choose a picture first.", true);
      return;
    }
    notice("Saving the picture.");
    await k.addPhoto(file, { kind: "ledger.old_record", caption: ($("caption") as HTMLInputElement).value.trim() });
    ($("photo") as HTMLInputElement).value = "";
    ($("caption") as HTMLInputElement).value = "";
    notice("Saved. It will be sent when there is a connection.");
  });
  $("rows").addEventListener("click", (ev) => {
    const img = (ev.target as HTMLElement).closest("img.thumb") as HTMLImageElement | null;
    if (img) void showFull(img);
  });
  $("sync").onclick = () => run(async () => {
    const r = await k.sync();
    notice(`Done: ${r.stored} new, ${r.uploaded} sent.`);
  });
  $("invite").onclick = () => run(async () => {
    const role = ($("role") as HTMLSelectElement).value;
    const code = await k.invite(($("rq") as HTMLTextAreaElement).value, role as never, role === "contributor" ? ["ledger.old_record"] : []);
    const out = $("invout");
    out.hidden = false;
    out.textContent = code;
    if (k["opts"].store) await k.sync();
  });
  $("newwords").onclick = () => run(async () => {
    if (!($("newwords-ok") as HTMLInputElement).checked) {
      notice("Tick the box first: the new words are shown once.", true);
      return;
    }
    const { words } = await k.replaceRecovery();
    showWords = words;
  });
  $("remove").onclick = () => run(async () => {
    const v = ($("gone") as HTMLSelectElement).value;
    if (v && confirm("Take this device out? It keeps what it already read, but cannot read anything new.")) {
      await k.remove(v);
      if (k["opts"].store) await k.sync();
    }
  });
}

const photos = new Map<string, PhotoRef>();

/** Say, beside a picture, when its full size is still on its way. */
async function markUnsent(): Promise<void> {
  for (const span of Array.from(document.querySelectorAll<HTMLElement>("span.sending"))) {
    const ref = photos.get(span.dataset.key ?? "");
    span.textContent = ref && !(await k.photoIsSent(ref)) ? "full picture not sent yet" : "";
  }
}

/** Open the full picture in place of the small one. */
async function showFull(img: HTMLImageElement): Promise<void> {
  const ref = photos.get(img.dataset.key ?? "");
  if (!ref) return;
  try {
    notice("Getting the full picture.");
    const blob = await k.getPhoto(ref, (done, total) => notice(`Getting the full picture: ${done} of ${total}.`));
    img.src = URL.createObjectURL(blob);
    img.classList.add("full");
    notice("");
  } catch (e) {
    notice(e instanceof Error ? e.message : "Could not get the picture.", true);
  }
}

function updateLedger(): void {
  const members = k.members();
  const entries: EntryView[] = k.entries();
  const h = k.health();
  const pill = $("health");
  pill.hidden = false;
  pill.className = `pill ${h.level}`;
  pill.textContent = { green: "Safe", amber: "Not yet proven", red: "At risk" }[h.level];
  pill.title = h.reasons.join("\n");
  $("count").textContent = String(entries.length);
  $("rows").innerHTML = entries
    .slice()
    .reverse()
    .map((e) => {
      let text = esc(e.text);
      try {
        const p = JSON.parse(e.text) as { text?: string; amount?: number; photo?: PhotoRef };
        text = esc(`${p.text ?? ""}${p.amount !== undefined ? ` (${p.amount})` : ""}`);
        if (p.photo && /^data:image\/jpeg;base64,[A-Za-z0-9+/=]+$/.test(p.photo.thumb)) {
          photos.set(`${e.author}:${e.seq}`, p.photo);
          text += ` <img class="thumb" src="${p.photo.thumb}" alt="Photo of a record page" data-key="${e.author}:${e.seq}"> <span class="sending" data-key="${e.author}:${e.seq}"></span>`;
        }
      } catch { /* plain text */ }
      return `<tr><td>${new Date(e.ms).toLocaleString()}</td><td class="${e.author === k.deviceId ? "me" : ""}">${esc(who(members, e.author))}</td><td>${esc(e.kind.replace("ledger.", ""))}</td><td>${text}</td></tr>`;
    })
    .join("");
  void markUnsent();
  $("people").innerHTML = `<p>${h.freshCopies} recent copies in ${h.places} places. ${esc(h.reasons.join(". "))}</p>
    <table>${members.map((m) => `<tr><td>${esc(m.label)}${m.device === k.deviceId ? " (this device)" : ""}</td><td>${esc(m.role)}</td><td><code>${m.device.slice(0, 8)}</code></td></tr>`).join("")}</table>`;
  const gone = $("gone") as HTMLSelectElement;
  const keep = gone.value;
  gone.innerHTML = members
    .filter((m) => m.device !== k.deviceId && m.role !== "recovery" && m.role !== "removed")
    .map((m) => `<option value="${m.device.slice(0, 12)}">${esc(m.label)} (${m.device.slice(0, 8)})</option>`)
    .join("");
  if (keep) gone.value = keep;
}

async function run(f: () => Promise<unknown>): Promise<void> {
  try {
    notice("");
    await f();
    render();
  } catch (e) {
    notice(e instanceof Error ? e.message : "Something went wrong.", true);
  }
}

// ---- the offline shell and signed updates --------------------------------------

function registerWorker(): void {
  if (!("serviceWorker" in navigator)) return;
  navigator.serviceWorker.register("sw.js").then((reg) => {
    const consider = () => reg.waiting && void offerUpdate(reg);
    consider();
    reg.addEventListener("updatefound", () => reg.installing?.addEventListener("statechange", consider));
    // Look for a new version whenever the app is opened.
    void reg.update().catch(() => undefined);
  }).catch(() => undefined);
  navigator.serviceWorker.addEventListener("controllerchange", () => {
    if (sessionStorage.getItem("kibiina.updating")) {
      sessionStorage.removeItem("kibiina.updating");
      location.reload();
    }
  });
}

/** A new version is waiting. Offer it only if its release is signed by the key pinned in this installed version. */
async function offerUpdate(reg: ServiceWorkerRegistration): Promise<void> {
  const box = $("update");
  try {
    const [m, s, sw] = await Promise.all([
      fetch(`release.json?fresh=${Date.now()}`, { cache: "no-store" }).then((r) => r.arrayBuffer()),
      fetch(`release.sig?fresh=${Date.now()}`, { cache: "no-store" }).then((r) => r.arrayBuffer()),
      fetch(`sw.js?fresh=${Date.now()}`, { cache: "no-store" }).then((r) => r.arrayBuffer()),
    ]);
    const manifest = new Uint8Array(m);
    const signed = k.verifyRelease(manifest, new Uint8Array(s), fromHex(RELEASE_PUBLIC_KEY_HEX));
    const hash = Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", sw)), (b) => b.toString(16).padStart(2, "0")).join("");
    const listed = (JSON.parse(new TextDecoder().decode(manifest)) as { files: Record<string, string> }).files["sw.js"];
    box.hidden = false;
    if (signed && hash === listed) {
      $("update-text").textContent = "A new version is ready. It is signed by us.";
      const go = $("update-go") as HTMLButtonElement;
      go.hidden = false;
      go.onclick = () => {
        sessionStorage.setItem("kibiina.updating", "1");
        reg.waiting?.postMessage("skipWaiting");
      };
    } else {
      $("update-text").textContent = "A new version was found that is NOT signed by us. Do not use it. Ask the person who looks after this app.";
      ($("update-go") as HTMLButtonElement).hidden = true;
    }
  } catch {
    /* offline: try again next time the app opens */
  }
}

main().catch((e) => {
  app.textContent = `Could not start: ${e instanceof Error ? e.message : String(e)}`;
});
