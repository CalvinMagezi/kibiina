import type { BlindStoreClient } from "./types.js";
import { KibiinaError } from "./types.js";

/** The biggest object the hub and the reference store accept. A segment is at most 8 MiB. */
const MAX_OBJECT_BYTES = 16 << 20;
/** The same as the native hub client's limit on a listing. */
const MAX_LIST_BYTES = 8 << 20;
/** Names asked for at once, so that one answer gets through between two cuts of a poor link (G-158). */
const LIST_PAGE = 200;
/** Tries in a row that bring nothing new before a call gives up. */
const TRIES = 3;
/** The most breaks one call rides out, however much each one brings. */
const MAX_BREAKS = 400;
/** Pages of listings remembered, to be asked about again with their `ETag`. */
const MAX_CACHED_PAGES = 512;

interface Page {
  etag: string;
  names: unknown[];
  more: boolean;
}

/** The store name rule, as `validate_name` in kibiina-sync. */
const okName = (n: unknown): n is string =>
  typeof n === "string" &&
  n.length > 0 &&
  n.length <= 200 &&
  n.split("/").every((part) => part.length > 0 && !part.startsWith(".") && /^[a-z0-9._-]+$/.test(part));

const unreachable = () =>
  new KibiinaError("Cannot reach the shared place right now. Your records are safe here and will go when the connection is back.", "network");

/**
 * Read a response body onto the end of `parts`, which already hold `size`
 * bytes. Returns the new size, or null when it would pass `max`: it stops
 * reading at the limit, so a broken or hostile store cannot fill a cheap
 * phone's memory. When the link breaks it throws, and `parts` keeps what came.
 */
async function readInto(r: Response, parts: Uint8Array[], size: number, max: number): Promise<number | null> {
  if (size + Number(r.headers.get("content-length") ?? 0) > max) {
    await r.body?.cancel().catch(() => undefined);
    return null;
  }
  const reader = r.body?.getReader();
  if (!reader) return size;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) return size;
      size += value.length;
      if (size > max) {
        await reader.cancel().catch(() => undefined);
        return null;
      }
      parts.push(value);
    }
  } catch {
    throw unreachable();
  }
}

