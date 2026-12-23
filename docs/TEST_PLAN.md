# Test plan

This plan exists to find gaps, not to prove the design is good. A scenario
that passes teaches little. A scenario that surprises us is the point.

## Levels

| Level | What it is | Where it runs |
|-------|------------|---------------|
| unit | One function, one rule. Includes property tests (random inputs, fixed laws) | every commit |
| vector | Fixed inputs and expected bytes in `conformance/vectors`. Any second implementation must match them | every commit |
| sim | Many simulated devices in `kibiina-sim`, one seed, injected faults, replayable | every commit for the quick set, weekly for the soak |
| browser | The example PWA on real iOS Safari, Android Chrome, desktop | by hand, with the hosting probe first |
| lab | Real devices in the maintainers' hands, over days (see `docs/LAB.md`) | calendar time, no shortcut |
| human | A real person, no coaching, a stopwatch | when the app is usable by someone outside the team |

## Rules

1. Every sim failure prints its seed. Re-running with that seed reproduces it exactly.
2. Every scenario passes with a clean network first, then with each fault alone, then with faults combined.
3. A surprise (anything the spec did not predict) is written to a new file in `docs/gaps/` in the same session, before the code is fixed. Fixing first loses the finding.
4. A scenario is never deleted. If it stops making sense, mark it `retired` in the table and say why.
5. Do not tune a scenario until it passes. If the expected result was wrong, change the spec and say so in the log.

## What every scenario records

Pass or fail, the seed, wall time, bytes sent, bytes stored per device, peak
memory where measurable, and the final state hash of every device. Two devices
that hold the same entries must report the same state hash.

## Scenarios

Milestone is the first milestone at which the scenario can run. Scenarios
marked for later milestones are listed now so the design is judged against them.

