# Session brief 4: the lab circle, a project hosted inside a circle

Status: proposed, waiting for the maintainer's yes. Written 2026-12-05 against
`main` at commit 6b6724d. Nothing here is decided. Two small pieces were built
the same day because the brief itself asked for them and they carry no
decision: the hub question in phase A was answered (G-058), and the folder
keeper that phase B says may be the first piece of work (`kibiina keep` and
`kibiina fetch`, G-057). See "Built so far" at the end. Where it disagrees with an
ADR, the ADR wins until a new ADR says otherwise.

For: the maintainers, and the coding sessions after BRIEF-03. Read `CLAUDE.md`,
`docs/HANDOVER.md`, `docs/NEXT.md`, `docs/CONSUMERS.md` (consumer 0),
`docs/LAB.md`, `docs/ESTATE.md` and ADR-0002, ADR-0004, ADR-0007, ADR-0010 first.

## The idea in one paragraph

Consumer 0 in `docs/CONSUMERS.md` is the maintainers' own devices keeping a
notes folder in a circle. This brief grows that into a harder, more honest test:
one real project, with its whole code history, its releases and its running
front end, kept and served by one circle on devices we already own, with no
rented service in the path. If that works, every later estate app can be built,
versioned and shipped the same way. After that, small hardware devices (sensors
first) join the same circle as writers.

## The two questions (from `CLAUDE.md`)

**What problem does this solve for a person with little money and a poor
connection?** Indirectly. Today an app's source, history and releases sit on
rented services whose free terms can change (`docs/HOSTING.md`), and those
services need a good connection to use at all. A circle that holds the history
and ships the release works offline, costs nothing monthly and cannot be
switched off by someone else. The people helped are the staff and families who
use estate apps, through apps that keep working.

**How much value, at what scale?** Every app on the estate, for as long as the
estate runs. It is also the heaviest honest consumer we can build ourselves:
large files, many entries, an always-on hub, signed releases and automated
members. If the layer survives this, it will survive a farm ledger.

**What it costs, and the limit on it.** This is a second job for the team if we
let it be. So: the farm pilot stays first (ADR-0007, point 7). The iPad run
(G-043), S53 and the store choice (Q3) are not delayed by anything here. At
most two efforts are active at once: the farm pilot and this. The kill rule of
ADR-0007 applies: if keeping this alive takes more than a day a week, cut it.

## Where it lives

- The code app (commits, branches, releases) is an app, so it lives in its own repository (hard rule 9 in `CLAUDE.md`). Working name only: `<code-app-repo>`.
- This repository gets only what belongs to the layer: this brief, gaps, open questions, and any ADR or spec change a real finding forces.
- Nothing instance-specific goes in either repository (hard rule 5). Devices are labelled as in `docs/LAB.md`.

## What `main` gives us today

Checked by reading the files at 6b6724d. Nothing below was run for this brief.

| Need | State on `main` | Where |
|------|-----------------|-------|
| Log, membership, roles, recovery | built and tested | BUILD_PLAN M1 to M4 |
| Folder sync, bundles, join by code, `status`, `restore-test` | built, dogfood week not done | BUILD_PLAN M3, LAB Lab 1 |
| A hub that is always on | ESTATE.md said the hub is a CLI mode from M3. NEXT.md lists it as research (Q23, G-013). Checked: the CLI had only a one-shot `sync` through a shared folder (G-058). Now `sync --every <seconds>` is the hub loop. Serving the network itself is not built | ESTATE, NEXT |
| Blobs for large content | built: 64 KiB chunks, up to 32 MiB each, same bytes stored once, resumable, no deletion, a per-device budget set by the app (default 256 MB) | spec 07, G-045, G-047 |
| Entry size | payload up to 1 MiB on the wire, `kind` up to 64 bytes, about 244 bytes of overhead | spec 03 |
| Who may write what | roles admin, writer and contributor, a contributor limited to listed kinds | spec 02 |
| One writer per log, no merging by the protocol | decided | ADR-0002 |
| The protocol never reads payloads | decided | ADR-0004 |
| Signed releases for the browser build | built, detects and warns, cannot veto | G-038 |
| Opening a large circle | replays every entry: 4.2 s per 20,000 on a laptop, about 17 s on a cheap phone | G-027, G-037 |
| Any run on Safari, an iPad or a real phone | not done | G-043 |
| A road between devices other than a shared folder or the HTTP reference store | not built | G-013 |

