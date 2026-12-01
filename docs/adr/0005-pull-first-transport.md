# ADR-0005: Pull-first transport through blind stores

Status: accepted.

## Context

The farm manager's iPad runs a browser. Browsers cannot open direct connections
to other devices, and iroh's own browser support carries traffic only through
relay servers. Real-time peer to peer is therefore a poor fit for the first
consumer. Dairy records, books and notes tolerate minutes of delay. The farm
and the founders' phones often have no signal at all.

## Decision

The default road is a blind store that devices write to and poll. Every other
road (folder, file bundle, direct peer, relay) plugs in behind the same small
contract. Live peer to peer is a later optimisation, not a dependency.

## Consequences

- No server we must run. A folder, a share or a free bucket is enough.
- Latency is minutes, not seconds. Apps say "last synced" honestly.
- The store can withhold or roll back, so heads from several roads and checkpoints matter (spec 04).
- Polling costs requests. Poll on open, on a timer while visible, and on a button.

## Revisit

If a consumer needs near real-time collaboration, or if a free store's terms or
reliability make polling impractical from the farm.
