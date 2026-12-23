import type { Journal } from "./engine.js";
import { KibiinaError } from "./types.js";
import { canLock, isLocked, type Locked, lock, newLockKey, unlock } from "./vault.js";

/**
 * This device's database in the browser. Four stores: the device's secrets,
 * small values, the entries (the log of record) and the names of segments
 * dealt with. Every change from the engine lands in one transaction, so a
 * crash leaves either all of a call or none of it (S40).
 *
 * The secrets (the device's keys, the circle's keys and whatever the app asks
 * to keep) are locked with a key the browser will not export, see vault.ts for
 * what that is worth. A script on the page can still use them, and an unlocked
 * stolen device still opens the app (G-001, G-262). Removal is the defence.
 */
const UNREADABLE =
  "This device can no longer open its saved keys, so nothing was changed. Clear this app's data, then get your records back with the eight words.";

/** Names in the small values that hold keys. Everything else there is not secret. */
const isSecretName = (name: string): boolean => name.startsWith("key/");

/** Another window holds the writer's place, so nothing of this write was kept. */
export class NotWriter extends Error {}

/** Which window writes, where the browser has no Web Locks (G-120). */
interface Place {
  token: string;
  at: number;
}

export class Db {
  /** Null where the browser has no WebCrypto: the secrets are then kept as before. */
  private lockKey: CryptoKey | null = null;

  private constructor(private readonly db: IDBDatabase) {}

  /** Are the secrets on this device locked? */
  get locks(): boolean {
    return this.lockKey !== null;
  }

  static open(name: string): Promise<Db> {
    return new Promise<Db>((resolve, reject) => {
      const req = indexedDB.open(`kibiina-${name}`, 2);
      req.onupgradeneeded = (ev) => {
        const db = req.result;
        if (ev.oldVersion < 1) {
          db.createObjectStore("device");
          db.createObjectStore("kv");
          db.createObjectStore("entries", { keyPath: ["author", "seq"] });
          db.createObjectStore("seen");
        }
        // Version 2: sealed pieces of photographs, kept until they are sent.
        if (ev.oldVersion < 2) db.createObjectStore("chunks");
      };
      req.onsuccess = () => resolve(new Db(req.result));
      req.onerror = () => reject(req.error);
    }).then(async (db) => {
      await db.takeLockKey();
      await db.lockWhatIsNot();
      return db;
    });
  }

  private one(store: string, key: string): Promise<unknown> {
    return new Promise((resolve, reject) => {
      const r = this.db.transaction(store).objectStore(store).get(key);
      r.onsuccess = () => resolve(r.result);
      r.onerror = () => reject(r.error);
    });
  }

  private async takeLockKey(): Promise<void> {
    let key = (await this.one("device", "lock")) as CryptoKey | undefined;
    // Never make a new key over secrets an old one locked: they could not be opened again.
    if (!key && canLock() && !isLocked(await this.one("device", "secrets"))) {
      const made = await newLockKey();
      try {
        // Put if absent: two windows opening at once must end up with one key.
        await this.write((tx) => {
          const s = tx.objectStore("device");
          const get = s.get("lock");
          get.onsuccess = () => {
            if (get.result === undefined) s.put(made, "lock");
          };
        });
      } catch {
        return; // A browser that cannot keep a key object. Kept as before.
      }
    }
    // Read again: ours, or the one another window made a moment ago.
    key ??= (await this.one("device", "lock")) as CryptoKey | undefined;
    this.lockKey = canLock() && key ? key : null;
  }

  /** Lock secrets an older version left in the clear. All in one write, or not at all. */
  private async lockWhatIsNot(): Promise<void> {
    const key = this.lockKey;
    if (!key) return;
    const rows: { store: string; name: string; locked: Locked }[] = [];
    const secrets = await this.one("device", "secrets");
    if (secrets instanceof Uint8Array) rows.push({ store: "device", name: "secrets", locked: await lock(key, "device/secrets", secrets) });
    for (const name of await this.keys("kv")) {
      if (typeof name !== "string" || !isSecretName(name)) continue;
      const v = await this.one("kv", name);
      if (v instanceof Uint8Array) rows.push({ store: "kv", name, locked: await lock(key, `kv/${name}`, v) });
    }
    if (rows.length === 0) return;
    try {
      await this.write((tx) => {
        for (const r of rows) tx.objectStore(r.store).put(r.locked, r.name);
      });
    } catch {
      // A full device. The app must still open: try again next time.
    }
  }

  private async opened(slot: string, v: unknown): Promise<Uint8Array> {
    if (!isLocked(v)) return v as Uint8Array;
    if (!this.lockKey) throw new KibiinaError(UNREADABLE, "storage");
    try {
      return await unlock(this.lockKey, slot, v);
    } catch {
      throw new KibiinaError(UNREADABLE, "storage");
    }
  }

  private async closed(slot: string, bytes: Uint8Array): Promise<Uint8Array | Locked> {
    return this.lockKey ? lock(this.lockKey, slot, bytes) : bytes;
  }

