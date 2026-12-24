# CLAUDE.md

Instructions for AI coding sessions on this repository. Humans start with
`README.md`. This file is loaded into every session, so it stays short. Deeper
notes live beside the code they cover.

## What this is

Kibiina (Luganda for a group; the crates and the command are `kibiina`, while the word "circle" still names one group of devices in the specs and types, see ADR-0001 and Q21): an
open source library and a few tools that let a small group of devices keep
one encrypted history together, offline first, with no server we must run. It
exists to power apps: first a pilot dairy farm app, then a bookkeeping
assistant, a coffee business, a personal assistant app and the systems on a
rural estate (`docs/ESTATE.md`). It is infrastructure, not a consumer app and
not a hosted product. We also build a small Kibiina app of our own (Android,
Windows, macOS) so a person can join a circle without a terminal (ADR-0050,
`docs/app/PLAN.md`). Read `docs/adr/0007-internal-first.md` (who we build for first)
and `docs/adr/0011-open-source.md` (why the repository is open) before anything else.

Status: **M5 in progress: the browser build runs in desktop Chromium**. M4 recovery, health, removal and checkpoints work. The core encodes, seals, signs, ingests (all seven checks), judges membership and roles by seq (ADR-0012), replays and hashes state, with conformance vectors and an independent second reader. Two devices converge through a shared folder and a `.circle` file imports, and a blank device gets everything back from the words. The week of dogfood and the human cold-start run (S53) have not been done. The WebAssembly engine, the TypeScript library and the ledger testbed pass eighteen scenarios in Chromium. Photos of records work in Chromium (ADR-0016). Safari and the iPad and the farm's chosen store are not done.
The device lab (`docs/LAB.md`, Lab 0) can run today on devices we already own.

## Read in this order

0. `docs/HANDOVER.md` if you are picking this up fresh: state, what a cloud session cannot do, what waits on the maintainers. Then `docs/NEXT.md`, the ordered checklist.
1. `docs/PRODUCT.md` for the problem and the bar, and `docs/ESTATE.md` for what it will serve.
2. `docs/ARCHITECTURE.md` for the layers, and ADR-0007 to ADR-0010 for the founding decisions.
3. `docs/PRIOR_ART.md` for what we borrow and what we skip, then `spec/README.md` and the spec files you touch.
4. `docs/BUILD_PLAN.md` for your milestone, and the matching brief in `docs/briefs/`.
5. `docs/TEST_PLAN.md`, `docs/GAPS.md`, `docs/OPEN_QUESTIONS.md`.

## Working agreements

Write for the next contributor, who may be a stranger. Assume nothing about
one machine, one person's paths or any private service, so a fresh clone builds
and tests pass. Consumers still set the order of work (ADR-0007): no marketing
site, no registry name hunts, no extra language SDKs, no brand work (ADR-0011).

- **Gates before any pull request:** `./scripts/check.sh` must pass. It runs the personal-data scan, format check, clippy with warnings denied, all tests, doc tests and the docs lint.
- **Before you `git add` anything, run `./scripts/preflight.sh`.** It shows whether the scan would refuse what `git add -A` stages (a downloaded wheel, an archive, a photo, a database), checks your unpushed commits and the gap, question and ADR numbers. It matters most where the hooks do not load (a project thread, a second clone). A pushed branch cannot be cleaned: a stray binary means deleting the branch. Download tools and fixtures outside the repository, never `pip download` or `curl -O` inside it, and add files by name, not with `git add -A`. Take the next free number for a gap, question or ADR only after fetching `origin/main`, and use the range your brief gives you: `scripts/lint-ids.py` fails the second branch to land.
- **Install the hook once per clone:** `./scripts/install-hooks.sh`. It checks commits, commit messages and pushes for personal data and secrets, and formats staged Rust files. A push to this public repository is publication: never skip a hook. Cloud sessions install the hooks from `.claude/settings.json`. Do not commit photos, databases, logs, bundles or any other binary file. The one exception is page media in `site/media/`, listed by hash in `site/media/SHA256SUMS` (ADR-0020). Start cloud sessions on this repository alone: with several repositories, or inside a project thread, these hooks do not load. If a scan fails on a pushed branch, delete the branch, open no pull request and tell the maintainer.
- **Disk space.** The developer's laptop fills up. Run `./scripts/disk-check.sh` before any build. Stop if free space is under 20 GB. Prefer `cargo check` and `cargo nextest run -p <crate>` over full builds. Keep any spike's build output out of the workspace and delete it when done. Large toolchains (Android SDK and NDK, emulators, GUI libraries) are fine in CI and throwaway cloud machines for app work. Ask before installing them on a person's machine.
- **One branch per task, small commits.** Do not commit or push unless asked. If asked, end commit messages with the attribution lines the session supplies.
- **Specs and code agree.** Change the spec and add an ADR in the same change when the code must differ. Never let them drift.
- **Every surprise goes to the gaps log the same session, before it is fixed:** a new file `docs/gaps/G-NNN.md` (`docs/GAPS.md` says how).
- **Stop at each checkpoint in your brief** and summarise for the developer before going on. When you must choose and cannot ask, take the default in `docs/OPEN_QUESTIONS.md`, say so, and record it.

## Hard rules

