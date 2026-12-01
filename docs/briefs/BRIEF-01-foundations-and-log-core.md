# Session brief 1: confirm the scaffold, run the spike, build the log core (M0 and M1)

Date: 2026-12-01. From: the maintainer (via the planning chat). For: the coding session
on the maintainer's laptop, started in a fresh clone.

Read `CLAUDE.md`, then `docs/PRODUCT.md`, `docs/ARCHITECTURE.md`,
`spec/00` to `spec/04`, and `docs/BUILD_PLAN.md` (M0 and M1). The non-goals are
locked: **not a product, no consensus, no token, no server we must run.**

## Ground rules for this session

- **Disk space.** This laptop fills up. Run `./scripts/disk-check.sh` before any build and stop if free space is under 20 GB. Prefer `cargo check` and `cargo test -p <crate>`. The spike pulls large dependency trees: build it with `CARGO_TARGET_DIR=/tmp/kibiina-spike-target` and delete that folder as soon as the numbers are recorded. Do not install the Android NDK, emulators or large model files.
- **Do not commit or push** unless the maintainer asks. The folder is a fresh git repository with nothing committed.
- **No frontend work** beyond fixing `apps/hosting-probe` if it has bugs.
- **No invented cryptography.** Use audited crates for every primitive.
- **Stop at each checkpoint** and summarise for the maintainer in plain words before going on.
- Anything surprising goes in `docs/GAPS.md` the same session, before you fix it.
- Product manager hat: for each choice, say in one line who it helps and what it costs the people this is for.

## Part 1: confirm the scaffold (about 20 minutes)

1. `./scripts/disk-check.sh` then `./scripts/check.sh`. It was green in a Linux container. Fix anything that differs on macOS and note it.
2. Read `docs/GAPS.md` seed gaps G-001 to G-010 so you do not rediscover them.
3. Create the branch `m0-foundations`.
3a. The rename for ADR-0001 is already done (crates `kibiina-*`, binary `kibiina`). Confirm the gates are green and move on. The word "circle" stays where it means the concept (Q21).
4. Add `SECURITY.md` (a contact route the maintainer chooses, and the "do not use for anything you cannot lose" notice) and `.github/workflows/ci.yml` running the same steps as `scripts/check.sh` without secrets. Do not push or enable it.

**Checkpoint A:** the scaffold is green on the laptop. Tell the maintainer what you changed.

## Part 2: help the maintainer start the 14-day canary (day one)

You cannot deploy. The maintainer does. Write them a 10-line list of what to do, using
`apps/hosting-probe/README.md` and `docs/HOSTING.md`:

- put the folder on two candidate hosts
- open it on the farm-style iPad, an Android phone and a laptop
- add to Home Screen on the iPad and phone
- press "Ask for persistent storage" and note the answer
- test airplane mode
- open again on days 1, 3, 7 and 14, and paste each report into `docs/LAB.md`

Read the first reports when they bring them back. Update `docs/HOSTING.md` with
facts only: the host, the date, what the probe said.

## Part 3: the spike (half a day, time-boxed)

Goal: decide whether to adopt a library for the log and sync, or write the
minimal log in `spec/03` and `spec/04`. Rules are in ADR-0003.

Build **one small scenario, two ways**, in `spike/p2panda` and
`spike/minimal`. Each is a separate Cargo project outside the workspace.
Use iroh as the road and OpenDAL as the store driver in every try, so only the
log, group and encryption layers differ (`docs/PRIOR_ART.md`). Then spend at
most half a day on a third look at Evolu as the fall-back reference (read its
docs, run its smallest example, note how recovery, removal of a member and a
blind store would map) and measure SQLite for the browser as listed in
ADR-0003. cr-sqlite and iroh-docs are out. The estate is the customer, so judge each option by how many hours a
week our own team would need to keep it alive (ADR-0007).

The scenario:

1. Three writers, A, B and C. Each writes 50 entries of about 100 bytes.
2. C is offline for a simulated week and writes 20 more.
3. A folder stands in for the blind store. Each writer uploads what it has and downloads what it lacks.
4. All three end with the same 170 entries and the same state hash.
5. A blank device D restores everything from the folder with only a secret it was given.
6. Remove B: B's later writes must be refused, B's earlier writes must stay.

For each, record in the ADR:

| Measure | Notes |
|---------|-------|
| bytes on disk and in the folder per 100-byte entry | |
| lines of glue code you wrote | |
| can step 6 be expressed without forking the library | the removal pin rule from spec 02 |
| does it compile to WebAssembly, and does it run in a browser at all | try the iroh browser example path and p2panda's web notes; say what you could not test |
| is it driveable from a deterministic simulator | can time and randomness be injected |
| maintenance and licence | last release, open issues, licence |

Do not polish. Do not leave the spike's build output on disk. When done, write
ADR-0003 (decision and numbers) and ADR-0006 (the crypto crates you will use in
either case: signatures, hashes, authenticated encryption, key derivation,
random, deterministic CBOR; with versions and why).

**Checkpoint B:** show the maintainer the table and your recommendation. Say plainly
what you did not test (especially iPad Safari). Do not start M1 until they agree.

## Part 4: build M1, the log core

Follow `docs/BUILD_PLAN.md` M1. Suggested order, each step with tests first:

1. **`kibiina-crypto` crate** (new, workspace member): implements `Hasher`, `Signer`, `Verifier`, `Aead` and `Entropy` from `kibiina-core::crypto` with the crates in ADR-0006. It is the only crate with crypto dependencies. No `unsafe`.
2. **Codec** in `kibiina-core`: deterministic CBOR for `Header` and sealed entries, strict decoding with size limits. Reject unknown versions and non-canonical bytes.
3. **Seal and open**: nonce from `Entropy`, header as associated data, entry id, signature.
4. **Ingest checks** in the exact order of `spec/03`. One error variant per check and one test per variant. Add the variants to `Error`.
5. **Chain and fork evidence**: keep both branches, quarantine, no silent merge.
6. **Clock**: hybrid logical clock with the 24-hour drift bound, the `clock_suspect` flag and the monotonic rule.
7. **Replay**: deterministic order and a state hash over the ordered ids. Property tests for shuffled and duplicated delivery (S06, S07).
8. **Vectors** V001 to V020 in `conformance/vectors/`. Then write a short second implementation of the encoder and hash in another language (Python or JavaScript, standard library or one small package) that reproduces them. If it cannot, the spec or the encoder has a hidden quirk: fix the spec.
9. **Simulator**: in `kibiina-sim`, a `World` of simulated devices over a `Net` that applies the `FaultPlan`, using `MemoryStore`. Make S01 to S04, S06 to S08, S10, S11, S13, S37 to S39, S47 and S57 real. Everything runs from one seed.
10. **Measure** entry overhead against the budget in spec 03 and record the numbers in `docs/measurements.md` with the date. If S47 fails, change the format now and update the spec and vectors.

Update `docs/THREAT_MODEL.md` and `docs/GAPS.md` as you learn. Update the
status table in `docs/BUILD_PLAN.md`.

**Checkpoint C:** `./scripts/check.sh` green, quick set passing, vectors
reproduced by the second implementation. Summarise for the maintainer:

- what works, in plain words
- the measured bytes per entry
- every gap you logged
- which questions in `docs/OPEN_QUESTIONS.md` you answered by default and which need the maintainer now (expect Q1, Q2, Q3 and Q5)

## Out of scope for this session

Membership and roles (M2), persistence, folder sync, the CLI (M3), recovery
(M4), the browser build (M5). If you finish early, improve the tests and the
docs. Do not start M2.

## If you get stuck

Do not guess on cryptography or on anything that could lose a user's data. Write
what you know in `docs/GAPS.md` and ask the maintainer.
