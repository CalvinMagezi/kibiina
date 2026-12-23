# Handover: picking this up in a cloud session

Written 2026-12-01 by the planning chat, for the next coding session. Read
`CLAUDE.md` first, then this file, then the brief for your milestone. This file
says where things stand, what a cloud session can and cannot do, and what is
waiting on the maintainer. `docs/NEXT.md` is newer (2026-12-23) and wins where
the two differ.

## Where things stand

- **Decided:** the name (ADR-0001), no consensus or token (ADR-0002), adopt
  before build (ADR-0003, now a two-way spike), opaque payloads (ADR-0004),
  pull-first transport (ADR-0005), internal first with kill criteria (ADR-0007),
  the log is truth and SQLite is a disposable view (ADR-0008), Rust core with a
  second reader later (ADR-0009), any owned device can be a blind store (ADR-0010).
- **Written since:** ADR-0006 (crypto crates), ADR-0011 (open source), ADR-0012 (membership by seq). ADR-0003
  is decided for M1 by default because the spike was not run (G-015).
- **Built and tested:** M1 to M4 and the browser build of M5: the log core, membership by seq, sealed segments, folder sync, SQLite, bundles, join codes, recovery by eight words with a restore test, health, removal, checkpoints, photos of records, restore turns and replacing lost words (ADR-0017). The crates are listed in `CLAUDE.md`. The browser scenarios pass in desktop Chromium (`./scripts/web-test.sh`).
- **Since then:** the hub (ADR-0021, ADR-0023), kept files, app delivery and post-quantum key delivery (ADR-0019). The command line ran on two Macs and a Galaxy Note 10. The gap log was checked against the code on 2026-12-23; what is left is summed up in `docs/NEXT.md`.
- **Not built or not tried:** Safari and the iPad, the Galaxy A32, the farm's chosen store, the dogfood week, S53. The list in order is `docs/NEXT.md`.
- **Plan:** `docs/BUILD_PLAN.md`. Critical path M0, M1, M2, M3, M5, then the farm
  pilot. M4 (tested restore) must land before anyone is told their data is safe.
- **The picture:** `docs/map/implementation-map.html` is a single page with the
  layers, crates, entry journey, farm and estate layouts, removal, recovery and
  build path. Open it in a browser. It was published as a private artifact too.

## Installing on lab devices

`docs/INSTALL.md` covers getting the command onto a laptop, a Mac or an Android
phone, the one-minute `kibiina-device-check`, and the three levels of tests.
A tag makes a draft release (`docs/RELEASING.md`). A cloud session cannot run
any of it on a real device: prepare, then stop and say so (G-068).

## Your first session

Start from `docs/NEXT.md`, the current checklist.

M1 to M4 are built and M5's browser build runs in Chromium (see `docs/BUILD_PLAN.md`). Photos of records work (ADR-0016). The rest of
`docs/briefs/BRIEF-03-browser-and-the-farm-pilot.md` is next: the chosen store's adapter, and the
scenarios on a real iPad with real camera photographs (G-043, G-046). What waits on the maintainers, with the commands ready in `docs/LAB.md`: the
dogfood week, S53 (the card tested by someone who was not at setup), and Lab 0 on
the real devices (the Argon2 cost on the oldest phone, G-036). G-030 and G-034 (the recovery member could be forked, and could not be replaced) are fixed by ADR-0017.
Read ADR-0012 to ADR-0014 first. The leftovers of BRIEF-01 are: the real spike and the iPad WebAssembly run
(G-015), `cargo audit` and `cargo deny` in CI (G-020), and Part 2, which is a
maintainer job.

Original brief: `docs/briefs/BRIEF-01-foundations-and-log-core.md`.

1. **Part 1, confirm the scaffold.** Run `./scripts/check.sh`. It must be green on
   a fresh clone. Fix anything that differs.
2. **Part 3, the spike.** One scenario, two ways (p2panda and our minimal log),
   iroh as the road and OpenDAL as the store driver in both, Evolu as a reference
   look. Keep it in `spike/` outside the workspace, record the numbers in
   ADR-0003, and write ADR-0006. Stop at the checkpoint and summarise for the maintainer.
3. **Part 4, M1, the log core.** Only after the maintainer has seen the spike numbers and
   chosen.

**Skip Part 2.** The 14-day canary needs the maintainers' own iPad, phone and laptop and a
host the maintainers deploy to. A cloud session cannot do it. Do not pretend to. Leave the
checkbox alone.

## What a cloud session cannot do

- Reach the maintainers' devices, their Drive or the farm. Anything in `docs/LAB.md` that
  needs a real iPad, Android phone or an always-on laptop is the maintainers' to run. Prepare
  the tooling and the exact steps, then stop and say so.
- Test in Safari or on an iPad. `apps/hosting-probe` can be checked for syntax and
  logic only.
- Hold any secret. There are none in this repository and none should be added
  (rule 5 in `CLAUDE.md`). Test keys are throwaway and labelled.

The laptop disk rule in `CLAUDE.md` applies on a maintainer's laptop. In a cloud session the
check still runs, but the container has room.

## Waiting on the maintainer

These have defaults in `docs/OPEN_QUESTIONS.md`. Take the default, say so, record
it in `docs/GAPS.md` or the question table, and carry on. Do not wait.

- Estate layout, Q22 to Q26. The layout in `docs/ESTATE.md` is an assumption.
- Farm questions Q5, Q6, Q15, Q16, Q17.
- Q2, recovery words: eight by default. the bookkeeping app asked for six, which is 66 bits.
- Q21: do users see "a kibiina" or "a circle". Until answered, the code keeps
  "circle" for the concept.
- A Luganda speaker and a Runyoro speaker saying the name sounds natural.

## Changes proposed but not yet agreed

These came out of the planning chat's review of the plan. Raise them with the maintainer
at the first checkpoint. Do not apply them without the maintainers' yes.

1. Run the core as WebAssembly in `apps/hosting-probe` on the real iPad at the M1
   gate, so the biggest unknown comes first.
2. Hold `kibiina-iroh` and `kibiina-kotlin` until the farm circle has run for a while
   and Lab 0 says what the estate needs.
3. Add a lost-iPad drill to the M5 gate, run by someone who did not build it.
4. Decide the recovery word count in M0, not M4.
5. Write three stop numbers at the top of BRIEF-01: replay time on the cheapest
   phone, bytes per entry against the 256-byte budget, and the WebAssembly size.

## How to work here

- One branch per task, small commits, a pull request for each. The gates run in CI
  (`.github/workflows/check.yml`) and must pass.
- Stop at each checkpoint in the brief and summarise in plain words for the maintainer.
- Every surprise gets a file in `docs/gaps/` before it is fixed (`docs/GAPS.md`).
- The two questions to ask of every choice: what problem does this solve for the
  farm, and does the same design still hold on the estate? Say who it helps and
  what it costs the people this is for.

## A prompt to start the session

> Read `CLAUDE.md` and `docs/HANDOVER.md`, then do BRIEF-01 Part 1 and Part 3.
> Skip Part 2. Work on a branch, open a pull request when the gates are green, and
> stop at Checkpoint B with the spike numbers and your recommendation.
