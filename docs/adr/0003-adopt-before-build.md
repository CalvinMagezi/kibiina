# ADR-0003: Adopt before build

Status: proposed. Decided at the end of M0 by the spike.

## Context

Libraries already do much of the log and sync work. p2panda is a modular
framework for local-first apps with signed, tamper-evident append-only logs and
sync, still at 0.x. iroh offers authenticated peer connections, and its
document protocol gives signed entries and range-based reconciliation; browsers
can run it but only through a relay. Willow and Earthstar and Secure
Scuttlebutt are older designs in the same family. Writing our own log is
possible and the entry format here is small, but it is also the part where a
subtle flaw costs the most.

What none of them supplies as a whole is what the consumers need: circle
membership with removal that resists backdating, recovery from words with a
tested restore, health, the blind store contract, a simulator and a plain-words
join flow.

## Decision

Run a time-boxed spike (BRIEF-01, part 2). Build one tiny scenario two ways:
p2panda, and a minimal log following `spec/03` and `spec/04`. Add
a third look at Evolu (SQLite in the browser, end to end encrypted sync, a
mnemonic for recovery, built around one owner's devices and a relay), kept as
the fall-back reference. `docs/PRIOR_ART.md` (2026-12-01) removes cr-sqlite,
which cannot give signed attributable history, and iroh-docs, because we use
iroh as a transport only. The tries use iroh as the road and OpenDAL as the
store driver, so only the log, group and encryption layers differ.
Judge on measured numbers:

| Measure | Why it matters |
|---------|----------------|
| Bytes added per 100-byte entry | slow links, chat transfer |
| WebAssembly size and whether it runs in iPad Safari at all | the farm manager's device |
| Lines of glue we would own and maintain | long-term cost |
| Can membership removal with a pin be expressed | our hardest rule |
| Can we run it under a deterministic simulator | our gap finder |
| Licence and maintenance activity | a library no one maintains is a debt |
| Time to restore a blank device | the promise we make |
| SQLite for the browser: download size, 100,000 inserts, replay time on the oldest phone | ADR-0008 makes SQLite the default view |
| Hours a week our team would spend keeping it alive | ADR-0007 kill criterion |

Adopt a library only if it passes the browser test and lets us keep our circle
rules above it without forking it. Otherwise write the minimal log and keep the
vectors so a library can replace it later.

## Consequences

Either outcome keeps the layers in `docs/ARCHITECTURE.md`. Record the numbers
in this file, delete the spike's build output, and keep its source small enough
to read in an afternoon.

## Revisit

If the chosen library changes its storage or wire format in a way that breaks
vectors, or loses maintenance.
