# Session brief 2: circle membership, persistence, folder sync, recovery (M2 to M4)

For: the coding session after BRIEF-01 is done. Read `docs/BUILD_PLAN.md` M2, M3
and M4 and `spec/02`, `spec/04`, `spec/05`, `spec/06` first. Same ground rules as
brief 1: disk check before builds, no commits unless asked, no invented
cryptography, stop at checkpoints, log every surprise in `docs/GAPS.md`.

This brief is longer than one sitting. Split it where the checkpoints fall.

## Part 1: M2, circle and membership

1. Write the membership state machine as a pure function: control entries in, member table out, with every rule in `spec/02`. Put it behind a clear API in `kibiina-core`.
2. Genesis, `member.add`, `member.remove` with a pin, `member.pin`, `role.change`, `epoch.rotate`, and `store.config` as opaque sealed data.
3. Sealing epoch keys to members (sealed box through the crypto crate). Pending entries held until a key arrives (S14).
4. Concurrency rules: removal beats add, the no-admin-left check, deterministic replay of control entries.
5. Contributor kind filters.
6. Sim scenarios S14 to S23 under the full fault mix, 50 seeds each.
7. Hunt for ways to cheat: write tests for a removed device that backdates `control_head`, one that replays an old add, one that forks its own log to hide entries.

**Checkpoint D:** S14 to S23 green. Tell the maintainer which rules were hard to get
right and whether the three-admin limit felt wrong in practice.

## Part 2: M3, persistence, folder sync, bundles, CLI

1. SQLite store behind the `Store` trait. Appends are atomic and crash-safe. Prefer a well-known crate and say what it costs in build time and disk.
2. Segments: encode, decode, envelope (spec 05), size budget. Check the 140-byte budget with real numbers.
3. The sync conversation over a folder road with `DirBlindStore`: heads, wants, control first, resumable.
4. `.circle` bundle export and import.
5. CLI: `init`, `invite`, `join`, `sync`, `export`, `import`. Invites are text a person can read aloud or paste. Use plain words in all output.
6. Fuzz every parser (S56).
7. Sim scenarios S05, S09, S12, S31 to S36, S45, S54.

**Checkpoint E:** two laptops converge through a synced folder; a bundle sent by
chat imports. Then hand the maintainer the dogfood protocol (`docs/LAB.md`) and ask them
to run it for a week. While they do, move to M4.

## Part 3: M4, recovery and health

1. Recovery phrase: choose the word list (record the source and licence), apply the decision from Q2, document the entropy.
2. Argon2id parameters: measure time on the oldest device in the lab and pick the strongest setting that finishes in under a few seconds there. Record the numbers.
3. The recovery member at genesis, the recovery pointer in the store, restore onto a blank device (spec 06, option A).
4. `kibiina restore-test`, the recorded result, and `kibiina status` using `kibiina-backup::evaluate`.
5. The recovery card as plain text and a print-ready page. Write it so someone who was not there can follow it.
6. `kibiina checkpoint` and the proof (spec 08).
7. Sim scenarios S24 to S29. Prepare S53 for a human run.

**Checkpoint F:** S24 to S29 green. Run S53 with the maintainer or a relative who was
not at setup. Record the minutes and every question they asked. Fix the card,
not the person.

## What to tell the maintainer at the end

- Is the restore promise now true? Prove it with a restore test run in front of them.
- Which of G-001 to G-010 changed status, and what new gaps appeared.
- The disk cost of the build and of a circle with 20,000 entries.
- Whether the dogfood week found anything the simulator did not. That is the number that tells us whether the simulator is good enough.
