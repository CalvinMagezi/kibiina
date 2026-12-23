import { Db, NotWriter } from "./idb.js";
import { prepareImage, type PrepareOptions } from "./image.js";
import type { RawEngine, WasmModule } from "./engine.js";
import {
  type BlindStoreClient,
  type EntryView,
  type Health,
  KibiinaError,
  type Member,
  type PhotoRef,
  type Role,
  type SyncResult,
} from "./types.js";

export interface OpenOptions {
  /** Names this device's database. One per circle on this origin. */
  name: string;
  /** The generated WebAssembly module (`import * as wasm from "./pkg/kibiina_wasm.js"`). */
  wasm: WasmModule;
  /** Where the .wasm file is, if it is not next to the module. */
  wasmUrl?: string | URL;
  /** What this device is called to others when it asks to join. */
  label?: string;
  /** Where the circle is kept. Without one the device works offline only. */
  store?: BlindStoreClient;
  /** Take the one-writer lock (S43). On by default. Tests may turn it off. */
  lock?: boolean;
  /** Most photograph bytes this device may add. Default 256 MB. */
  maxBlobBytes?: number;
  /** Most files of the shared place held in memory at once while catching up. */
  partFiles?: number;
}

type Listener = () => void;

const MAX_ROUNDS = 6;
const FETCH_AT_ONCE = 6;
/** A long catch-up is read in parts of about this size, each saved before the next (G-092, G-353). */
const PART_FILES = 48;
const PART_BYTES = 512 * 1024;

/** How far a long catch-up has got, in files of the shared place. */
export type SyncProgress = (done: number, total: number) => void;

/** A place in the chain of each author: the names end `<first seq>-<last seq>`, padded. */
const bySeq = (a: string, b: string): number => {
  const x = a.slice(a.lastIndexOf("/") + 1);
  const y = b.slice(b.lastIndexOf("/") + 1);
  return x < y ? -1 : x > y ? 1 : 0;
};
/** Without Web Locks: how often the writing window says it is there, and how long it may be quiet. */
const BEAT_MS = 2000;
const STALE_MS = 15000;

const READ_ONLY =
  "This window only shows the records. Another window of this app is the one that writes. Use that one, or close it.";

/**
 * One device's circle in the browser.
 *
 * The device logic runs in WebAssembly in memory. Every change goes to
 * IndexedDB in one transaction before this object says it succeeded, and the
 * network is driven from here, since WebAssembly cannot wait on it.
 */
export class Kibiina {
  private engine!: RawEngine;
  private writer = false;
  private readonly listeners = new Set<Listener>();
  private channel?: BroadcastChannel;
  private chain: Promise<unknown> = Promise.resolve();
  private timer?: ReturnType<typeof setInterval>;
  private releaseLock?: () => void;
  /** Without Web Locks: the writer's place this window holds, if it holds one (G-120). */
  private holding: string | null = null;
  /** The place under which the state in memory was read. Null where Web Locks do the work. */
  private fence: string | null = null;
  private beat?: ReturnType<typeof setInterval>;
  private syncing: Promise<unknown> = Promise.resolve();

  private constructor(
    private readonly opts: OpenOptions,
    private readonly db: Db,
    private readonly wasm: WasmModule,
    private readonly secrets: Uint8Array,
  ) {}

  static async open(opts: OpenOptions): Promise<Kibiina> {
    await opts.wasm.default(opts.wasmUrl ? { module_or_path: opts.wasmUrl } : undefined);
    const db = await Db.open(opts.name);
    let secrets = await db.secrets();
    if (!secrets) {
      await db.saveSecrets(opts.wasm.Engine.newSecrets());
      secrets = (await db.secrets()) as Uint8Array;
    }
    const k = new Kibiina(opts, db, opts.wasm, secrets);
    await k.reload();
    await k.takeWriterLock();
    k.keepNote();
    if (typeof BroadcastChannel !== "undefined") {
      k.channel = new BroadcastChannel(`kibiina-${opts.name}`);
      k.channel.onmessage = () => {
        // Another window of this app wrote. Show what it wrote.
        if (!k.writer) void k.reload().then(() => k.emit());
      };
    }
    return k;
  }