function join(parts: Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

/** Try again while the link breaks, a few times. Any other failure is final. */
async function retrying<T>(once: () => Promise<T>, moved: () => boolean = () => false): Promise<T> {
  let stuck = 0;
  for (let breaks = 0; ; breaks++) {
    try {
      return await once();
    } catch (e) {
      if (!(e instanceof KibiinaError) || e.kind !== "network" || (e as { final?: boolean }).final) throw e;
      stuck = moved() ? 0 : stuck + 1;
      if (stuck >= TRIES || breaks >= MAX_BREAKS) throw e;
    }
  }
}

/** The store answered, and said something a second try would not change. */
const refused = (message: string) => Object.assign(new KibiinaError(message, "network"), { final: true });

/**
 * A blind store reached over plain HTTP. This is the stand-in contract the
 * reference server (`tools/blind-server.mjs`) speaks, and what a small server
 * we already run can offer:
 *
 *   GET  /?list=<prefix>   a JSON array of names that start with the prefix, sorted
 *   GET  /<name>           the bytes, or 404
 *   PUT  /<name>           with `If-None-Match: *`: 201 if written, 412 if the name is taken
 *
 * A farm's real store (a Drive folder, a WebDAV share, a bucket) gets its own
 * adapter with these three calls. Nothing else may be assumed of a store.
 *
 * A server may also do better, and this client uses it when it does: pages of
 * a listing (`&after=<name>&limit=<n>`, with `x-kibiina-more: 1` while names
 * are left), an `ETag` on each page so an unchanged one is not sent again, and
 * `Range: bytes=<n>-` to carry on a download from where the link broke.
 */
export class HttpStore implements BlindStoreClient {
  constructor(
    private readonly base: string,
    private readonly token?: string,
  ) {}

  private headers(extra: Record<string, string> = {}): Record<string, string> {
    return this.token ? { ...extra, authorization: `Bearer ${this.token}` } : extra;
  }

  private url(name: string): string {
    return `${this.base.replace(/\/$/, "")}/${name.split("/").map(encodeURIComponent).join("/")}`;
  }

  private async call(url: string, init?: RequestInit): Promise<Response> {
    try {
      return await fetch(url, init);
    } catch {
      throw unreachable();
    }
  }

  /** Pages already seen, so an unchanged one costs a few hundred bytes (G-155). */
  private readonly pages = new Map<string, Page>();

  private async page(url: string): Promise<Page> {
    const cached = this.pages.get(url);
    const r = await this.call(url, { headers: this.headers(cached ? { "if-none-match": cached.etag } : {}) });
    if (r.status === 304 && cached) return cached;
    if (!r.ok) throw refused(`The shared place said no (${r.status}).`);
    const parts: Uint8Array[] = [];
    const whole = await readInto(r, parts, 0, MAX_LIST_BYTES);
    let names: unknown;
    try {
      names = whole === null ? null : JSON.parse(new TextDecoder().decode(join(parts)));
    } catch {
      names = null;
    }
    if (!Array.isArray(names)) throw refused("The shared place sent a list that could not be read. Nothing was changed.");
    const page = { etag: r.headers.get("etag") ?? "", names, more: r.headers.has("x-kibiina-more") };
    if (page.etag) {
      if (this.pages.size >= MAX_CACHED_PAGES) this.pages.clear();
      this.pages.set(url, page);
    }
    return page;
  }

  async list(prefix: string): Promise<string[]> {
    const start = `${this.base.replace(/\/$/, "")}/?list=${encodeURIComponent(prefix)}&limit=${LIST_PAGE}`;
    const out: string[] = [];
    let cursor = "";
    let held = 0;
    for (;;) {
      const url = cursor ? `${start}&after=${encodeURIComponent(cursor)}` : start;
      const page = await retrying(() => this.page(url));
      // A name that breaks the rule, or was not asked for, is never used.
      const names = page.names.filter((n): n is string => okName(n) && n.startsWith(prefix) && n > cursor);
      for (const n of names) {
        out.push(n);
        held += n.length + 3;
      }
      if (!page.more) return out;
      // Only ever forwards, so a broken store cannot send pages round for ever.
      const last = names[names.length - 1];
      if (last === undefined || held > MAX_LIST_BYTES) {
        throw refused("The shared place sent a list that could not be read. Nothing was changed.");
      }
      cursor = last;
    }
  }

  async get(name: string): Promise<Uint8Array | null> {
    let parts: Uint8Array[] = [];
    let size = 0;
    let seen = 0;
    const once = async (): Promise<Uint8Array | null> => {
      const r = await this.call(this.url(name), { headers: this.headers(size ? { range: `bytes=${size}-` } : {}) });
      if (r.status === 404) return null;
      if (!r.ok) throw refused(`The shared place said no (${r.status}).`);
      // The rest of what we hold only if the answer says it starts there.
      if (r.status !== 206 || !r.headers.get("content-range")?.startsWith(`bytes ${size}-`)) {
        if (r.status === 206) throw refused("The shared place sent the wrong part of a file.");
        parts = [];
        size = 0;
      }
      try {
        const whole = await readInto(r, parts, size, MAX_OBJECT_BYTES);
        // Too big to be anything of ours: as good as not there, so one bad file cannot stop every sync.
        if (whole === null) return null;
      } finally {
        size = parts.reduce((n, p) => n + p.length, 0);
      }
      return join(parts);
    };
    // Bytes that arrived before a break are kept, and only the rest is asked for.
    return retrying(once, () => {
      const moved = size > seen;
      seen = Math.max(seen, size);
      return moved;
    });
  }

  async putIfAbsent(name: string, bytes: Uint8Array): Promise<boolean> {
    const r = await this.call(this.url(name), {
      method: "PUT",
      headers: this.headers({ "if-none-match": "*", "content-type": "application/octet-stream" }),
      body: bytes as unknown as BodyInit,
    });
    if (r.status === 412 || r.status === 409) return false;
    if (!r.ok) throw new KibiinaError(`The shared place said no (${r.status}).`, "network");
    return true;
  }
}
