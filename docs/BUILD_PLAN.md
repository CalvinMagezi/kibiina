# Build plan

Milestones in order. Each has tasks, a gate and what it unlocks for the
consumers. A milestone is done when its gate passes, not when its tasks are
ticked. Sessions are sized to fit one working session each; briefs for the
first three are in `docs/briefs/`.

## Status

| Milestone | Name | State |
|-----------|------|-------|
| M0 | Foundations and spike | partly done: ADR-0006 written, SECURITY.md and CI done, personal-data guard added; spike and probe canary still open (G-015, Lab 0) |
| M1 | Log core | built except S57 and the iPad run of the core as WebAssembly: codec, seal and open, seven ingest checks, forks, clock, replay, state hash, vectors V001 to V020 with a second reader, S47 measured |
| M2 | Circle and membership | built: control payloads, membership rules by seq, pins for removal and role change, three-admin limit, no-last-admin, contributor kinds, sealed epoch keys, S14 to S23 and cheat tests, a 50-seed soak. G-021 (first key travels with the invite) closed by ADR-0013. G-022 (per-author cap) closed in ADR-0022 |
| M3 | Persistence, folder sync, blind store, bundles, CLI | built: SQLite store, segments with the dropped fields, push and pull over a folder, `.circle` bundles, join by request and invite codes, the `kibiina` command, parser fuzz, sync scenarios. Open: the week of dogfood, S31 to S36 on a real folder service, G-024 to G-028 |
| M4 | Recovery and health | built: eight words (BIP-39 list), Argon2id and HKDF (V024, reproduced by the Python reader), recovery pointer, restore onto a blank device, `restore-test` that writes nothing, `remove` with a key change, `status` with health, heartbeat, recovery card (text and print page), checkpoint and proof. S24 to S29 green. Open: S53 run by a human who was not at setup, G-030, G-034 |
| M5 | Browser build and the farm pilot slice | built and tested in desktop Chromium: WebAssembly engine, TypeScript library, IndexedDB with a journal, one-writer lock, HTTP blind-store adapter and reference server, the ledger testbed, offline shell, signed-release check. Photos of records built (ADR-0016). G-030 and G-034 are fixed (ADR-0017). Open: Safari and the iPad (G-043, G-046), the chosen host and store (Q3), the human scenarios S49 to S52, replay time (G-037) |
| M6 | Simulator soak and gap hunt | not started |
| M7 | First real consumers | not started |
| M8 | Hardening and the internal review | not started |
| Lab 0 | Device facts and roads, no protocol code (`docs/LAB.md`) | can start today |

## Critical path to the farm

The farm pilot needs M0, M1, M2, M3 and M5, with M4's restore test arriving
before anyone is told their data is safe. M6 runs in parallel from M3. The
bookkeeping app needs M4 (its requirement SA-3 is a tested restore).

```
M0 -> M1 -> M2 -> M3 -> M5 -> farm pilot
                   \-> M4 -/
                   \-> M6 (continuous)
```

Calendar time that cannot be compressed: the hosting probe runs for at least
14 days (storage eviction, S41), and the always-on laptop and spare phone
heartbeat tests run 7 to 14 days (Lab 0, `docs/LAB.md`). Start them first,
with devices we already own.

---

## M0 Foundations and spike

Goal: the project is safe to build on, and we know whether to build the log or
adopt one.

Tasks:

- [ ] Run `scripts/check.sh` and `scripts/disk-check.sh` on the laptop and fix anything that differs from the container run.
- [x] Add `SECURITY.md` with a contact route and a "do not use for anything you cannot lose" notice.
- [x] Add CI (format, clippy, tests, personal-data scan) that runs without secrets. The private denylist scan runs on pushes to main when the `PERSONAL_DENYLIST` secret is set.
- [ ] Deploy `apps/hosting-probe` to at least two candidate hosts (`docs/HOSTING.md`) and open it on an iPad, an Android phone and a laptop. Start the 14-day canary.
- [ ] Spike: build the same tiny scenario two ways in `spike/` (outside the workspace): p2panda and our minimal log, each with iroh as the road and OpenDAL as the store driver. Scenario: three writers, one offline for a "week", a blind store folder, a restore from nothing. Measure bytes per entry, lines of glue code, WebAssembly size and whether it runs in a browser at all.
- [ ] Write ADR-0003 with the decision and the numbers. Delete the spike's build output when done.
- [x] Choose the crypto crates (audited, small) and record the list and versions in ADR-0006.
- [x] Rename the folder and crates from `circle` to `kibiina` (ADR-0001), done when the GitHub repository was created. The only name check left is a Luganda and a Runyoro speaker saying it sounds natural.
- [ ] Reshape the spike as in `docs/PRIOR_ART.md`: p2panda against our minimal log, both using iroh as the road and OpenDAL as the store driver, Evolu as the fall-back reference. Measure SQLite for the browser on the oldest phone and the iPad (ADR-0003, ADR-0008, L0-7).
- [ ] Read the Keyhive notebook, the Subduction notes and the Willow Sideloading spec before freezing specs 02, 04 and 06.
- [ ] Run Lab 0 (`docs/LAB.md`) in parallel: inventory, probe, Wi-Fi with no internet, heartbeat on the old laptop and a spare phone, road fidelity.
- [ ] Answer or defer each question in `docs/OPEN_QUESTIONS.md` that is marked M0.