1. **No invented cryptography.** Use audited implementations of standard constructions only. Choices are recorded in ADR-0006. Never write a cipher, a hash or a signature scheme.
2. **No consensus, tokens or blockchain.** See ADR-0002.
3. **`kibiina-core` does no I/O, reads no clock and draws no randomness.** All of that comes in through traits. Do not add a dependency to it without an ADR.
4. **The protocol never parses payloads.** See ADR-0004.
5. **Nothing instance-specific in the repo.** No real hostnames, tokens, chat ids, store credentials, personal names, family or business names, home paths or device names in code, docs, tests or fixtures. Use placeholders (`example.com`, `<owner>/<repo>`, `farm iPad`, "the owner"). `scripts/personal-data-scan.sh` enforces the generic shapes in CI. Names live only in a private denylist (`PERSONAL_DENYLIST`), never in a file here. Test keys are throwaway and labelled.
6. **No unsafe code in our crates.** The workspace forbids it.
7. **No file over 1,500 lines of production code.** Split by concern.
8. **Tests that need external state** (a real browser, a cloud store, a device) are marked `#[ignore = "reason"]` with the opt-in command in the reason.
9. **No consumer product work here.** `apps/` holds the Kibiina app, which manages circles (ADR-0050), and the hosting probe. `examples/ledger-pwa` is a testbed and `site/` the one explainer page (ADR-0018). The farm app and the bookkeeping app live in their own repositories.
10. **Do not hand-deploy anything.** Hosting is a decision for the developer (`docs/HOSTING.md`).
11. **App builds never hold up the command.** `apps/desktop` is its own cargo workspace, app builds live in `.github/workflows/app.yml` and none is a required check, and `check.yml` never uses a macOS runner.
12. **Third party code needs a reason.** A new crate gets a line in `release/deps-allowed.txt` (`docs/app/DEPENDENCIES.md`). No service sees or carries our data. `scripts/lint-app.py` checks 11 and the list.

## Writing style

For docs, comments and any text a user may see: plain words, short sentences,
no em dashes (use commas, periods, colons or brackets), no "in today's
landscape" openers, no "in conclusion" closers, and none of the stock words
the docs lint rejects. Write like a person. User-facing text is written for a
farmer's relative on a cheap phone, not for engineers.

## Where things live

| Path | What |
|------|------|
| `spec/` | The protocol. Normative |
| `conformance/` | Test vectors, byte exact, and `check_vectors.py`, the second reader |
| `crates/kibiina-core` | Types, codec, seal, ingest log, membership, clock, replay. Pure, no dependencies |
| `crates/kibiina-crypto` | The only crate with crypto dependencies (ADR-0006) |
| `crates/kibiina-store` | The `Store` trait, an in-memory store and the SQLite store |
| `crates/kibiina-sync` | Blind stores, sealed segments, the folder road (push and pull) |
| `crates/kibiina-net` | The hub (a blind store served over HTTP, `docs/HUB.md`), its client and finding a hub that moved (ADR-0052). `std` plus the Noise channel of ADR-0023 and `if-addrs`, no TLS (ADR-0021) |
| `crates/kibiina-node` | What one device does: keys, profile, invites, bundles, sync. The CLI is a thin layer over it |
| `crates/kibiina-qr` | Draws a QR code, for pairing and the keeper link (ADR-0053). No dependencies |
| `crates/kibiina-testkit` | Shared test helpers with throwaway keys |
| `crates/kibiina-backup` | The recovery phrase (word list, encoding) and the health rules |
| `crates/kibiina-sim` | Deterministic simulator and scenario list read from the test plan |
| `crates/kibiina-cli` | The `kibiina` command |
| `crates/kibiina-engine` | The app's engine contract (`docs/app/ENGINE_CONTRACT.md`), a fake engine, later the engine (ADR-0050) |
| `crates/kibiina-wasm` | The device logic as WebAssembly for the browser (ADR-0015) |
| `crates/kibiina-release` | Signed app releases, publisher keys and the rules to run one. Pure (ADR-0033, ADR-0044) |
| `crates/kibiina-guard` | The browser guard: those rules in a small WebAssembly module for the service worker (ADR-0061) |
| `packages/kibiina-web` | The TypeScript library: IndexedDB, the writer lock, the HTTP store adapter |
| `examples/ledger-pwa` | The browser testbed and its scenarios. `./scripts/web-test.sh` runs them |
| `tools/` | A reference blind store over HTTP and a static file server, for tests |
| `apps/hosting-probe` | Static page that tests hosts and devices |
| `apps/android`, `apps/desktop`, `apps/strings`, `apps/design` | The Kibiina app, its words and screen specs (`docs/app/`) |
| `site/` | The one explainer page (ADR-0018). One file, a size budget, no outside requests. `node site/check.mjs` |
| `docs/` | Product, plan, tests, threats, consumers, hosting, lab |
| `docs/briefs/` | One brief per build session |
| `scripts/` | `check.sh`, `disk-check.sh`, `lint-docs.py`, `build-web.sh`, `web-test.sh`, and the install road: `setup-dev.sh`, `package.sh`, `install.sh`, `device-smoke.sh`, `packaging-test.sh` (`docs/INSTALL.md`, `docs/RELEASING.md`) |

## Development

```sh
./scripts/disk-check.sh                 # first, always
cargo check
cargo test -p kibiina-core               # fast loop for one crate
./scripts/check.sh                      # before any PR
```

## Product manager hat

Before building anything, answer two questions in the PR text or the brief
notes: what problem does this solve for a person who has little money and a
poor connection, and how much value does it deliver at the scale we are aiming
at? Push back when a task is protocol elegance with no user, when it is built
for outsiders, or when a feature adds minutes, bytes or things to remember for
the people this is for. If no estate or farm app needs it this quarter, write
it down and wait.
