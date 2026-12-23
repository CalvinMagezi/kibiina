# Measurements

Facts measured on the code, with the date. Never guesses. Each row says how to
reproduce it.

## S47: bytes an entry adds to a 100-byte payload (2026-12-01)

`cargo test -p kibiina-crypto --test size -- --nocapture`

| Case | Budget (spec 03) | Measured | Verdict |
|------|------------------|----------|---------|
| Entry on its own (header, nonce, tag, signature, CBOR framing) | 256 | **244** added (344 bytes total, header 135) | within budget |
| Entry inside a segment | 140 | **142** estimated | 2 over, to settle in M3 (G-016) |

Where the 244 goes: header 135 (circle, author, prev and control_head are
34 bytes each), nonce 24, tag 16, signature 64 and 5 bytes of framing and
lengths. The first try, with an id on the wire and a map with integer keys,
added 289 and failed the budget. Dropping the id (it is derived) and using a
positional array brought it to 244. This is the change spec 03 was told to
make "now, not after the first release".

The in-segment figure removes circle, author and prev (three fields of 34
bytes), because a segment carries them once or implies them by order. The
real number needs the segment format (spec 05, M3).

## M3: segments, sync and the file on disk (2026-12-02)

`cargo test -p kibiina-sync --test folder_sync -- --nocapture`

| What | Measured |
|------|----------|
| Entry in a segment, 100-byte payload | 135.8 bytes added (budget 140). 235.8 bytes per entry in total |
| One year of farm history, 20,001 entries (S45) | 169 segments of about 32 KB each (41 before segments were cut by size, G-153), 4.70 MB in the store, 235.1 bytes per entry |
| Push of that history to a memory store | 0.5 s |
| Pull, open and check all of it | 2.7 s (debug build, optimised dependencies, one core) |
| Time at a 2G rate (about 20 KB per second) | about 4 minutes, and it resumes: a cut transfer loses nothing |

Not measured on a real phone or over a real link. The 2G figure is arithmetic.

## M4: recovery (2026-12-02)

`cargo test -p kibiina-crypto --lib -- --nocapture`

| What | Measured |
|------|----------|
| Recovery keys from eight words, Argon2id 64 MiB, 3 passes, 1 lane | 0.11 s (build machine, one core). Not yet measured on a phone (G-036) |
| Restore test on a circle of a few entries (derive, find pointer, pull, compare, delete) | under one second |

## M5: the browser build (2026-12-02)

`./scripts/web-test.sh` (Chromium 1243 headless, one machine, one core for the page)