  // ---- state -------------------------------------------------------------

  /** Can this window write? Only one window per device may (S43). */
  get isWriter(): boolean {
    return this.writer;
  }

  /**
   * Are the keys on this device locked (ADR-0046)? False on an address that is
   * not secure, where the browser has no WebCrypto.
   */
  get secretsLocked(): boolean {
    return this.db.locks;
  }

  get hasCircle(): boolean {
    return this.engine.hasCircle();
  }

  get deviceId(): string {
    return this.engine.deviceId();
  }

  onChange(cb: Listener): () => void {
    this.listeners.add(cb);
    return () => this.listeners.delete(cb);
  }

  private emit(): void {
    for (const l of this.listeners) l();
  }

  private async reload(): Promise<void> {
    const s = await this.db.load();
    this.engine?.free();
    this.engine = this.wasm.Engine.open(
      this.secrets,
      this.opts.label ?? "this device",
      s.kvKeys,
      s.kvValues,
      s.entryIds,
      s.entryBytes,
      s.seen,
    );
    await this.refreshWaiting();
  }

  private async takeWriterLock(): Promise<void> {
    if (this.opts.lock === false) {
      this.writer = true;
      return;
    }
    if (!("locks" in navigator)) return this.takeWriterPlace();
    const name = `kibiina-writer-${this.opts.name}`;
    const first = await new Promise<boolean>((resolve) => {
      void navigator.locks.request(name, { ifAvailable: true }, async (lock) => {
        resolve(lock !== null);
        if (lock === null) return;
        await new Promise<void>((release) => (this.releaseLock = release));
      });
    });
    if (first) {
      this.writer = true;
      return;
    }
    // Wait our turn: when the other window closes, this one takes over.
    void navigator.locks.request(name, async () => {
      await this.reload();
      this.writer = true;
      this.emit();
      await new Promise<void>((release) => (this.releaseLock = release));
    });
  }

