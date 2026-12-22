# ADR-0021: The hub: a blind store over HTTP, in the command, with proofs and no TLS stack

Status: proposed 2026-12-05. Built behind no flag because it changes no file format and no spec. The maintainer can reject it and nothing else moves. Amended by ADR-0041 (no address is shut out after wrong proofs; each wrong try is slowed).

## Context

ADR-0010 says any device we own can be a blind store. Until now the only roads
were a shared folder and a Node reference server (`tools/blind-server.mjs`) that
the command could not talk to (G-058). A phone has no shared folder. The farm's
first stores are an old laptop and spare phones (Q23), BRIEF-04 needs an
always-on hub, and the install road (`docs/INSTALL.md`) hands people one static
file. So the hub has to be that same file.

The people it serves have weak, intermittent and often paid connections. A road
that cannot resume, that re-sends a whole listing every minute, or that makes a
person install a second runtime, will not be used.

## Decision

1. **The hub is `kibiina hub`, and the client is `HttpStore`,** both in a new crate `kibiina-net`. The crate depends on `kibiina-sync` and `kibiina-crypto` and on nothing else. Hard rule 3 still holds: `kibiina-core` is untouched.
2. **Plain `std`, no async runtime and no TLS stack.** A couple of thousand lines we own, tests included, in place of tens of thousands we would have to audit and compile on a phone. The cost is that the road is not encrypted (point 4).
3. **The contract is the one the browser client already speaks** (`list`, `get`, `put` if absent) plus four additions that are optional for other clients: an `ETag` on listings, `Range` on reads, `X-Kibiina-Sha256` on both directions, and pieces for large writes. The Node reference store and the TypeScript client keep working as they are.
4. **The key never crosses the road.** Each request carries an HMAC of its method, target, length, digest, total and offset (`docs/HUB.md`). Someone watching the Wi-Fi cannot forge or alter a request. We do not add a nonce or a clock: every call is idempotent, so a replay repeats something harmless, and a cheap phone with a wrong date can still talk to the hub. Browsers cannot make this proof without script help, so the hub accepts the plain `Bearer` form on loopback or when told to.
5. **No open mode, no open port by default.** A key is always needed. `kibiina hub` binds loopback. `--lan` is the act of opening the network, and the command says what that means.
6. **Quotas and limits are part of the first version:** bytes held, bytes per object, connections, time per read, lock-out after repeated wrong proofs, and staged uploads that expire.
7. **One shared key per hub** for now (G-082, Q33). Removing a device from the circle does not remove its access to the hub. It still cannot read anything, and the circle's own rules still decide who may write entries. Rotating the key is the cut-off.

## Consequences

- The command grows by `hub` and `link`, and `sync`, `fetch`, `restore` and `restore-test` can use a hub. Nothing in the profile format changes except a stored address (never the key).
- A hub holds names, sizes and times in the clear to anyone with the key, and to anyone on the road. The tags are derived from epoch keys, so this does not link names to people or circles (spec 05).
- The hub is the first thing in this repository that listens on a network. `docs/THREAT_MODEL.md` gets a row, and this ADR is the thing to review.
- Post-quantum: the proof is a symmetric MAC and the contents are sealed with symmetric keys, so nothing here depends on a public-key scheme. A hub does not widen the post-quantum exposure in ADR-0019.

## Revisit

If a person must use the hub across the internet without a tunnel, add TLS
through a pinned, audited stack, or a proxy we document. If one key per hub is
wrong for the estate (staff come and go), do Q33. If anything starts to depend
on the hub being non-idempotent (a delete, an app upload that replaces), the
proof needs a nonce (G-084). If the hub stops being blind (it starts reading
entries to be clever), stop and write a new ADR: that is ADR-0004.