## What a code circle needs that is not there

These are recorded in `docs/GAPS.md` (G-054 to G-056) and in
`docs/OPEN_QUESTIONS.md` (Q27 to Q30). They are findings, not tasks for this repository.

1. **Storage rules for code.** A blob is at most 32 MiB and nothing is ever deleted. A repository's history will grow forever unless the app decides what it keeps. The app stores source and documents, never build output or downloaded dependencies, and records a growth number per commit.
2. **A page served from a hub is not a secure context.** `docs/LAB.md` (L0-3) already notes that a plain local address cannot run the probe. A browser front end served from the hub on the local network will not get a service worker or the crypto it needs. Options to measure, not choose: a native shell (`docs/ESTATE.md` already expects one), a certificate that the devices trust, or the app running from the device's own storage.
3. **Releases cannot be vetoed in the browser.** G-038. A rule that says "a release needs two signatures" can be checked by the app and by the native shell. In the browser it can only warn.
4. **Automated members need keys.** A member is a device with a key. A cloud coding session cannot hold a secret (`docs/HANDOVER.md`). Agents that write to the circle have to run on a device we own, and the builder and the verifier must not share a key or a machine.

## The plan

Each phase has an exit test. A phase is done when its test passes, not when its
tasks are ticked.

### Phase A: measure the devices (no new code, starts today)

Run Lab 0 from `docs/LAB.md` on the devices we already own, in this order:
L0-1 inventory, L0-4 the old laptop's heartbeat for 14 days, L0-5 a phone's
heartbeat, L0-3 Wi-Fi with no internet, L0-6 which roads keep a file intact.
The question of what hub mode the CLI has is answered in G-058.

Exit: the results log in `docs/LAB.md` is filled in, and the hub passes under 2
percent downtime or the failure is explained. If the old laptop cannot be a hub,
say so before building anything on it.

### Phase B: the first circle on our own devices

Lab 1 dogfood from `docs/LAB.md`, with one real project's working folder as the
content. Roles: the main laptop is the keeper, the old laptop at home is the
hub, one Android phone is a station. Use the experiments L1-1 to L1-5 and the
weekly checks.

If the CLI cannot keep a folder of files with their bytes (CONSUMERS.md says one
entry per file change with the bytes in blobs), that is the first small piece of
work, and it belongs here. It could not, so `kibiina keep` and `kibiina fetch`
were built (G-057).

Exit: the dogfood week passes, a restore test gives an equal state hash on a
wiped laptop, and every surprise is in `docs/GAPS.md`.

### Phase C: the code app, in its own repository

The smallest thing that holds history:

- A commit is one entry of kind `code.commit`. Its payload names the parent commits, a message, and a reference to a manifest. The manifest is a blob listing each file's path and content hash. File bytes are blobs. The protocol reads none of it (ADR-0004).
- A branch head is the newest commit entry from a device, so no device ever races another for a branch. Bringing two heads together is an explicit merge commit with two parents. This follows from one writer per log (ADR-0002).
- Commands: snapshot, log, show, checkout, branch, merge, and an importer that reads history from an existing Git repository.
- Storage rules from the section above, with the growth number reported per commit.

Exit tests:

1. Random operations on two devices match a simple in-memory model, over many seeds.
2. Kill the process during a commit 50 times: no half commit, the next start recovers (as L1-3).
3. The app's own repository lives in the circle, and a second device builds it from the circle alone. That is the self-hosting test.
4. Restore from the eight words on a wiped laptop gives the same tree hash.
5. Replay time on the cheapest phone stays under a minute for the project's real history (G-037).

### Phase D: host the first application