  /**
   * Web Locks are missing on a plain http address and in old browsers. There
   * the writer's place is a record in the database: its holder renews it, and
   * another window takes it when it is given up or goes quiet. Safety does not
   * rest on the timing: every write checks the place in its own transaction.
   */
  private async takeWriterPlace(): Promise<void> {
    this.fence = "";
    let taking = false;
    const take = async () => {
      if (taking) return;
      taking = true;
      try {
        const token = Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16)).join("-");
        // A window nobody is looking at only takes a place that was given up.
        const quiet = document.visibilityState === "visible" ? STALE_MS : Infinity;
        if (!(await this.db.claimWriter(token, quiet))) return;
        this.holding = token;
        // Read what another window wrote before this one took its place.
        await this.reload();
        if (this.holding !== token) return;
        this.fence = token;
        this.writer = true;
        this.emit();
      } finally {
        taking = false;
      }
    };
    await take();
    const tick = async () => {
      if (this.holding === null) await take();
      else if (!(await this.db.renewWriter(this.holding))) await this.losePlace();
    };
    this.beat = setInterval(() => void tick().catch(() => undefined), BEAT_MS);
    addEventListener("pagehide", () => {
      if (this.holding !== null) void this.db.releaseWriter(this.holding).catch(() => undefined);
    });
  }

  /** Another window writes now. Drop what is only in memory and show what it wrote. */
  private async losePlace(): Promise<void> {
    this.holding = null;
    this.fence = "";
    this.writer = false;
    await this.reload();
    this.emit();
  }

  /** Give the writer lock up (a window closing politely). */
  close(): void {
    clearInterval(this.timer);
    clearInterval(this.beat);
    if (this.holding !== null) void this.db.releaseWriter(this.holding).catch(() => undefined);
    this.releaseLock?.();
    this.channel?.close();
    this.db.close();
  }

  /**
   * Opening moves on the engine's note of what it has checked, so that the next
   * open checks a different slice of the signatures (ADR-0022). Keep it, or a
   * device that is only ever read on checks the same slice for ever. Nothing
   * depends on it succeeding, and the app does not wait for it. A device in no
   * circle has no note, and must not have its first, default name written down
   * before the person has typed one.
   */
  private keepNote(): void {
    if (!this.writer || !this.engine.hasCircle()) return;
    const journal = this.engine.takeJournal();
    const fence = this.fence;
    this.chain = this.chain.then(() => this.db.apply(journal, fence)).catch(() => undefined);
  }

  private needWriter(): void {
    if (!this.writer) throw new KibiinaError(READ_ONLY, "read-only");
  }

  /** Make everything the engine changed durable, or undo it all. */
  private commit(): Promise<void> {
    // Taken now: this call's changes, and the state they were made on. Call it
    // right after the engine, with nothing awaited in between.
    const engine = this.engine;
    const fence = this.fence;
    const journal = engine.takeJournal();
    const run = async () => {
      try {
        // An earlier write failed and dropped the state these changes build on.
        if (engine !== this.engine) throw new Error("not saved");
        await this.db.apply(journal, fence);
      } catch (e) {
        if (e instanceof NotWriter) {
          await this.losePlace();
          throw new KibiinaError(READ_ONLY, "read-only");
        }
        // Nothing of this call was kept. Forget what the engine did in memory,
        // so memory and disk agree again, and say so (S42).
        await this.reload();
        const full = e instanceof DOMException && e.name === "QuotaExceededError";
        throw new KibiinaError(
          full
            ? "This device is full, so that was not saved. Free some space and try again."
            : "That could not be saved on this device. Nothing was changed. Try again.",
          full ? "storage-full" : "storage",
        );
      }
      this.channel?.postMessage("changed");
    };
    const next = this.chain.then(run, run);
    this.chain = next.catch(() => undefined);
    return next;
  }

  // ---- the circle --------------------------------------------------------

  /** Start a circle. Returns the eight recovery words: show them once. */
  async createCircle(tag: string): Promise<{ words: string[] }> {
    this.needWriter();
    const words = this.engine.init(tag);
    await this.commit();
    this.emit();
    return { words };
  }

  /** What this device shows an admin so it can be let in. */
  requestCode(): string {
    return this.engine.joinRequestCode();
  }

  /** The number to read to whoever lets this device in. Show it beside the code. */
  checkNumber(): string {
    return this.engine.joinCheckNumber();
  }

  /**
   * As an admin: the number of a request you received. Show it, and call
   * `invite` only once the person says their device shows the same one. A
   * request can be swapped on its way (spec 02).
   */
  checkNumberOf(requestCode: string): string {
    return this.engine.requestCheckNumber(requestCode.trim());
  }

  /**
   * The number of an invite. Show it to the admin who made the invite and to
   * the person about to join, and call `join` only once they match. An invite
   * swapped on its way back gives another number (spec 02).
   */
  inviteCheckNumber(invite: string): string {
    return this.engine.inviteCheckNumber(invite.trim());
  }

  /** As an admin: let a device in. Returns the invite to send back. */
  async invite(requestCode: string, role: Role, kinds: string[] = []): Promise<string> {
    this.needWriter();
    const code = this.engine.invite(requestCode.trim(), role, kinds);
    await this.commit();
    this.emit();
    return code;
  }

  /** Join with an invite. Returns the circle's name. */
  async join(invite: string): Promise<string> {
    this.needWriter();
    const tag = this.engine.join(invite.trim());
    await this.commit();
    this.emit();
    return tag;
  }

  /** Write a record. The payload is kept as text (JSON if it is not a string). */
  async append(kind: string, payload: unknown): Promise<void> {
    this.needWriter();
    this.engine.add(kind, typeof payload === "string" ? payload : JSON.stringify(payload));
    await this.commit();
    this.emit();
  }

  /**
   * Tell the health report how many pieces of pictures wait to be sent (G-044).
   * Called after a picture is saved, after a send, and on open.
   */
  private async refreshWaiting(): Promise<void> {
    const w = await this.db.chunkBytes();
    this.engine.setWaiting(w.pendingCount, w.pending, w.oldestPending);
  }

  /**
   * The records that count, oldest first: all of them. With a long history this
   * takes seconds on a cheap phone, so a screen should ask for `newest`.
   */
  entries(): EntryView[] {
    return JSON.parse(this.engine.list()) as EntryView[];
  }

  /** The newest `n` records, oldest first, and how many there are in all. */
  newest(n: number): { total: number; entries: EntryView[] } {
    return JSON.parse(this.engine.listNewest(n)) as { total: number; entries: EntryView[] };
  }

  members(): Member[] {
    return JSON.parse(this.engine.members()) as Member[];
  }

  health(): Health {
    return JSON.parse(this.engine.status()) as Health;
  }

  /** Take a lost device out. `who` is the start of its id. */
  async remove(who: string): Promise<void> {
    this.needWriter();
    this.engine.remove(who);
    await this.commit();
    this.emit();
  }

  async setPlace(who: string, place: string): Promise<void> {
    this.needWriter();
    this.engine.setPlace(who, place);
    await this.commit();
    this.emit();
  }

  // ---- bundles and checkpoints ----------------------------------------------

  exportBundle(): Uint8Array {
    return this.engine.exportBundle();
  }

  async importBundle(bytes: Uint8Array): Promise<{ stored: number; duplicates: number; rejected: number }> {
    this.needWriter();
    const r = JSON.parse(this.engine.importBundle(bytes));
    await this.commit();
    this.emit();
    return r;
  }

  async checkpoint(): Promise<string> {
    this.needWriter();
    const code = this.engine.checkpoint();
    await this.commit();
    return code;
  }

  proof(code: string): Uint8Array {
    return this.engine.proof(code);
  }

  /** Check a checkpoint and a proof. Needs no circle. */
  verifyProof(
    code: string,
    proof: Uint8Array,
  ): { authors: number; entriesSince: number; durable: "yes" | "no" | "unchecked" } {
    return JSON.parse(this.wasm.verifyProof(code, proof));
  }

  // ---- the shared place ------------------------------------------------------

  private need(): BlindStoreClient {
    if (!this.opts.store) throw new KibiinaError("No shared place is set up, so there is nothing to sync with.", "network");
    return this.opts.store;
  }

  private async fetchAll(store: BlindStoreClient, names: string[]): Promise<{ names: string[]; files: Uint8Array[] }> {
    const out: { names: string[]; files: Uint8Array[] } = { names: [], files: [] };
    for (let i = 0; i < names.length; i += FETCH_AT_ONCE) {
      const chunk = names.slice(i, i + FETCH_AT_ONCE);
      const got = await Promise.all(chunk.map((n) => store.get(n)));
      got.forEach((b, j) => {
        if (b) {
          out.names.push(chunk[j]);
          out.files.push(b);
        }
      });
    }
    return out;
  }

  private async listAll(store: BlindStoreClient, prefixes: string[]): Promise<string[]> {
    const lists = await Promise.all(prefixes.map((p) => store.list(p)));
    return lists.flat();
  }

  /**
   * Exchange records with the shared place: read what others wrote, send what
   * this device wrote. Safe to repeat and to cut off. A key change learned on
   * the way needs another round, which this runs.
   */
  sync(onProgress?: SyncProgress): Promise<SyncResult> {
    // One at a time: two running together would fetch the same files twice.
    const next = this.syncing.then(() => this.syncOnce(onProgress));
    this.syncing = next.catch(() => undefined);
    return next;
  }

  private async syncOnce(onProgress?: SyncProgress): Promise<SyncResult> {
    this.needWriter();
    const store = this.need();
    const total: SyncResult = {
      stored: 0, duplicates: 0, rejected: {}, unreadable: 0, held: 0, uploads: 0,
      forks: 0, newKeys: false, rounds: 0, uploaded: 0, chunksSent: 0, chunksPending: 0,
    };
    const add = (r: SyncResult) => {
      total.stored += r.stored;
      total.duplicates += r.duplicates;
      total.unreadable += r.unreadable;
      total.forks += r.forks;
      for (const [k, v] of Object.entries(r.rejected)) total.rejected[k] = (total.rejected[k] ?? 0) + v;
    };
    for (let round = 0; round < MAX_ROUNDS; round++) {
      const names = await this.listAll(store, this.engine.syncPrefixes());
      const wanted = this.engine.syncWanted(names).sort(bySeq);
      // Everything but the last part is taken in and saved as it comes, so a
      // connection that drops keeps what arrived and the next try goes on.
      let at = 0;
      let newKeys = false;
      let part: { names: string[]; files: Uint8Array[] };
      for (;;) {
        part = { names: [], files: [] };
        let bytes = 0;
        const most = this.opts.partFiles ?? PART_FILES;
        while (at < wanted.length && part.names.length < most && bytes < PART_BYTES) {
          const chunk = wanted.slice(at, at + Math.min(FETCH_AT_ONCE, most));
          const got = await this.fetchAll(store, chunk);
          at += chunk.length;
          part.names.push(...got.names);
          part.files.push(...got.files);
          bytes += got.files.reduce((n, f) => n + f.length, 0);
        }
        if (at >= wanted.length) break;
        const t = JSON.parse(this.engine.syncTake(names, part.names, part.files)) as SyncResult;
        await this.commit();
        add(t);
        newKeys ||= t.newKeys;
        onProgress?.(at, wanted.length);
        this.emit();
        // Let the screen draw between parts.
        await new Promise((r) => setTimeout(r, 0));
      }
      const r = JSON.parse(this.engine.syncRun(names, part.names, part.files)) as SyncResult;
      await this.commit();
      const uploads = this.engine.takeUploads();
      for (const [name, bytes] of uploads) {
        await store.putIfAbsent(name, bytes);
        total.uploaded++;
      }
      total.rounds++;
      add(r);
      total.held = r.held;
      if (!r.newKeys && !newKeys) break;
    }
    const blobs = await this.sendPendingChunks(store);
    total.chunksSent = blobs.sent;
    total.chunksPending = blobs.pending;
    this.emit();
    return total;
  }

  // ---- photographs -----------------------------------------------------------------

  /**
   * Add a photograph of a page as a record. The picture is made smaller, cut
   * into sealed pieces and kept on this device first, then the record that
   * points at it is written, with a tiny picture inside it. The pieces go to the
   * shared place when there is a connection, in the background, and the record
   * is already there for everyone to see. A cut connection loses nothing.
   */
  async addPhoto(
    file: Blob,
    opts: { kind: string; caption?: string; extra?: Record<string, unknown> } & PrepareOptions,
  ): Promise<PhotoRef> {
    this.needWriter();
    const img = await prepareImage(file, opts);
    const [metaJson, chunks] = this.engine.blobSeal(img.bytes);
    const meta = JSON.parse(metaJson) as { epoch: number; size: number; content: string; chunks: string[] };
    const budget = this.opts.maxBlobBytes ?? 256 * 1024 * 1024;
    const held = await this.db.chunkBytes();
    if (held.mine + img.bytes.length > budget) {
      throw new KibiinaError("This device has added as many pictures as it is set to hold. Ask the person who looks after the circle.", "storage-full");
    }
    const dir = this.engine.blobDir(meta.epoch);
    try {
      await this.db.putChunks(chunks.map(([hash, bytes]) => ({ hash, bytes, dir, mine: true })));
      await this.refreshWaiting();
    } catch (e) {
      const full = e instanceof DOMException && e.name === "QuotaExceededError";
      throw new KibiinaError(full ? "This device is full, so the picture was not saved. Free some space and try again." : "The picture could not be saved on this device. Try again.", full ? "storage-full" : "storage");
    }
    const ref: PhotoRef = { ...meta, mediaType: img.mediaType, width: img.width, height: img.height, thumb: img.thumbnail };
    // The pieces are safe on this device before the record that needs them exists.
    await this.append(opts.kind, { ...opts.extra, text: opts.caption ?? "", photo: ref });
    return ref;
  }

  /** True while some pieces of this photograph have not reached the shared place. */
  async photoIsSent(ref: PhotoRef): Promise<boolean> {
    const pending = new Set((await this.db.pendingChunks()).map((c) => c.hash));
    return !ref.chunks.some((h) => pending.has(h));
  }

  /**
   * The full picture. Pieces already on this device are used, the rest are
   * fetched and checked. If the sender's pieces have not arrived yet, say so:
   * the tiny picture in the record is what there is for now.
   */
  async getPhoto(ref: PhotoRef, onProgress?: (done: number, total: number) => void): Promise<Blob> {
    const dir = this.engine.blobDir(ref.epoch);
    const pieces: Uint8Array[] = [];
    for (const hash of ref.chunks) {
      let bytes = await this.db.chunk(hash);
      if (!bytes) {
        bytes = await this.need().get(dir + hash);
        if (!bytes) {
          throw new KibiinaError("The full picture has not reached the shared place yet. The small one is what there is for now. Try again later.", "network");
        }
        // Check it before it is kept, so a damaged piece is never trusted or cached.
        if (!this.engine.blobChunkOk(hash, bytes)) {
          throw new KibiinaError("A piece of the picture was damaged on the way and was not used. Try again.", "network");
        }
        await this.db.putChunks([{ hash, bytes, dir, mine: false }]);
      }
      pieces.push(bytes);
      onProgress?.(pieces.length, ref.chunks.length);
    }
    let plain: Uint8Array;
    try {
      plain = this.engine.blobOpen(ref.epoch, ref.size, ref.content, ref.chunks, pieces);
    } catch {
      throw new KibiinaError("The picture was damaged on the way and cannot be shown. Try again.", "other");
    }
    return new Blob([plain as BlobPart], { type: ref.mediaType });
  }

  /** Send the pieces of photographs that have not been sent. Safe to cut off and repeat. */
  private async sendPendingChunks(store: BlindStoreClient): Promise<{ sent: number; pending: number }> {
    let sent = 0;
    const queue = await this.db.pendingChunks();
    try {
      for (let i = 0; i < queue.length; i += 3) {
        await Promise.all(
          queue.slice(i, i + 3).map(async (c) => {
            await store.putIfAbsent(c.dir + c.hash, c.bytes);
            await this.db.markUploaded(c.hash);
            sent++;
          }),
        );
      }
    } catch {
      // A bad link. What was not sent stays on this device and goes next time.
    }
    await this.refreshWaiting();
    return { sent, pending: (await this.db.chunkBytes()).pendingCount };
  }

  /**
   * Sync when the app opens, on a timer while it is visible, when the
   * connection comes back, and when the window is shown again.
   */
  startAutoSync(intervalMs = 30_000, onError?: (e: unknown) => void): void {
    const go = () => {
      if (document.visibilityState === "visible" && navigator.onLine && this.writer && this.opts.store && this.hasCircle) {
        this.sync().catch((e) => onError?.(e));
      }
    };
    clearInterval(this.timer);
    this.timer = setInterval(go, intervalMs);
    addEventListener("online", go);
    document.addEventListener("visibilitychange", go);
    go();
  }

  // ---- getting it back ---------------------------------------------------------

  /**
   * On a blank device: get the circle back from the eight words. It can be run
   * again if it broke part way. Set `takeOver` only when the person says the
   * other device that was restoring has stopped.
   */
  async restore(
    words: string,
    opts: { takeOver?: boolean; onProgress?: SyncProgress } = {},
  ): Promise<{ entries: number; newestMs: number | null }> {
    this.needWriter();
    const store = this.need();
    const prefix = this.engine.restoreBegin(words);
    const names = await store.list(prefix);
    const files = await this.fetchAll(store, names);
    this.engine.restoreAdopt(names, files.names, files.files);
    await this.commit();
    if (opts.takeOver) this.engine.takeOverRestoreTurn();
    if (this.engine.restoreWaitsToSend()) {
      // An earlier try signed and did not finish sending. Only send.
      await this.sync();
    } else {
      await this.sync(opts.onProgress); // read the whole log
      this.engine.restoreCheck(); // refuses a card that was replaced
      // Take a turn at the recovery member's log. Two devices restoring at once
      // would fork it, so each puts a numbered claim that only one can win (G-030).
      let waited = 0;
      for (;;) {
        const names = await store.list(prefix);
        const claims = await this.fetchAll(store, names.filter((n) => n.endsWith(".claim")));
        const claim = this.engine.restoreClaim(names, claims.names, claims.files);
        if (claim && (await store.putIfAbsent(claim[0], claim[1]))) break;
        if (++waited > 150) {
          throw new KibiinaError(
            "Another device is restoring right now. Wait a few minutes and try again. If that device was switched off, try again and take over.",
            "other",
          );
        }
        // Someone else has the turn. Let them finish, read what they wrote, ask again.
        await new Promise((r) => setTimeout(r, 2000));
        await this.sync();
      }
    }
    const r = JSON.parse(this.engine.restoreFinish()) as { entries: number; newestMs: number | null };
    await this.commit();
    await this.sync(); // send our own add
    this.emit();
    return r;
  }

  /**
   * On a blank device with no shared place: get the circle back from the eight
   * words and a saved `.circle` file (ADR-0065). Nothing is sent anywhere. Ask
   * the person to save a new file afterwards and keep it in place of the old
   * one: it is what stops a later restore from clashing with this one.
   */
  async restoreFromFile(words: string, file: Uint8Array): Promise<{ entries: number; newestMs: number | null }> {
    this.needWriter();
    let r: { entries: number; newestMs: number | null };
    try {
      r = JSON.parse(this.engine.restoreFromBundle(words, file));
    } catch (e) {
      // Nothing of a restore that failed part way is kept.
      await this.reload();
      throw e;
    }
    await this.commit();
    this.emit();
    return r;
  }

  /**
   * The words were lost but devices survive: make new ones. The old words stop
   * working, the key changes, and the new words are returned to show once.
   */
  async replaceRecovery(): Promise<{ words: string[] }> {
    this.needWriter();
    const words = this.engine.replaceRecovery();
    await this.commit();
    this.emit();
    if (this.opts.store) await this.sync().catch(() => undefined);
    return { words };
  }

  /** Prove the words rebuild the circle, writing nothing to the shared place. */
  async restoreTest(words: string): Promise<{ equal: boolean; liveEntries: number; restoredEntries: number; missing: number; extra: number }> {
    this.needWriter();
    const store = this.need();
    const once = async () => {
      await this.sync();
      const names = await store.list("");
      const files = await this.fetchAll(store, names);
      const r = JSON.parse(this.engine.restoreTest(words, names, files.names, files.files));
      await this.commit();
      return r;
    };
    let r = await once();
    // A record saved here while the files were being read is not sent yet.
    // That says nothing about the words, so send it and look again (G-558).
    if (!r.equal && r.missing > 0) r = await once();
    this.emit();
    return r;
  }

  /** For tests and diagnostics: the number of forks this device has seen (a copied key). */
  forkCount(): number {
    return this.engine.forkCount();
  }
}

/**
 * Keep a secret of the app's (a store token) in this device's database, locked
 * the same way as the keys. Null forgets it. `name` is the same as in `open`.
 */
export async function keepSecret(name: string, slot: string, value: string | null): Promise<void> {
  const db = await Db.open(name);
  try {
    await db.keep(slot, value);
  } finally {
    db.close();
  }
}

export async function readSecret(name: string, slot: string): Promise<string | null> {
  const db = await Db.open(name);
  try {
    return await db.kept(slot);
  } finally {
    db.close();
  }
}