| What | Measured |
|------|----------|
| WebAssembly, size-optimised (`--profile wasm`, after wasm-bindgen) | 514,610 bytes |
| The same, gzipped at level 9 | 202,008 bytes |
| Whole app folder before compression (wasm, JavaScript, page, icons, release files) | about 666 KB |
| Open a circle of 20,000 records (replay and verify every entry), this machine | 4.2 s |
| The same with the CPU slowed 4x (a cheap phone's order of speed, not measured on one) | 16.8 s |
| Restore from eight words in the browser, small circle, Argon2id at 64 MiB | under 2 s including the test setup |

Photos of record pages (`photos.test.mjs`, Chromium): a 480 by 360 test page with handwriting-like strokes is a few tens of kilobytes after `prepareImage`, a dense 1600 by 1200 one a few hundred, and the thumbnail inside the record is under 12 KB. Fifty photos over a link that failed every third send: 24 failures, finished after 25 syncs, one file per distinct piece in the store. WebAssembly grew from 514,610 to 524,589 bytes for the blob layer.

With the trusted note (ADR-0022, 2026-12-05), same machine and test (S48):

| What | Before | After |
|------|--------|-------|
| Open 20,000 records in Chromium | 4.2 s | 2.3 s |
| The same with the CPU slowed 4x | 16.8 s | 8.1 s |
| Of that, slowed: read from IndexedDB / the engine | not split | 0.8 s / 2.1 s |
| Open 20,000 records, native, SQLite, release build, checking everything | 1.13 s | 1.13 s |
| The same, with the note (625 signatures checked of 20,001) | 1.13 s | 0.14 s |

The browser gain is smaller than the native one because reading entries out of
IndexedDB and building the list do not shrink (G-090).

The 4x figure is an estimate of a phone, not a measurement of one. A circle of
100,000 entries would take about 80 s at that speed, past the one-minute stop
number in ADR-0008. See G-037.

## ML-KEM-768 in WebAssembly (2026-12-05, spike outside the workspace)

Full table and method in ADR-0019. In short: RustCrypto `ml-kem` adds 42 KB
raw (18 KB gzipped), `libcrux-ml-kem` adds 88 KB raw (26 KB gzipped), against
515 KB (202 KB gzipped) today. Decapsulation is under 1 ms on a server core in
Node for both. The two libraries give identical bytes.

## The hybrid wrap in the browser build (2026-12-05)

Suite 2 (X-Wing, ADR-0019), `--profile wasm`, after wasm-bindgen, against the
same build of `main` just before it.

| What | Before | After |
|------|--------|-------|
| WebAssembly | 533,652 bytes | 640,278 bytes (+106,626, +20%) |
| Gzip level 9 | 208,438 bytes | 235,096 bytes (+26,658, +13%) |
| Public agreement key | 33 bytes | 1,217 bytes |
| One sealed epoch key | 81 bytes | 1,193 bytes |
| Request code | about 120 characters | about 2,400 characters |
| Bytes added per entry in a segment (S47, 100 byte payload) | 132 | 132 |
| The circle's start (genesis and keys, once) | about 0.4 KB | about 5.2 KB |

## Post-quantum checkpoint signature (2026-12-05)

ML-DSA-65 on `libcrux-ml-dsa` 0.0.12, a standalone WebAssembly module built
with `--profile wasm`, timed in Node on a server core. Method as for ML-KEM.

| What | Measured |
|------|----------|
| Module, raw / gzip level 9 | 166,963 / 40,435 bytes (not in the browser build: feature off) |
| Browser build with the checkpoint code changes, feature off | 642,142 bytes (+1,864 over the hybrid wrap alone) |
| Public key, signature | 1,952 and 3,309 bytes |
| Key from seed, sign (including key), verify | 1.4 ms, 2.8 ms, 1.1 ms |
| Checkpoint code, Ed25519 only / with the second signature | about 350 / about 10,500 characters |

## Not yet measured

| What | Needed for | Where |
|------|------------|-------|
| Replay time of a real farm history on the cheapest phone and the iPad | the "over a minute means change course" stop number (ADR-0008). The Chromium numbers above are the first estimate | Lab 0 |
| SQLite for the browser: size, 100,000 inserts, replay time | ADR-0008 | Lab 0 (L0-7) |

## Hub secure road: size of the command and bytes on a poor road (2026-12-05)

`cargo build --release -p kibiina-cli`, x86_64 Linux, the workspace's release profile.
Bytes: `cargo test -p kibiina-net --test secure`.

| What | Measured |
|------|----------|
| `kibiina` before the secure road (the hub, PR 20) | 4,123,560 bytes |
| `kibiina` with the secure road (`snow` and its RustCrypto line) | 4,431,056 bytes, 307,496 more (7.5 percent). G-148 |
| Hello on the wire | 96 bytes out (plus 6 for `KBN1` and the length), 48 back, one round trip |
| Unchanged listing on the secure road | 414 bytes in all, both ways (no proof header) |
| One connection that stores a small file and lists twice | 1,450 bytes in all |
| A 200 KB upload cut three times | at most the object, the pieces in flight and a few hundred bytes a hello |

Not measured: the time a hello takes on a phone (G-145).


## Lab round 1, 2026-12-22, build `0ce5877`

One home Wi-Fi, the hub on an Intel Mac, an Apple chip Mac and a Galaxy Note 10
(Termux, on USB power). The Note is an older flagship, so none of this answers
for a cheap phone (G-027, G-036, G-037 stay open).

| What | Measured |
|------|----------|
| First sync of the Note after joining | 17.1 KB |
| Sync with nothing new | 3.2 to 5.8 KB |
| `keep` of 40 MiB on the Apple chip Mac | 3.2 s, then 33 s and 42.6 MB to send |
| `sync` and `fetch` of those files | 15 s on the hub device, 27 s on the Note |
| `restore --hub` of 20 entries on the Note | 1 s |
| `list` and `check` of 29 entries on the Note | under 0.1 s each |
| Give-up with the Wi-Fi off | 91 s |

## Lab round 2, 2026-12-22, build `37a549c`

| What | Value |
|---|---|
| Phone as hub: 20 MB `sync` from the Apple chip Mac | 15 s, about 20.2 MB of data |
| `lab-run.sh` on the Note 10 | 68 s in all (500 record device check 41 s) |
| `lab-run.sh` on the Intel Mac and the Apple chip Mac | 37 s and 15 s |
| `sync` on the Note with Wi-Fi off, until it gives up | 91 s |

## Cheap-phone speed (2026-12-23)

Chromium headless on the cloud reference machine, 20,000 records written on the
device, processor slowed with the developer tools. Slowed 12x gives the same open
time as the A32 did (G-272), so it is the stand-in used here. It is still not a
phone: each row needs one to confirm it.

| At 12x slower, 20,000 records | Before | After |
|-------------------------------|--------|-------|
| Open the app until it can be used | 11.1 s | 6.1 s |
| Of that: read IndexedDB / the engine | 1.2 s / 5.8 s | 1.2 s / 3.4 s |
| Draw the list again after a change | 13.8 s (all records) | 0.12 s (newest 100) |
| Add one record, until it is on the screen | 28 s | 0.17 s |
| Check every signature (`check`, or a new device) | 36 s | 27 s |
| Sync with nothing new | not measured | 0.2 s |
| A new device's first sync of them | not measured | 38 s, page held |
| WebAssembly gzipped | 278 KB | 338 KB |

At 50,000 records after the changes: 2.3 s, 5.2 s and 13 s to open at 1x, 4x and
12x.

What changed: the hashing, opening and signature crates are built for speed
(`opt-level` 3) and the core crates at 2, with the rest still built for size. The
ledger draws the newest 100 records and more on asking. A write finds the newest
control entry among the control entries, not by sorting the history.

Native, release build, same machine: 20,000 records brought in with
`add --from` in 1.7 s (one at a time, 1,000 took 30 s before, G-190), one `add` on
top of them 0.14 s, `list` 0.18 s.

