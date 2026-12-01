# ADR-0002: Single-writer logs and no consensus

Status: accepted.

## Context

We want data to survive the loss of any device and to merge after long offline
periods, with no server required. Options: a blockchain or other consensus
system, a CRDT over shared documents, or per-device append-only logs merged by
union, in the manner of Secure Scuttlebutt and p2panda.

## Decision

Each device writes only its own log. Entries are signed and chained. Merging is
set union with a deterministic replay order. There is no consensus, no token and
no global ledger. Conflicts between devices are the application's to model, as
new entries that refer to older ones (invariant I7).

## Consequences

- Sync is cheap: compare one number per author.
- Nobody can rewrite another device's history, and a copied key shows up as a fork.
- Membership and keys need their own rules (spec 02) because there is no authority to ask.
- Apps with true concurrent edits of the same value must model them as events, not as in-place edits.
- A removed device keeps what it read. Stated plainly in the threat model.

## Revisit

If real consumers need strong ordering across devices that a clock plus author
order cannot give, or if more than three admins are routinely needed.
