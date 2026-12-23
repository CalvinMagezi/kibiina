/**
 * Locks the secrets this device keeps in IndexedDB (ADR-0046).
 *
 * The lock is an AES-256-GCM key made by the browser's WebCrypto with
 * `extractable: false`, kept as a key object in the same database. So:
 *
 * - Looking at the database (dev tools, a script that copies every value off
 *   the page) shows ciphertext, and the key object cannot be exported.
 * - A script running on this origin can still ask that key to open the
 *   secrets, exactly as this library does. This does NOT stop it.
 * - The browser writes the key object to the same profile folder as the data.
 *   A copied profile or a rooted phone may give both.
 */

/** A secret as it sits on disk. */
export interface Locked {
  kibiinaLocked: 1;
  iv: Uint8Array;
  data: Uint8Array;
}

export const isLocked = (v: unknown): v is Locked => typeof v === "object" && v !== null && (v as Locked).kibiinaLocked === 1;

/** WebCrypto is there only on https and localhost (G-120). */
export const canLock = (): boolean => !!globalThis.crypto?.subtle;

export const newLockKey = (): Promise<CryptoKey> => crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);

// The name of the slot is bound in, so one locked value cannot be moved to another slot.
const bound = (slot: string): Uint8Array => new TextEncoder().encode(`kibiina/lock/v1/${slot}`);

export async function lock(key: CryptoKey, slot: string, bytes: Uint8Array): Promise<Locked> {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const data = await crypto.subtle.encrypt({ name: "AES-GCM", iv: iv as BufferSource, additionalData: bound(slot) as BufferSource }, key, bytes as BufferSource);
  return { kibiinaLocked: 1, iv, data: new Uint8Array(data) };
}

export async function unlock(key: CryptoKey, slot: string, v: Locked): Promise<Uint8Array> {
  const out = await crypto.subtle.decrypt({ name: "AES-GCM", iv: v.iv as BufferSource, additionalData: bound(slot) as BufferSource }, key, v.data as BufferSource);
  return new Uint8Array(out);
}