  close(): void {
    this.db.close();
  }

  private all<T>(store: string, query?: IDBKeyRange): Promise<T[]> {
    return new Promise((resolve, reject) => {
      const r = this.db.transaction(store).objectStore(store).getAll(query);
      r.onsuccess = () => resolve(r.result as T[]);
      r.onerror = () => reject(r.error);
    });
  }

  private keys(store: string): Promise<IDBValidKey[]> {
    return new Promise((resolve, reject) => {
      const r = this.db.transaction(store).objectStore(store).getAllKeys();
      r.onsuccess = () => resolve(r.result);
      r.onerror = () => reject(r.error);
    });
  }

  async secrets(): Promise<Uint8Array | null> {
    const v = await this.one("device", "secrets");
    return v === undefined ? null : this.opened("device/secrets", v);
  }

  /** Keep the device's secrets the first time. Never replaces them. */
  async saveSecrets(bytes: Uint8Array): Promise<void> {
    const value = await this.closed("device/secrets", bytes);
    await this.write((tx) => {
      const s = tx.objectStore("device");
      const get = s.get("secrets");
      get.onsuccess = () => {
        if (get.result === undefined) s.put(value, "secrets");
      };
    });
  }

  /** A secret an app keeps beside the device's own, for example the store's token. */
  async kept(name: string): Promise<string | null> {
    const v = await this.one("device", `app/${name}`);
    return v === undefined ? null : new TextDecoder().decode(await this.opened(`device/app/${name}`, v));
  }

  /** Keep (or with null, forget) an app's secret. */
  async keep(name: string, value: string | null): Promise<void> {
    const v = value === null ? null : await this.closed(`device/app/${name}`, new TextEncoder().encode(value));
    await this.write((tx) => {
      const s = tx.objectStore("device");
      if (v === null) s.delete(`app/${name}`);
      else s.put(v, `app/${name}`);
    });
  }

  /** Everything the engine needs to open. */
  async load(): Promise<{
    kvKeys: string[];
    kvValues: Uint8Array[];
    entryIds: Uint8Array;
    entryBytes: Uint8Array[];
    seen: string[];
  }> {
    const [kvKeys, kvValues, entries, seen] = await Promise.all([
      this.keys("kv") as Promise<string[]>,
      this.all<unknown>("kv"),
      this.all<{ author: string; seq: number; id: Uint8Array; bytes: Uint8Array }>("entries"),
      this.keys("seen") as Promise<string[]>,
    ]);
    // Authors in order, each author's log in seq order: the key order of the store.
    const ids = new Uint8Array(entries.length * 32);
    entries.forEach((e, i) => ids.set(e.id, i * 32));
    const opened = await Promise.all(kvValues.map((v, i) => this.opened(`kv/${kvKeys[i]}`, v)));
    return { kvKeys, kvValues: opened, entryIds: ids, entryBytes: entries.map((e) => e.bytes), seen };
  }

  // ---- the writer's place, without Web Locks ---------------------------------------

