// The shape of the WebAssembly engine, as wasm-bindgen generates it. Written by
// hand so the rest of the library is type-checked without the generated file.

export type JournalOp =
  | ["kv", string, Uint8Array]
  | ["entry", string, number, Uint8Array, Uint8Array]
  | ["seen", string[]];
export type Journal = JournalOp[];

export interface RawEngine {
  takeJournal(): Journal;
  deviceId(): string;
  hasCircle(): boolean;
  init(tag: string): string[];
  joinRequestCode(): string;
  joinCheckNumber(): string;
  requestCheckNumber(request: string): string;
  inviteCheckNumber(invite: string): string;
  takeOverRestoreTurn(): void;
  restoreWaitsToSend(): boolean;
  invite(request: string, role: string, kinds: string[]): string;
  join(invite: string): string;
  add(kind: string, text: string): void;
  list(): string;
  listNewest(n: number): string;
  members(): string;
  status(): string;
  setWaiting(pieces: number, bytes: number, oldestMs: number): void;
  checkEverything(): number;
  remove(who: string): string;
  setPlace(who: string, place: string): void;
  syncPrefixes(): string[];
  syncWanted(names: string[]): string[];
  restoreFromBundle(words: string, bytes: Uint8Array): string;
  syncTake(names: string[], fileNames: string[], files: Uint8Array[]): string;
  syncRun(names: string[], fileNames: string[], files: Uint8Array[]): string;
  takeUploads(): [string, Uint8Array][];
  exportBundle(): Uint8Array;
  importBundle(bytes: Uint8Array): string;
  restoreBegin(words: string): string;
  restoreAdopt(names: string[], fileNames: string[], files: Uint8Array[]): void;
  restoreCheck(): void;
  restoreClaim(names: string[], fileNames: string[], files: Uint8Array[]): [string, Uint8Array] | null;
  replaceRecovery(): string[];
  restoreFinish(): string;
  restoreTest(words: string, names: string[], fileNames: string[], files: Uint8Array[]): string;
  blobSeal(bytes: Uint8Array): [string, [string, Uint8Array][]];
  blobOpen(epoch: number, size: number, content: string, chunkHashes: string[], chunks: Uint8Array[]): Uint8Array;
  blobDir(epoch: number): string;
  blobChunkOk(hash: string, bytes: Uint8Array): boolean;
  checkpoint(): string;
  proof(code: string): Uint8Array;
  forkCount(): number;
  free(): void;
}

export interface WasmModule {
  default(input?: unknown): Promise<unknown>;
  Engine: {
    newSecrets(): Uint8Array;
    open(
      secrets: Uint8Array,
      label: string,
      kvKeys: string[],
      kvValues: Uint8Array[],
      entryIds: Uint8Array,
      entryBytes: Uint8Array[],
      seen: string[],
    ): RawEngine;
  };
  verifyProof(code: string, proof: Uint8Array): string;
}
