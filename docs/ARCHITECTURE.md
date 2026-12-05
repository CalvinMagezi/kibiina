# Architecture

The five layers, what lives in each, and what can see what. The normative
detail is in `spec/`. This page is the map.

## Layers

| Layer | What it is | Code | Sees plaintext |
|-------|------------|------|----------------|
| App bundle | Static page, scripts, styles. Holds no data and no secrets | the consumer's repo, plus `apps/hosting-probe` here | the code only |
| Circle | Who belongs, roles, keys, epochs | `kibiina-core` (M2) | members only |
| Log | Signed, encrypted, append-only entries per device | `kibiina-core`, `kibiina-store` | members only |
| Sync | Roads that move entries: folder, blind store, the hub over HTTP, file bundle, later direct | `kibiina-sync`, `kibiina-net` | ciphertext only |
| Store and recovery | The local copy, blind backups, recovery words, health, restore test | `kibiina-store`, `kibiina-backup` | members only locally, ciphertext remotely |
| Projection | A disposable local SQLite file folded from the log, which apps query. Rebuilt by replay when lost or when the schema changes (ADR-0008) | the consumer's reducer, behind a small driver trait | members only |

## Who holds what

```
farm circle                         Coffee circle (a different circle)
  farm iPad        (writer)              coffee manager phone (writer)
  main laptop      (admin)               family server replica (always on)
  home laptop      (replica, always on)  admin phone (admin)
  relative phones  (contributors)
  offsite store    (ciphertext only)
```

A device holds a circle only if it is a member of that circle. The same
laptop may belong to both, with separate keys, separate local stores and
separate tags. A coffee device that is not in the farm circle never
receives farm ciphertext, cannot name the circle, and could not read it
if it did.

## Data flow of one entry

1. The app asks the core to append `farm.milk_sale` with a payload.
2. The core seals it under the current epoch key, chains it, signs it, stores it locally. The app sees it immediately: no network was needed.
3. When a road is open, sync packs new entries into a segment and puts it in the blind store, or hands it to a peer.
4. Other devices fetch, run the ingest checks (03), store it, and rebuild their tables.
5. The app on each device shows the same row, with the author and the road it arrived by.

## What a hosted piece can see

| Piece | Sees | Cannot see |
|-------|------|------------|
| Static host serving the app | which page was requested, from where, when | any data, any key |
| Blind store | names, sizes, upload times, connecting addresses | circle, people, kinds, content |
| Relay (later) | encrypted traffic between devices, device ids, when | content |
| A member's device | everything in its circles | circles it is not in |
| A removed member's device | everything it saw before removal | anything sealed after the rotation |

## Layout of this repository

```
spec/               the protocol, in plain text
conformance/        fixed vectors any implementation must reproduce
crates/             kibiina-core, -store, -sync, -backup, -sim, -cli
apps/hosting-probe/ a static page that tests hosts and devices
docs/               product, plan, tests, threats, consumers, hosting
docs/briefs/        one handover brief per build session
```

## Boundaries that keep it reusable

- `kibiina-core` has no I/O, no clock and no randomness. It compiles to WebAssembly and runs under the simulator.
- Consumers talk to the core through a small API and never touch entries directly.
- Apps own their schemas. The protocol never inspects a payload.
- Adapters for other projects live outside this repository's core crates, in their own crates or in the consumer's repo. The core takes no dependency on any consumer.
- No consumer-specific names, hosts, tokens or people appear in code, tests or fixtures here. Use placeholders such as `example.com`.

## Build targets

| Target | Used by |
|--------|---------|
| Native library and `circle` binary | laptops, servers, tests |
| WebAssembly with a TypeScript wrapper | PWAs on iPad, Android, desktop browsers |
| Kotlin binding through UniFFI (later) | Android apps |
| C ABI (later, if needed) | anything else |

## Where existing work may replace ours

The spike (ADR-0003) compares two ways to get the log and sync layers:
p2panda and a minimal log of our own, with Evolu kept as a reference. iroh is
the road in both. Whichever wins, the circle
rules, recovery, health, the blind store contract, the simulator and the
conformance vectors stay ours, because they are what the consumers need and
what no library supplies as a whole.