  /**
   * Read the writer's place and, if `take` says so, change it, in one
   * transaction. Transactions that touch the same store run one after another,
   * across windows, so no two windows can both take it.
   */
  private place(take: (held: Place | undefined) => Place | null | undefined): Promise<boolean> {
    return new Promise((resolve, reject) => {
      const tx = this.db.transaction("device", "readwrite");
      const s = tx.objectStore("device");
      let done = false;
      const get = s.get("writer");
      get.onsuccess = () => {
        const next = take(get.result as Place | undefined);
        if (next === undefined) return;
        done = true;
        if (next === null) s.delete("writer");
        else s.put(next, "writer");
      };
      tx.oncomplete = () => resolve(done);
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error ?? new Error("the write was cancelled"));
    });
  }

  /** Take the place if nobody holds it, or its holder has been quiet for `staleMs`. */
  claimWriter(token: string, staleMs: number): Promise<boolean> {
    return this.place((held) =>
      !held || Math.abs(Date.now() - held.at) > staleMs ? { token, at: Date.now() } : undefined,
    );
  }

  /** Say the holder is still here. False: the place is no longer this one's. */
  renewWriter(token: string): Promise<boolean> {
    return this.place((held) => (held?.token === token ? { token, at: Date.now() } : undefined));
  }

  releaseWriter(token: string): Promise<boolean> {
    return this.place((held) => (held?.token === token ? null : undefined));
  }

  /**
   * Write one engine journal atomically. Resolves only when it is durable.
   * With a `fence`, only the window holding that writer's place may write: the
   * check is part of the same transaction, so a window that was asleep while
   * another took over cannot add to the log.
   */
  async apply(journal: Journal, fence: string | null = null): Promise<void> {
    if (journal.length === 0) return;
    // Lock new keys first: a transaction closes itself if it has to wait for anything else.
    const locked = new Map<number, Uint8Array | Locked>();
    for (const [i, op] of journal.entries()) {
      if (op[0] === "kv" && isSecretName(op[1])) locked.set(i, await this.closed(`kv/${op[1]}`, op[2]));
    }
    let outOfTurn = false;
    const put = (tx: IDBTransaction) => {
      for (const [i, op] of journal.entries()) {
        if (op[0] === "kv") tx.objectStore("kv").put(locked.get(i) ?? op[2], op[1]);
        else if (op[0] === "entry")
          tx.objectStore("entries").put({ author: op[1], seq: op[2], id: op[3], bytes: op[4] });
        else for (const n of op[1]) tx.objectStore("seen").put(1, n);
      }
    };
    try {
      await this.write((tx) => {
        if (fence === null) return put(tx);
        const get = tx.objectStore("device").get("writer");
        get.onsuccess = () => {
          if ((get.result as Place | undefined)?.token === fence) return put(tx);
          outOfTurn = true;
          tx.abort();
        };
      });
    } catch (e) {
      throw outOfTurn ? new NotWriter() : e;
    }
  }

  // ---- sealed pieces of photographs ----------------------------------------------

  /** Keep sealed pieces. `uploaded` false means they still have to be sent. */
  putChunks(rows: { hash: string; bytes: Uint8Array; dir: string; mine: boolean }[]): Promise<void> {
    return new Promise((resolve, reject) => {
      const tx = this.db.transaction("chunks", "readwrite", { durability: "strict" });
      const s = tx.objectStore("chunks");
      for (const r of rows) {
        const get = s.get(r.hash);
        get.onsuccess = () => {
          // The same piece twice is stored once, and never marked unsent again.
          if (get.result === undefined) s.put({ bytes: r.bytes, dir: r.dir, uploaded: !r.mine, mine: r.mine, at: Date.now() }, r.hash);
        };
      }
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error ?? new Error("the write was cancelled"));
    });
  }

  chunk(hash: string): Promise<Uint8Array | null> {
    return new Promise((resolve, reject) => {
      const r = this.db.transaction("chunks").objectStore("chunks").get(hash);
      r.onsuccess = () => resolve(r.result ? (r.result.bytes as Uint8Array) : null);
      r.onerror = () => reject(r.error);
    });
  }

  /** Pieces made here that have not reached the shared place. */
  pendingChunks(): Promise<{ hash: string; bytes: Uint8Array; dir: string }[]> {
    return new Promise((resolve, reject) => {
      const out: { hash: string; bytes: Uint8Array; dir: string }[] = [];
      const cur = this.db.transaction("chunks").objectStore("chunks").openCursor();
      cur.onsuccess = () => {
        const c = cur.result;
        if (!c) return resolve(out);
        if (!c.value.uploaded) out.push({ hash: c.key as string, bytes: c.value.bytes, dir: c.value.dir });
        c.continue();
      };
      cur.onerror = () => reject(cur.error);
    });
  }

  markUploaded(hash: string): Promise<void> {
    return new Promise((resolve, reject) => {
      const tx = this.db.transaction("chunks", "readwrite", { durability: "strict" });
      const s = tx.objectStore("chunks");
      const get = s.get(hash);
      get.onsuccess = () => {
        if (get.result) s.put({ ...get.result, uploaded: true }, hash);
      };
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
    });
  }

  /**
   * Bytes of pieces made here (against the budget) and of pieces still unsent,
   * and when the oldest unsent one was made (0 if unknown: pieces saved by an
   * older version carry no time).
   */
  chunkBytes(): Promise<{ mine: number; pending: number; pendingCount: number; oldestPending: number }> {
    return new Promise((resolve, reject) => {
      const out = { mine: 0, pending: 0, pendingCount: 0, oldestPending: 0 };
      let unknownAge = false;
      const cur = this.db.transaction("chunks").objectStore("chunks").openCursor();
      cur.onsuccess = () => {
        const c = cur.result;
        if (!c) {
          if (unknownAge) out.oldestPending = 0;
          return resolve(out);
        }
        const n = (c.value.bytes as Uint8Array).length;
        if (c.value.mine) out.mine += n;
        if (!c.value.uploaded) {
          out.pending += n;
          out.pendingCount++;
          const at = typeof c.value.at === "number" ? (c.value.at as number) : 0;
          if (at === 0) unknownAge = true;
          else if (out.oldestPending === 0 || at < out.oldestPending) out.oldestPending = at;
        }
        c.continue();
      };
      cur.onerror = () => reject(cur.error);
    });
  }

  private write(fill: (tx: IDBTransaction) => void): Promise<void> {
    return new Promise((resolve, reject) => {
      let tx: IDBTransaction;
      try {
        // "strict" asks the browser to flush to disk before it says it is done.
        tx = this.db.transaction(["device", "kv", "entries", "seen"], "readwrite", {
          durability: "strict",
        });
      } catch (e) {
        reject(e);
        return;
      }
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error ?? new Error("the write was cancelled"));
      try {
        fill(tx);
      } catch (e) {
        tx.abort();
        reject(e);
      }
    });
  }
}
