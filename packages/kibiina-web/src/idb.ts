import type { Journal } from "./engine.js";

/**
 * This device's database in the browser. Four stores: the device's secrets,
 * small values, the entries (the log of record) and the names of segments
 * dealt with. Every change from the engine lands in one transaction, so a
 * crash leaves either all of a call or none of it (S40).
 *
 * The secrets sit here in the clear. A script on the page could read them, and
 * an unlocked stolen device exposes them (G-001). Removal is the defence.
 */
export class Db {
  private constructor(private readonly db: IDBDatabase) {}

  static open(name: string): Promise<Db> {
    return new Promise((resolve, reject) => {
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
    });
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
    return new Promise((resolve, reject) => {
      const r = this.db.transaction("device").objectStore("device").get("secrets");
      r.onsuccess = () => resolve((r.result as Uint8Array | undefined) ?? null);
      r.onerror = () => reject(r.error);
    });
  }

  /** Keep the device's secrets the first time. Never replaces them. */
  saveSecrets(bytes: Uint8Array): Promise<void> {
    return this.write((tx) => {
      const s = tx.objectStore("device");
      const get = s.get("secrets");
      get.onsuccess = () => {
        if (get.result === undefined) s.put(bytes, "secrets");
      };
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
      this.all<Uint8Array>("kv"),
      this.all<{ author: string; seq: number; id: Uint8Array; bytes: Uint8Array }>("entries"),
      this.keys("seen") as Promise<string[]>,
    ]);
    // Authors in order, each author's log in seq order: the key order of the store.
    const ids = new Uint8Array(entries.length * 32);
    entries.forEach((e, i) => ids.set(e.id, i * 32));
    return { kvKeys, kvValues, entryIds: ids, entryBytes: entries.map((e) => e.bytes), seen };
  }

  /** Write one engine journal atomically. Resolves only when it is durable. */
  apply(journal: Journal): Promise<void> {
    if (journal.length === 0) return Promise.resolve();
    return this.write((tx) => {
      for (const op of journal) {
        if (op[0] === "kv") tx.objectStore("kv").put(op[2], op[1]);
        else if (op[0] === "entry")
          tx.objectStore("entries").put({ author: op[1], seq: op[2], id: op[3], bytes: op[4] });
        else for (const n of op[1]) tx.objectStore("seen").put(1, n);
      }
    });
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
