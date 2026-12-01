# ADR-0010: Any device we own can be a blind store

Status: accepted 2026-12-01. Needs no spec change.

## Context

The blind store contract (spec 05) is three calls: put if absent, get, list. A
store never reads a circle. Anything that can keep named bytes qualifies.

An earlier idea was neighbours backing each other up, with data split into
shards. That is a design for strangers who do not trust each other. We are not
that. Every device in the first years belongs to the maintainers, their families or the
estate, and the data is sealed before it leaves a device anyway.

## Decision

- **A store is a role, not a kind of machine.** Membership in a circle is separate from holding its ciphertext. A device can be a store for a circle it is not a member of.
- **Stores we use first,** all already owned or already paid for: the old laptop at home, a spare laptop, a folder on a server we already run, a Drive folder already in use (Q3), a USB disk carried by hand. A phone can hold a store too (Termux, `docs/LAB.md`, L0-5).
- **Full copies of ciphertext, not shards.** Every store we run holds whole segments. No erasure coding and no custodian incentives until a third party holds our data, which is not planned.
- **Health counts places.** Two stores in one house are one place (spec 06).
- **On the estate,** a hub in each cluster of buildings is a store for the other clusters' circles. The estate becomes its own backup network, with no outside party in the middle. Which hub holds which circle is an admin decision recorded in the circle.

## Consequences

- No purchases to start. A Raspberry Pi or similar is added later only when a lab result shows the need.
- A store sees circle tags, segment sizes and timing. On estate-owned machines that stays inside the estate. For a store on a rented server it is the metadata listed in `docs/THREAT_MODEL.md`.
- The `Store` trait needs a folder implementation, a Drive implementation (Q3), and an HTTP one for hubs. A USB disk is the folder implementation. Apache OpenDAL is the planned driver for everything that is not a plain folder (`docs/PRIOR_ART.md`). Each driver reports at startup whether it can do a conditional write, because Drive cannot do an atomic one (G-011, G-012).
- When several hubs should act as one store, Garage (an S3 compatible store built for small, unreliable, self-run clusters) is the likely tier. Not for the farm pilot. Test conditional writes first (G-014).

## Revisit

If we ever store data for people outside the estate's control, reopen the
shard and incentive question with a new ADR.
