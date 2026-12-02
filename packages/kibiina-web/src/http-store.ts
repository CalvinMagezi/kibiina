import type { BlindStoreClient } from "./types.js";
import { KibiinaError } from "./types.js";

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
      throw new KibiinaError("Cannot reach the shared place right now. Your records are safe here and will go when the connection is back.", "network");
    }
  }

  async list(prefix: string): Promise<string[]> {
    const r = await this.call(`${this.base.replace(/\/$/, "")}/?list=${encodeURIComponent(prefix)}`, {
      headers: this.headers(),
    });
    if (!r.ok) throw new KibiinaError(`The shared place said no (${r.status}).`, "network");
    return (await r.json()) as string[];
  }

  async get(name: string): Promise<Uint8Array | null> {
    const r = await this.call(this.url(name), { headers: this.headers() });
    if (r.status === 404) return null;
    if (!r.ok) throw new KibiinaError(`The shared place said no (${r.status}).`, "network");
    return new Uint8Array(await r.arrayBuffer());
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