| ID | Scenario | How | Must hold | Level | Milestone |
|----|----------|-----|-----------|-------|-----------|
| S01 | Two devices, one writer | A writes 100 entries, B syncs from A | B holds the same entries and state hash as A | sim | M1 |
| S02 | Three devices, all write | Each writes 50, then full mesh sync | All three hold 150 entries, equal hash | sim | M1 |
| S03 | A week offline, then meet | A and B write independently for a simulated week, then sync | Union of both, deterministic order, nothing lost or duplicated | sim | M1 |
| S04 | Chain topology | A meets B, B meets C, A never meets C | C receives A's entries through B | sim | M1 |
| S05 | Late joiner, large history | New device joins a circle holding 100k entries | Catches up; record time and bytes; resumable if interrupted | sim | M3 |
| S06 | Arrival order does not matter | Same entry set delivered in 100 shuffled orders | Identical final state every time | sim | M1 |
| S07 | Duplicate delivery | Every entry delivered 1 to 5 times | Same state as clean delivery | sim | M1 |
| S08 | Out of order within one log | Entry 5 arrives before 1 to 4 | Never stored with a gap; applied when the gap fills, or refused and re-requested | sim | M1 |
| S09 | Truncated segment | A segment is cut mid-entry | A segment is sealed whole, so the cut one is dropped entirely and fetched again later; whole segments before it are kept; no panic | sim | M3 |
| S10 | Bit flip in ciphertext | Flip one bit in one entry | That entry is rejected and reported once; the rest sync | sim | M1 |
| S11 | Bit flip in header | Flip a bit in author, seq or prev | Rejected by the id or signature check | sim | M1 |
| S12 | Replay of an old segment | Serve a stale valid segment again | No state change, no duplicate entries | sim | M3 |
| S13 | Entry from another circle | Valid entry from a different circle, same author key | Rejected because circle id is bound into the header and the encryption | sim | M1 |
| S14 | Right circle, key not yet held | Entry sealed under an epoch key this device lacks | Kept as pending, not dropped; applied when the key arrives | sim | M2 |
| S15 | Add a member | Admin adds a device | New device can read history from all epochs it is given | sim | M2 |
| S16 | Remove a member | Admin removes a device and rotates the epoch | Removed device cannot read entries from the new epoch | sim | M2 |
| S17 | Removed device keeps writing | It writes under the old epoch after removal | Entries beyond the pinned last seq are rejected everywhere | sim | M2 |
| S18 | Removed device backdates | It claims an old control head to look valid | Rejected by the pin recorded at removal | sim | M2 |
| S19 | Two admins remove each other at once | Concurrent removals | Deterministic result on every replica, and at least one admin remains | sim | M2 |
| S20 | Remove the last admin | Admin tries to remove the only admin | Refused | unit | M2 |
| S21 | Contributor kinds | Contributor writes an allowed kind and a disallowed kind | Allowed accepted, disallowed rejected on every replica | sim | M2 |
| S22 | Reader writes | A reader signs a data entry | Rejected on every replica | sim | M2 |
| S23 | Role change in flight | Role changes while the device is offline and writing | Entries written under the old role stay valid; later ones follow the new role | sim | M2 |
| S24 | Restore from words | Blank device, words, blind store | State hash equals the live replica | sim | M4 |
| S25 | Restore with a wrong word | One word is wrong | Fails cleanly, reveals nothing, leaves no partial state | unit | M4 |
| S26 | Blind store lost newest segments | Delete the last day of segments, then restore | Restores to the older head, reports how far behind, peers fill the rest | sim | M4 |
| S27 | Cloned device key | A backup of a device key is restored while the original runs | Fork detected, the key is quarantined, nothing is silently merged | sim | M4 |
| S28 | Only one device survives | Lose all but one, restore the rest from it | Circle continues; health is red until copies exist again | sim | M4 |
| S29 | Restore test cadence | Run the restore test on a schedule | Result is recorded; health goes amber after 35 days and red after 90 | unit | M4 |
| S30 | Disk image restore | A laptop image is restored while the original still runs | Same as S27, through the real disk path | lab | M4 |
| S31 | Blind store down for 3 days | Store unreachable | Devices keep writing and reading locally; catch up after | sim | M3 |
| S32 | Blind store serves a stale listing | Rollback attack | Replicas with newer heads are not rolled back; the staleness is reported | sim | M3 |
| S33 | Blind store serves garbage | Valid names, random bytes | Ignored and reported, never trusted | sim | M3 |
| S34 | Blind store loses a segment | A segment disappears | Another replica re-uploads it with put-if-absent, or the missing range is reported | sim | M3 |
| S35 | Two uploaders, same name | Two devices upload the same range | First write wins; a mismatch is reported as fork evidence | sim | M3 |
| S36 | Store quota full mid-upload | Upload fails partway | Nothing half-written becomes visible; retry resumes | sim | M3 |
| S37 | Clock one year ahead | One device runs a year fast | Entries accepted and flagged; other devices' clocks are not dragged forward past the drift bound | sim | M1 |
| S38 | Clock one year behind | One device runs a year slow | Order stays deterministic; a warning is raised | sim | M1 |
| S39 | Clock jumps backward | Clock steps back mid-session | A device's own entries never go backward in clock order | unit | M1 |
| S40 | Killed mid-write | Process dies between append and index update | After restart, no half entry exists and the chain is intact | browser | M5 |
| S41 | Storage eviction | Browser tab not opened for 8 days, installed and not installed | Loss is detected on next open and repaired from a replica; record which case loses data | lab | M5 |
| S42 | Storage nearly full | Quota almost used | The write fails loudly; nothing is lost silently | browser | M5 |
| S43 | Two tabs, one circle | Open the app twice | No fork: one writer at a time through a lock | browser | M5 |
| S44 | Offline from the first launch | Install, go to airplane mode, relaunch | The shell loads, writes queue, sync resumes when back online | browser | M5 |
| S45 | One year of farm history over a slow link | About 20k entries over a simulated 2G link | Completes, resumes after cuts, bytes stay within budget | sim | M3 |
| S46 | Fifty photos over a flaky link | Photos of paper records | Resumable, no duplicates, small versions arrive first | sim | M5 |
| S47 | Entry overhead | Measure 100-byte payloads | At most 256 bytes added standalone, at most 140 inside a segment | unit | M1 |
| S48 | Replay time on a modest phone | Rebuild state from 100k entries | Within the budget set after the first measurement | browser | M5 |
| S49 | A relative joins unaided | Plain-words invite on her own phone, stopwatch | Joined within 10 minutes; every stuck point is logged | human | M5 |
| S50 | Manager records a day offline | iPad offline all day, then Wi-Fi | the owner sees the entries within 15 minutes of the iPad reaching Wi-Fi | lab | M5 |
| S51 | Old records from a paper book | A relative adds 20 records from the missing years | Her name shows as author; the manager sees them; nothing she did can edit existing rows | human | M5 |
| S52 | Lost iPad | Admin removes the iPad, a new one joins | History intact; record the minutes it took and the steps | lab | M5 |
| S53 | Recovery card on a cold start | Someone who was not at setup restores with only the card | Restored within 30 minutes; every question they had is logged | human | M4 |
| S54 | Names reveal nothing | Inspect a blind store listing | No circle, person or kind can be read from names, sizes aside | unit | M3 |
| S55 | Metadata audit | Capture what a relay and a store see | It matches the table in `docs/THREAT_MODEL.md` exactly | lab | M5 |
| S56 | Parser fuzz | One million random inputs per parser, plus a short smoke run in CI (`docs/FUZZING.md`) | No panic, no hang, no unbounded memory | unit | M3 |
| S57 | Supply chain | `cargo audit`, `cargo deny`, no `unsafe` in our code | Clean, or each finding is explained in an ADR | unit | M1 |

## The quick set

These run on every commit and must stay under two minutes in total:
S01 to S04, S06 to S08, S10, S11, S13, S20, S22, S25, S29, S37, S39, S47.

## The soak

Weekly, a long sim: 8 simulated devices, 30 simulated days, every fault at a
low rate, 50 seeds. It writes a summary to `docs/soak/` and any failing seed to
`docs/GAPS.md`.

## Measurements to keep

A table in `docs/measurements.md`, one row per measurement per date: bytes per
entry, bytes per segment, entries per second ingested, time to sync 20k
entries on a slow link, wasm size, memory at 100k entries. Numbers without
dates are not useful.