Gate: ADR-0003 and ADR-0006 exist; the probe has two days of canary data from
two devices; checks are green on the laptop.

Unlocks: nothing user-visible. Removes the largest risk.

## M1 Log core

Goal: entries can be made, sealed, signed, verified and merged, identically
everywhere, with the first conformance vectors.

Tasks:

- [x] Implement `Hasher`, `Signer`, `Verifier`, `Aead`, `Entropy` using the chosen crates, in a separate crate or feature so `kibiina-core` stays free of them (`kibiina-crypto`).
- [x] Deterministic CBOR encoding and strict decoding of the header and entry.
- [x] Seal and open (spec 03). Compute id. Sign. Verify.
- [x] The ingest checks in order, each with its own error and its own test.
- [x] Per-author chain with fork detection and evidence kept.
- [x] Hybrid logical clock with the drift bound and the flag.
- [x] Deterministic replay order and a state hash over (id, order) for comparison.
- [x] Vectors V001 to V020 in `conformance/vectors/` (see its README), including negative vectors. V010 moves to M3 with the segment format.
- [x] Property tests: any shuffle, any duplication, same state (S06, S07). 50 seeds in `kibiina-crypto/tests/ingest.rs`.
- [x] Sim scenarios S01 to S04, S06 to S08, S10, S11, S13, S37, S38 run in `kibiina-sim` (`tests/scenarios.rs`), S39 and S47 as unit tests, plus a 50-seed soak under the full fault mix. S57 (`cargo audit`, `cargo deny`) is not wired yet: CI step still to add.
- [x] Measure entry overhead; change the format now if S47 fails. It failed at 289, the format changed, now 244 (`docs/measurements.md`).

Gate: quick set green; vectors committed and reproduced by a second
implementation of the encoder (a 100-line script in another language is enough
to catch accidental dependence on our own quirks).

Unlocks: apps can write and replay history in memory.

## M2 Circle and membership

Goal: a circle with roles, add, remove and rotation that behaves under bad
timing.

Tasks:

- [x] Control entry kinds from spec 02 and the membership state machine (`kibiina-core::membership`).
- [x] Genesis, add, remove with pin, pin, role change, rotate.
- [x] Sealing keys to members (sealed box, `kibiina-crypto`) and holding pending entries until a key arrives. Opening keys on join is G-021.
- [x] Rules for concurrent control entries and the no-admin-left check (ADR-0012).
- [x] Contributor kind filters.
- [x] Sim scenarios S14 to S23: rule-level tests in `kibiina-crypto/tests/membership.rs`, and a 50-seed story under the full fault mix in `kibiina-sim/tests/membership_soak.rs`.
- [ ] Update `docs/THREAT_MODEL.md` with anything learned.

Gate: S14 to S23 pass under the full fault mix with 50 seeds.

Unlocks: a real farm circle model: manager, owner, relatives.

## M3 Persistence, folder sync, blind store, bundles, CLI

Goal: two real processes keep a circle in step through a shared folder, and a
file can carry a circle by hand.

Tasks:

- [x] SQLite store (native). Behind the `Store` trait. Atomic append, an uncommitted write is gone after reopening (`kibiina-store`).
- [x] Segment encode and decode with the dropped `prev` and the size budget (136 bytes against 140).
- [x] Sync over a folder road using `DirBlindStore`: pull (control first, resumable) and push (own log, fills holes).
- [x] `.circle` bundle export and import, verified by the same checks as a pull.
- [x] CLI: `init`, `request`, `invite`, `join`, `sync`, `add`, `list`, `members`, `export`, `import` working end to end, through real processes.
- [x] Parser fuzzing for entry, header, control payloads, segment, bundle, codes and names (S56): 100,000 inputs per parser in the gates, one million on request.
- [x] Sim scenarios S05, S09, S12, S31 to S36, S45, S54 (`kibiina-sync/tests/folder_sync.rs`).
- [ ] Dogfood: the maintainers' own devices keep a shared notes folder in a circle for a week. Log every surprise in `docs/GAPS.md`.

Gate: S05, S09, S12, S31 to S36, S45, S54, S56 green; two laptops converge
through a synced folder; a bundle moved by chat imports cleanly.

Unlocks: the first real, usable thing: private multi-device sync of a folder.

## M4 Recovery and health

Goal: the promise "you can get it back" is a command that passes.

Tasks:

- [x] Recovery phrase generation and encoding (BIP-39 English list, recorded with its licence; Q2 default applied).
- [x] Key derivation (Argon2id and HKDF with the labels in spec 01), vector V024.
- [x] Recovery member at genesis. Recovery pointer in the store.
- [x] Restore onto a blank device (option A in spec 06).
- [x] `kibiina restore-test` and the recorded result.
- [x] `kibiina status` with health from `kibiina-backup::evaluate`, places named on the device, a heartbeat for freshness.
- [x] Recovery card generator (text and print-ready page).
- [x] Checkpoint and proof (`kibiina checkpoint`, `proof`, `verify`).
- [x] Scenarios S24 to S29 (`kibiina-node/tests/recovery.rs`), S53 prepared for a human run (`docs/LAB.md`). S30 does not exist in the test plan.

Gate: S24 to S29 green; S53 run once by a person who was not at setup.

Unlocks: the bookkeeping app's backup requirement. Permission to tell people
their data is recoverable.

## M5 Browser build and the farm pilot slice

Goal: the farm manager's iPad and a relative's phone are in a circle with
the owner's laptop, through a free static page and a blind store.

Tasks:

- [x] Compile the core, the store trait and sync to WebAssembly (515 KB). TypeScript wrapper (`packages/kibiina-web`), about seventeen calls rather than seven (G-040).
- [x] IndexedDB store with a journal and strict durability; one-writer lock across windows (S43). OPFS not tried (G-041).
- [~] Blind store adapter: the HTTP stand-in and its reference server are built. The chosen store (Q3) is not known, so its adapter waits.
- [~] Join by code in plain words works in the testbed (a request code and an invite code to paste). A link or QR is not built.
- [x] `examples/ledger-pwa`: a tiny ledger that adds rows, shows who wrote them, shows health, lets someone in, takes a lost device out and restores from the words. The "road" a record arrived by is not shown yet.
- [~] Offline shell works in Chromium (S44). Install prompts and iPad Safari are not tested (G-043).
- [~] Release signing and the check before an update is offered are built. They detect and warn but cannot veto (G-038).
- [x] Blob adds with thumbnails and resumable chunks (spec 07, ADR-0016), for photographed record books. Built and tested in Chromium; iPad camera files untried (G-046).
- [~] S40, S42, S43, S44, S48 and S52 pass in Chromium (`./scripts/web-test.sh`) and are recorded in `docs/LAB.md`. S41, S46, S49 to S51, S55 and everything on a real iPad or phone are not run.

Gate: S49 to S52 each run once with a real person and logged; the 14-day
canary data from the probe is read and S41 is answered.

Unlocks: the farm pilot. Relatives with old records can contribute.

## M6 Simulator soak and gap hunt

Runs continuously from M3. Weekly soak (see TEST_PLAN). Each gap triaged
within a week. The aim is to find what the design did not predict, so keep
adding scenarios when reality surprises us.

Gate: four consecutive weekly soaks with no new high or blocker gaps.

## M7 First real consumers

- [ ] Farm ledger on the circle: events, provenance, corrections as new entries, import of the early-years workbook as drafts for review.
- [ ] Bookkeeping adapter: `hq-books` rows as entries through an adapter crate outside both cores.
- [ ] A second consumer in use by someone other than the author.
- [ ] Decide adoption by the assistant app (Q10) and, if yes, a vault adapter in folder mode.

Gate: two circles live, each with at least 3 copies in 2 places, each with a
restore test from within the last 35 days.

## M8 Hardening and the internal review

- [ ] A named internal security review of the crypto design and the key code, by someone on the team who did not write it, before any resident record goes in (Q13). Ask one outside reader too if it costs nothing.
- [ ] Reproducible builds and a hash of the WebAssembly bundle kept in our own records, so a device can check the page it was served.
- [ ] Plain-words guides for installing, joining and recovering, written for staff. Test them again with S49 and S53.
- [ ] The second reader and the yearly format drill (ADR-0009, L1-10).
- [ ] Tag a version for the team, labelled experimental, with the threat model linked from the top of the README.

Gate: review findings fixed or accepted in writing; the human scenarios pass
again on the final build.

---

## What each consumer gets, by milestone

| After | the pilot farm | Bookkeeping app | Coffee farm | Assistant app | the maintainers' devices |
|-------|--------------|-----------------|-------------|----|------------------|
| M1 | model events in memory | - | - | - | - |
| M2 | roles for manager, owner, relatives | roles for founder and staff | roles for family | - | - |
| M3 | folder sync between laptops | - | always-on replica prototype | vault folder prototype | **notes folder in a circle** |
| M4 | tested restore | **tested restore (SA-3)** | tested restore | tested restore | restore test monthly |
| M5 | **iPad and phones in the circle** | PWA or Android path decided | field app path decided | - | browser devices join |
| M7 | live pilot | pilot with founders | decision | decision | - |

## Definition of done for any task

1. Behaviour from the spec is implemented, or the spec is changed with an ADR.
2. Tests exist and fail without the change. Scenarios are updated if behaviour is new.
3. `scripts/check.sh` is green.
4. Anything surprising is in `docs/GAPS.md`.
5. The threat model is updated if what can be seen or done changed.
6. No real names, hosts, tokens or chat ids appear in code, docs, tests or fixtures.
