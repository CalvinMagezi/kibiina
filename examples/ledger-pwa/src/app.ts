// A small ledger on Kibiina. It is a testbed: it shows the library doing what a
// real app (the farm's, in its own repository) will ask of it, in plain words.
import * as wasm from "../../../packages/kibiina-web/pkg/kibiina_wasm.js";
import { HttpStore, Kibiina, KibiinaError, keepSecret, readSecret } from "../../../packages/kibiina-web/src/index.js";
import type { BlindStoreClient, EntryView, Member, PhotoRef } from "../../../packages/kibiina-web/src/index.js";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const app = $("app");
const esc = (s: string) => s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c] as string);

function notice(text: string, bad = false): void {
  const n = $("notice");
  n.textContent = text;
  n.className = bad ? "bad" : "";
  n.hidden = text === "";
}

// Where the circle is kept. A link sets it once and the page remembers it:
//   https://<host>/#store=/store&token=<secret>     (one origin: the app and its store)
//   https://<app>/#store=https://<store>&token=<secret>
// It travels in the part of the address after the #, which the browser never sends to a
// server, and the page wipes it from the address bar as soon as it has read it (G-274).
// The old ?store=<url> form is still read for tests and the lab, but it carries no token.
let storeLabel = "";
async function storeFromPage(): Promise<BlindStoreClient | undefined> {
  try {
    const hash = new URLSearchParams(location.hash.replace(/^#/, ""));
    const query = new URLSearchParams(location.search);
    const offered = hash.get("store") ?? query.get("store");
    const wiped = offered !== null || hash.has("token");
    // Wiped before anything is waited for, so the token is gone from the address at once.
    if (wiped) history.replaceState(null, "", location.pathname);
    // The address and token are kept locked beside the keys (ADR-0046). An older
    // version kept them in localStorage in the clear: move them once.
    const old = localStorage.getItem("kibiina.store");
    if (old !== null) {
      // If the move fails (a full phone) the old copy stays and is used, and it is tried again.
      await keepSecret("ledger", "store", old).then(() => localStorage.removeItem("kibiina.store"), () => undefined);
    }
    let saved = JSON.parse(localStorage.getItem("kibiina.store") ?? (await readSecret("ledger", "store")) ?? "null") as { url: string; token?: string } | null;
    if (offered) {
      const next = { url: offered, token: hash.get("token") ?? undefined };
      const proto = new URL(next.url, location.origin).protocol;
      if (proto !== "https:" && proto !== "http:") throw new Error("not a web address");
      const same = saved && new URL(saved.url, location.origin).href === new URL(next.url, location.origin).href && saved.token === next.token;
      // A link may set the shared place, but may not quietly move a device that already has one:
      // a swapped link would send its records, sealed, to someone else's store.
      if (!saved || same || confirm(`This link wants to move this device's shared place to ${new URL(next.url, location.origin).host}. Do that?`)) {
        // If it cannot be saved it still works now, and the link can be opened again.
        await keepSecret("ledger", "store", JSON.stringify(next)).catch(() => undefined);
        saved = next;
      }
    }
    if (!saved) return undefined;
    const base = new URL(saved.url, location.origin);
    storeLabel = base.host;
    return new HttpStore(base.href, saved.token);
  } catch {
    return undefined;
  }
}

/** Put text on the clipboard. The Clipboard API needs a secure context, so fall back to the old way. */
async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const box = document.createElement("textarea");
    box.value = text;
    box.style.cssText = "position:fixed;opacity:0";
    document.body.append(box);
    box.select();
    let ok = false;
    try {
      ok = document.execCommand("copy");
    } catch {
      ok = false;
    }
    box.remove();
    return ok;
  }
}

/** Copy and Send buttons for a long code. A code is about 2,400 characters (G-072): nobody should have to select it by hand on a phone. */
function codeButtons(id: string): string {
  const share = typeof navigator.share === "function" ? `<button type="button" class="quiet" data-share="${id}">Send in a message</button>` : "";
  return `<div class="row"><button type="button" class="quiet" data-copy="${id}">Copy</button>${share}</div>`;
}

app.addEventListener("click", (ev) => {
  const b = (ev.target as HTMLElement).closest("button[data-copy], button[data-share]") as HTMLButtonElement | null;
  if (!b) return;
  const text = $(b.dataset.copy ?? b.dataset.share ?? "").textContent ?? "";
  if (b.dataset.copy) void copyText(text).then((ok) => notice(ok ? "Copied. Paste it into a message." : "Could not copy. Touch and hold the code to select it.", !ok));
  else void navigator.share({ text }).catch(() => undefined);
});

