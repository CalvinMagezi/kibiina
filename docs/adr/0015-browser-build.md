# ADR-0015: The browser build: WebAssembly in memory, JavaScript for storage and network

Status: accepted 2026-12-02.

## Context

The farm manager's device is an iPad and relatives will use cheap phones. They
get a page, not an installer. The page has to hold a circle, work with no signal,
survive a killed tab, and never fork its own log. A browser cannot wait on the
network or on IndexedDB from inside WebAssembly, and the SQLite we use on a
laptop compiles C code that does not build for the browser.

## Decision

1. **One engine, two hosts.** The device logic of `kibiina-node` (keys, invites, writing, sync, restore, removal, health, checkpoints) is the same Rust code in the browser and on a laptop. It was made portable by one storage trait (`Persist`), a settable clock and no file access in the core path. SQLite stays behind a `native` feature that the WebAssembly build turns off.
2. **Memory plus a journal.** The engine works in memory over `MemPersist`, which records every change as a journal. JavaScript drains it after each call and writes it to IndexedDB in one transaction with strict durability, and says "saved" only after that. A crash between the call and the write loses the whole call, never half of it (S40). If the write fails, the engine is rebuilt from the database so memory and disk agree, and the person is told in plain words (S42).
3. **The network is driven from JavaScript.** WebAssembly cannot block on a fetch, so JavaScript lists the store, fetches the files worth fetching, hands the snapshot over (`ListedStore`), and uploads what the engine wrote with put-if-absent. The engine runs the same pull and push as the laptop. A key change learned on the way needs one more round, which the driver runs.
4. **One writer per device.** A window takes a Web Lock before it may write. A second window of the same device reads and shows changes by a broadcast, and takes over when the first closes (S43). Two writers on one key would fork the log.
5. **The shared place behind three calls.** `BlindStoreClient` is `list`, `get` and `putIfAbsent`. `HttpStore` and `tools/blind-server.mjs` are a stand-in: plain HTTP with `If-None-Match: *`. The farm's chosen store (Q3) gets its own adapter of the same three calls. The page does not need to change.
6. **Offline shell and signed updates.** A service worker keeps every file of a release so the app opens with no signal (S44). A new version waits for the person to tap "update". Before offering the button the installed page checks the release manifest's signature against a public key pinned in the installed code, and checks the new worker's hash against the manifest. This catches a tampered or unsigned release being served. It cannot stop one (G-038).
7. **Size.** The release build is 515 KB of WebAssembly (202 KB gzipped), about 666 KB for the whole app before compression, built with `--profile wasm` (size first, LTO, abort on panic).
8. **Testbed, not product.** `examples/ledger-pwa` shows the library doing what the farm app will ask. The farm app lives in its own repository and uses `packages/kibiina-web`.

## Consequences

- The engine API is a set of strings and bytes. Records and members cross as JSON, so the TypeScript types are written by hand next to the Rust.
- A tab holds the whole circle in memory. At 20,000 entries that is a few tens of megabytes. Opening replays and verifies every entry: 4.2 s on this machine and 16.8 s with the CPU slowed four times (S48). That is the number that will force a trusted snapshot before a circle grows past a few years (G-037).
- Device secrets sit in IndexedDB in the clear (G-001). A stolen unlocked iPad exposes the device key. Removal is the defence, and it works (S52). Since ADR-0046 they are locked with a non-extractable key, which does not stop a script on the origin.
- No browser other than Chromium was tested here. Safari behaviour on an iPad is unknown until the maintainers run S40 to S44 on it.

## Revisit

If WebAssembly memory on the cheapest phone is too small for Argon2id at 64 MiB,
lower the setting (ADR-0014). If IndexedDB proves unreliable on iOS, try OPFS
with the same journal.

## Added 2026-12-23: parts built for speed

The profile is still size first, with exceptions for what every open spends its
time in: the hash, cipher and signature crates, and `kibiina-core` and
`kibiina-crypto`. Cost 60 KB gzipped, once per release. Gain about 2 s of every
open of 20,000 records at a cheap phone's speed (docs/measurements.md).

