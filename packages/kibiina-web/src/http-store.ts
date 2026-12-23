import type { BlindStoreClient } from "./types.js";
import { KibiinaError } from "./types.js";

/** The biggest object the hub and the reference store accept. A segment is at most 8 MiB. */
const MAX_OBJECT_BYTES = 16 << 20;
/** The same as the native hub client's limit on a listing. */
const MAX_LIST_BYTES = 8 << 20;

/** The store name rule, as `validate_name` in kibiina-sync. */
const okName = (n: unknown): n is string =>
  typeof n === "string" &&
  n.length > 0 &&
  n.length <= 200 &&
  n.split("/").every((part) => part.length > 0 && !part.startsWith(".") && /^[a-z0-9._-]+$/.test(part));

const unreachable = () =>
  new KibiinaError("Cannot reach the shared place right now. Your records are safe here and will go when the connection is back.", "network");

/**
 * A response body, or null when it is bigger than `max`. It stops reading at
 * the limit, so a broken or hostile store cannot fill a cheap phone's memory.
 */
async function readUpTo(r: Response, max: number): Promise<Uint8Array | null> {
  if (Number(r.headers.get("content-length") ?? 0) > max) {
    await r.body?.cancel().catch(() => undefined);
    return null;
  }
  const reader = r.body?.getReader();
  if (!reader) return new Uint8Array(0);
  const parts: Uint8Array[] = [];
  let size = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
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
  const out = new Uint8Array(size);
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

/**
 * A blind store reached over plain HTTP. This is the stand-in contract the
 * reference server (`tools/blind-server.mjs`) speaks, and what a small server
 * we already run can offer:
 *
 *   GET  /?list=<prefix>   a JSON array of names that start with the prefix
 *   GET  /<name>           the bytes, or 404
 *   PUT  /<name>           with `If-None-Match: *`: 201 if written, 412 if the name is taken
 *
 * A farm's real store (a Drive folder, a WebDAV share, a bucket) gets its own
 * adapter with these three calls. Nothing else may be assumed of a store.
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

  async list(prefix: string): Promise<string[]> {
    const r = await this.call(`${this.base.replace(/\/$/, "")}/?list=${encodeURIComponent(prefix)}`, {
      headers: this.headers(),
    });
    if (!r.ok) throw new KibiinaError(`The shared place said no (${r.status}).`, "network");
    const body = await readUpTo(r, MAX_LIST_BYTES);
    let names: unknown;
    try {
      names = body === null ? null : JSON.parse(new TextDecoder().decode(body));
    } catch {
      names = null;
    }
    if (!Array.isArray(names)) throw new KibiinaError("The shared place sent a list that could not be read. Nothing was changed.", "network");
    // A name that breaks the rule, or was not asked for, is never used.
    return names.filter((n): n is string => okName(n) && n.startsWith(prefix));
  }

  async get(name: string): Promise<Uint8Array | null> {
    const r = await this.call(this.url(name), { headers: this.headers() });
    if (r.status === 404) return null;
    if (!r.ok) throw new KibiinaError(`The shared place said no (${r.status}).`, "network");
    // Too big to be anything of ours: as good as not there, so one bad file cannot stop every sync.
    return readUpTo(r, MAX_OBJECT_BYTES);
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