let k: Kibiina;
let showWords: string[] | null = null;

/**
 * A page opened from a plain http address on the local network (a laptop's
 * Wi-Fi number) is not a secure context. The browser then has no service
 * worker (so no offline use and no install), no Web Locks (the library then
 * keeps the writer's place in the database) and no WebCrypto digest. Say so, on screen, because a phone has
 * no console. Opened from https, or from localhost, none of this applies (G-120).
 */
function warnIfInsecure(): void {
  if (window.isSecureContext) return;
  const box = $("insecure");
  box.textContent =
    "This address is not secure, so this app cannot work offline and the keys on this device are not locked. Open it from an https address, or from localhost.";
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
  // A new link pasted into a page that is already open only changes the part after the #, which does not reload it.
  addEventListener("hashchange", () => location.reload());
  addEventListener("online", paintNet);
  addEventListener("offline", paintNet);
  paintNet();
  const store = await storeFromPage();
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
  // The first screen works: this version may stay.
  void window.kibiinaStarted?.();
  void watchUpdates();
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
  const named = localStorage.getItem("kibiina.label") ?? "";
  app.innerHTML = `
    <section class="card"><h2>Name this device</h2>
      <p>The other people of the circle see this name beside your records and in the list of devices. Do it first: the code below carries it.</p>
      <label for="devname">Name</label><input id="devname" value="${esc(named)}" maxlength="30" placeholder="for example: Mary's phone">
      <button id="setname" type="button" class="quiet">Save the name</button></section>
    <section class="card"><h2>Start a circle</h2>
      <p>Do this once, on the device of the person who looks after the records.</p>
      <label for="tag">What is it for?</label><input id="tag" value="farm" maxlength="40">
      <button id="create" type="button">Start</button></section>
    <section class="card"><h2>Join a circle</h2>
      <p>1. Give this code to the person who looks after the circle.</p>
      <div class="code" id="req">${esc(k.requestCode())}</div>
      ${codeButtons("req")}
      <p>Your number: <b id="mynumber">${esc(k.checkNumber())}</b>. They will ask to check it.</p>
      <p>2. Paste what they send back.</p>
      <textarea id="inv" placeholder="kib1-inv-..." aria-label="The invite you were sent"></textarea>
      <div id="invsame" hidden><p>Invite number: <b id="invnumber"></b></p>
        <label class="check"><input type="checkbox" id="invok"> Their screen shows the same number</label></div>
      <button id="join" type="button">Join</button>
      <details><summary>I need to get it back after losing a device</summary>
        <label for="words">The eight words from the card</label><input id="words" autocomplete="off" autocapitalize="off" spellcheck="false">
        <label for="restorefile">No shared place? Choose a saved records file too</label><input id="restorefile" type="file">
        <label class="check"><input type="checkbox" id="takeover"> Another device started getting them back and has stopped for good</label>
        <button id="restore" type="button">Get my records back</button></details></section>`;
  $("setname").onclick = () => {
    const name = ($("devname") as HTMLInputElement).value.trim();
    if (!name) {
      notice("Type a name first.", true);
      return;
    }
    // The name is part of the join code, which the engine made when the page opened: open it again.
    localStorage.setItem("kibiina.label", name);
    location.reload();
  };
  $("create").onclick = () => run(async () => {
    const { words } = await k.createCircle(($("tag") as HTMLInputElement).value.trim() || "farm");
    showWords = words;
    render();
  });
  showNumber("inv", "invsame", "invnumber", "invok", (code) => k.inviteCheckNumber(code));
  $("join").onclick = () => run(async () => {
    if (!compared("invsame", "invok")) throw new Error("First check the invite number with the person who sent it, then tick the box.");
    await k.join(($("inv") as HTMLTextAreaElement).value);
    notice("Joined. Getting the records.");
    await k.sync((done, all) => notice(`Joined. Getting the records: ${percent(done, all)}.`));
    // Take back only our own words: "Sync now" may have finished and said so meanwhile.
    if ($("notice").textContent?.startsWith("Joined. Getting")) notice("");
  });
  $("restore").onclick = () => run(async () => {
    notice("Getting your records back. This can take a minute.");
    const file = ($("restorefile") as HTMLInputElement).files?.[0];
    if (file) {
      const got = await k.restoreFromFile(($("words") as HTMLInputElement).value, new Uint8Array(await file.arrayBuffer()));
      notice(`Got ${got.entries} entries back. Now save a new records file and keep it in place of the old one.`);
      return;
    }
    const r = await k.restore(($("words") as HTMLInputElement).value, {
      takeOver: ($("takeover") as HTMLInputElement).checked,
      onProgress: (done, all) => notice(`Getting your records back: ${percent(done, all)}.`),
    });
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
      <table><thead><tr><th>When</th><th>Who</th><th>Kind</th><th>Record</th></tr></thead><tbody id="rows"></tbody></table>
      <button id="older" type="button" class="quiet" hidden>Show older records</button></section>
    <details><summary>Carry the records in a file</summary>
      <p>For a place with no signal, or no shared place at all. Save the records to a file, send the file in a chat, and open it on the other device. It holds the same sealed records as everywhere else, so keep it among the people of the circle.</p>
      <button id="savefile" type="button" class="quiet">Save the records to a file</button>
      <label for="openfile">Open a file from another device</label><input id="openfile" type="file">
      <button id="loadfile" type="button" class="quiet">Add the records from the file</button></details>
    <details><summary>People and safety</summary>
      <div id="people"></div>
      <h2>Let someone in</h2>
      <label for="rq">Their code</label><textarea id="rq" placeholder="kib1-req-..."></textarea>
      <div id="rqsame" hidden><p>Their number: <b id="rqnumber"></b></p>
        <label class="check"><input type="checkbox" id="rqok"> Their screen shows the same number (ask them by voice or in person)</label></div>
      <label for="role">What they may do</label><select id="role"><option value="writer">Add and read records</option><option value="contributor">Add old records only</option><option value="reader">Read only</option></select>
      <button id="invite" type="button">Make an invite</button><div class="code" id="invout" hidden></div><p id="invoutnumber" hidden></p><div id="invbtns" hidden>${codeButtons("invout")}</div>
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
  $("older").onclick = () => {
    shown += PAGE;
    render();
  };
  $("sync").onclick = () => run(async () => {
    const r = await k.sync((done, all) => notice(`Getting the records: ${percent(done, all)}.`));
    notice(`Done: ${r.stored} new, ${r.uploaded} sent.`);
  });
  showNumber("rq", "rqsame", "rqnumber", "rqok", (code) => k.checkNumberOf(code));
  $("invite").onclick = () => run(async () => {
    if (!compared("rqsame", "rqok")) throw new Error("First check their number with them, then tick the box.");
    const role = ($("role") as HTMLSelectElement).value;
    const code = await k.invite(($("rq") as HTMLTextAreaElement).value, role as never, role === "contributor" ? ["ledger.old_record"] : []);
    const out = $("invout");
    out.hidden = false;
    out.textContent = code;
    $("invbtns").hidden = false;
    const number = $("invoutnumber");
    number.hidden = false;
    number.textContent = `Invite number: ${k.inviteCheckNumber(code)}. Their screen must show this number when they paste it.`;
    if (k["opts"].store) await k.sync();
  });
  $("savefile").onclick = () => run(async () => {
    const stamp = new Date().toISOString().slice(0, 10);
    const file = new File([k.exportBundle() as unknown as BlobPart], `kibiina-records-${stamp}.circle`, { type: "application/octet-stream" });
    if (navigator.canShare?.({ files: [file] })) {
      try {
        await navigator.share({ files: [file] });
        notice("Sent.");
        return;
      } catch {
        // The person closed the sheet: fall through and save it instead.
      }
    }
    const link = document.createElement("a");
    link.href = URL.createObjectURL(file);
    link.download = file.name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 10_000);
    notice(`Saved ${file.name}. Send it to the other device.`);
  });
  $("loadfile").onclick = () => run(async () => {
    const file = ($("openfile") as HTMLInputElement).files?.[0];
    if (!file) {
      notice("Choose the file first.", true);
      return;
    }
    const r = await k.importBundle(new Uint8Array(await file.arrayBuffer()));
    ($("openfile") as HTMLInputElement).value = "";
    notice(`Read the file: ${r.stored} new, ${r.duplicates} already here${r.rejected ? `, ${r.rejected} refused` : ""}.`, r.rejected > 0);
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

const PAGE = 100;
/** How many of the newest records are on the screen. */
let shown = PAGE;

function updateLedger(): void {
  const members = k.members();
  // Only a page of records is drawn: drawing a year of them takes many seconds
  // on a cheap phone, on every change (G-090).
  const { total, entries } = k.newest(shown);
  const h = k.health();
  const pill = $("health");
  pill.hidden = false;
  pill.className = `pill ${h.level}`;
  pill.textContent = { green: "Safe", amber: "Not yet proven", red: "At risk" }[h.level];
  pill.title = h.reasons.join("\n");
  $("count").textContent = String(total);
  $("older").hidden = total <= entries.length;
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
    <p>Shared place: ${storeLabel ? esc(storeLabel) : "none. Records move by file."}</p>
    <table>${members.map((m) => `<tr><td>${esc(m.label)}${m.device === k.deviceId ? " (this device)" : ""}</td><td>${esc(m.role)}</td><td><code>${m.device.slice(0, 8)}</code></td></tr>`).join("")}</table>`;
  const gone = $("gone") as HTMLSelectElement;
  const keep = gone.value;
  gone.innerHTML = members
    .filter((m) => m.device !== k.deviceId && m.role !== "recovery" && m.role !== "removed")
    .map((m) => `<option value="${m.device.slice(0, 12)}">${esc(m.label)} (${m.device.slice(0, 8)})</option>`)
    .join("");
  if (keep) gone.value = keep;
}

const percent = (done: number, all: number): string => `${Math.min(99, Math.round((100 * done) / all))}%`;

/** Under a box for a pasted code, show its number once the code reads right. */
function showNumber(input: string, box: string, number: string, tick: string, of: (code: string) => string): void {
  $(input).oninput = () => {
    const code = ($(input) as HTMLTextAreaElement).value;
    let n = "";
    try {
      if (code.trim()) n = of(code);
    } catch {
      // Not a whole code yet. The button says what is wrong with it.
    }
    // Another code is another number: what was ticked no longer counts.
    if ($(number).textContent !== n) ($(tick) as HTMLInputElement).checked = false;
    $(number).textContent = n;
    $(box).hidden = n === "";
  };
}

/** False while a number is shown and its box is not ticked. */
const compared = (box: string, tick: string): boolean => Boolean($(box).hidden) || ($(tick) as HTMLInputElement).checked;

async function run(f: () => Promise<unknown>): Promise<void> {
  try {
    notice("");
    await f();
    render();
  } catch (e) {
    notice(e instanceof Error ? e.message : "Something went wrong.", true);
  }
}

// ---- the offline shell and safe updates (ADR-0061) -------------------------------

type GuardStatus = {
  running: { id: string; version: number } | null;
  before: number | null;
  pending?: number;
  takenOut?: number;
  refused?: string;
};
type Guard = {
  on(f: (message: { type: string; version?: number; code?: string }) => void): void;
  status(): Promise<GuardStatus>;
  apply(): Promise<{ result: string; why?: string }>;
  rollback(): Promise<{ result: string; why?: string }>;
};
declare global {
  interface Window {
    /** Set by kibiina-start.js, which the guard serves. */
    kibiinaGuard?: Guard | null;
    kibiinaStarted?: () => Promise<unknown>;
  }
}

/** The guard decides which release runs. The page only says what it found. */
async function watchUpdates(): Promise<void> {
  const guard = window.kibiinaGuard;
  if (!guard) return;
  guard.on((message) => {
    if (message.type === "guard-changed") {
      say("The part of this app that checks updates has changed. If nobody told you to expect that, ask the person who looks after it before you type anything.");
    } else void paintGuard(guard);
  });
  await paintGuard(guard);
}

function say(text: string): void {
  $("guard-text").textContent = text;
  $("guard").hidden = false;
}

async function paintGuard(guard: Guard): Promise<void> {
  const s = await guard.status();
  const box = $("update");
  box.hidden = s.pending === undefined || s.pending === null;
  if (!box.hidden) {
    $("update-text").textContent = `A new version is ready (${s.pending}). It is signed by us.`;
    ($("update-go") as HTMLButtonElement).onclick = () => void guard.apply();
  }
  const back = $("guard-back") as HTMLButtonElement;
  back.hidden = !s.before;
  back.onclick = () => {
    if (confirm("Go back to the version before? Your records stay.")) void guard.rollback();
  };
  if (s.refused === "wrong-publisher" || s.refused === "damaged" || s.refused === "replaced-key") {
    say("A new version was found that is NOT signed by us. It was not taken. Ask the person who looks after this app.");
  } else if (s.refused === "not-approved") {
    say("A new version was found, but the second signer has not approved it. It was not taken. Ask the person who looks after this app.");
  } else if (s.takenOut) {
    say(`Version ${s.takenOut} did not work and was put aside. This is the one before it.`);
  } else if (s.before) {
    say("");
  } else $("guard").hidden = true;
}

main().catch((e) => {
  app.textContent = `Could not start: ${e instanceof Error ? e.message : String(e)}`;
});
