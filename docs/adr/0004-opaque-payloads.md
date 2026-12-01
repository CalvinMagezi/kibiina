# ADR-0004: Opaque payloads

Status: accepted.

## Context

Several apps will share the protocol. If the protocol understood payloads it
would need to know farm records, books and notes, and every app's change would
become a protocol change.

## Decision

The protocol carries a `kind` (text, at most 64 bytes) and a `schema` (number)
in the signed header and an opaque CBOR payload sealed inside. It never parses
payloads. Apps define their kinds and schemas in their own repositories.
Contributor limits are expressed by kind only.

## Consequences

- Apps can evolve without touching the protocol.
- The `kind` is in the header, so every member can read it. Stores cannot, because segments are sealed as a whole before they leave a device (spec 05, segment envelope). If a consumer needs kinds hidden from some members, move `kind` into the sealed payload and filter contributors after opening.
- There is no protocol-level query. Apps build tables.
- Provenance (where a number came from) is a convention the apps share, documented in `docs/CONSUMERS.md`, not enforced here.

## Revisit

If two consumers keep re-implementing the same payload shape, publish it as an
optional shared schema, outside the core.
