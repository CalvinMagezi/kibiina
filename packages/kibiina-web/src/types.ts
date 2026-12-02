/** What a person sees of one record. */
export interface EntryView {
  /** Hex device id of whoever wrote it. */
  author: string;
  seq: number;
  kind: string;
  /** The payload, as the text the app stored. */
  text: string;
  /** When its writer says it was written (an ordering aid, not proof of time). */
  ms: number;
}

export interface Member {
  device: string;
  label: string;
  role: string;
}

export interface HealthRow {
  device: string;
  label: string;
  role: string;
  place: string;
  lastSeenMs: number | null;
  isMe: boolean;
}

export interface Health {
  level: "green" | "amber" | "red";
  freshCopies: number;
  places: number;
  reasons: string[];
  rows: HealthRow[];
  lastRestoreMs: number | null;
  nowMs: number;
}

export interface SyncResult {
  stored: number;
  duplicates: number;
  rejected: Record<string, number>;
  unreadable: number;
  held: number;
  uploads: number;
  forks: number;
  newKeys: boolean;
  /** Rounds the sync took (more than one after a key change). */
  rounds: number;
  /** Files sent to the store. */
  uploaded: number;
  /** Pieces of photographs sent in this sync. */
  chunksSent: number;
  /** Pieces still waiting to be sent (a bad link, or still going). */
  chunksPending: number;
}

/** What an app keeps in its record to find a photograph again. */
export interface PhotoRef {
  epoch: number;
  size: number;
  content: string;
  chunks: string[];
  mediaType: string;
  width: number;
  height: number;
  /** A tiny picture as a data URL, shown at once in a list. */
  thumb: string;
}

export type Role = "admin" | "writer" | "contributor" | "reader";

/**
 * The smallest thing a circle can be kept on: three calls (spec 05). A
 * store adapter implements these over whatever the farm chose.
 */
export interface BlindStoreClient {
  /** Names that start with `prefix`. */
  list(prefix: string): Promise<string[]>;
  get(name: string): Promise<Uint8Array | null>;
  /** True if this call wrote it, false if the name was already taken. */
  putIfAbsent(name: string, bytes: Uint8Array): Promise<boolean>;
}

/** Thrown for things a person can act on, in plain words. */
export class KibiinaError extends Error {
  constructor(
    message: string,
    readonly kind: "storage-full" | "read-only" | "storage" | "network" | "other" = "other",
  ) {
    super(message);
    this.name = "KibiinaError";
  }
}