Pick one small app (Q27). Its source and history are in the code circle. A
release is an entry that carries a manifest of file hashes and a signature
(the same idea as the browser build's signed release, ADR-0015). The front end
is served from the hub. The app's data lives in its own, separate circle.

Exit: a release made on the laptop reaches a phone and opens with no internet
and no outside host. If the secure context question (item 2 above) is not
answered, this phase stops at "the release arrives" and says so.

### Phase E: the factory, with automated members

Coding agents become members with limited kinds. A builder may write `code.*`.
A verifier may write `verify.*`. A release counts only when the app finds
a proposal from one member and a verdict from a different member with a different
role. The protocol enforces who may write which kind (spec 02). The app enforces
the two-member rule. The verifier's key lives where the builder cannot reach it
(Q29).

Exit: a change goes from spec to build to verify to release, with entries from
two different members. A release with only one, or with both from the same member,
is refused by the app. In the browser the same case only warns (G-038), and the
brief says so.

### Phase F: hardware joins the circle (research first, ADR-0007)

This is a list of questions to answer with measurements, in order. Nothing is
built or bought until the first is answered and Q30 has an answer.

1. **How does a small device write?** Three shapes to compare: the device sends a reading to the hub and the hub writes it; the device signs its own reading and the hub seals and sends it on; the device is a full member. Measure whether a small microcontroller can build and sign an entry inside the size budget, how much code that takes and how much power it uses. Whether `kibiina-core` and the crypto crate build for such a chip has not been tried.
2. **What goes in the log?** `docs/ESTATE.md` already says facts go in the log and raw readings stay at the hub. Q24 gives the default of one reading an hour.
3. **First device.** A cheap two-probe soil moisture module, with three units for spread. Compare against oven drying of the same soil, watch drift for weeks, and write the firmware, the calibration sheet and the results in the code circle. Exit: 14 days of readings from three sensors reach the circle with their source recorded, and a restore test passes.
4. **Control.** Nothing in this brief moves a valve or a switch. The rule in `docs/ESTATE.md` holds: control never waits for sync.

## Stop numbers

| Number | Stop if |
|--------|---------|
| Hub downtime over 14 days | over 2 percent without an explanation |
| Replay of the project's history on the cheapest phone | over one minute |
| Growth per commit | the average is a surprise to the maintainer, or the store passes the device budget |
| Kill test | any corrupt segment or half commit |
| Team time | over a day a week once a second app uses the layer |

## Order of work against the rest of the plan

1. Farm pilot first: the iPad run, S53, the store choice (Q3).
2. Phase A can start today, because it needs no code.
3. Phase B is the dogfood week that M3 already owes.
4. Phase C starts only after B passes.
5. Phases D and E follow C. Phase F follows C and waits on Q30.

## Built so far

On 2026-12-05, in a cloud session, which cannot run Lab 0 or touch our devices
(`docs/HANDOVER.md`). Nothing below replaces a measurement.

- `kibiina keep <folder> [--prune]` saves each new or changed file as a `keep.file` entry with its bytes as sealed blobs. `kibiina fetch <folder>` writes the circle's files into a folder. `kibiina sync` now also sends the pieces. A file typed over locally and not yet kept is never overwritten, hidden names and links are never followed or written, and an entry cannot aim a file outside the folder. Tests: `crates/kibiina-node/tests/keep.rs`.
- `kibiina sync --every <seconds>` is the hub loop. A failed round is reported and the loop goes on.
- `sh scripts/lab/dogfood-smoke.sh` runs the whole path on one device in under a minute. Run it first on each device in the lab.
- Open for the maintainer: the yes to this brief, Phase A on real devices, and the post-quantum decision (G-059, Q31) before phase D signs releases.
- `kibiina hub` serves a folder of sealed files over HTTP, and `kibiina link` points a device at it, so a phone with no shared folder can join a circle and sync (`docs/HUB.md`, ADR-0021, G-080 to G-087). It uses a proof per request, never sends the key, has quotas and limits, and resumes cut uploads and downloads. This closes the hub question of phase A in code. It does not close it in fact: the hub has not run on a phone or for 14 days (G-081). Phases C to F are still not approved.
- A design and a thin prototype of the delivery half of phase D exist in `docs/APP_DELIVERY.md` (ADR-0033 to ADR-0035, G-230 to G-249): a signed release, three roads, an installer, rollback and the app served from the device's own storage. The secure context question (item 2 above) is answered for devices that can run the command, and measured in Chromium. This does not approve phases C, E or F, and it has not run on a real phone.
