# What to work on next

Written 2026-12-05, after the browser build, photos of records, and the fixes
for G-030 and G-034 (ADR-0017), and brought up to date 2026-12-23 after the tech
debt night. Read `docs/HANDOVER.md` for the state of things
and `docs/GAPS.md` for the reasons. This file is the short list of what comes
next, in order, and who has to do each part.

The test for every item: does it help a farm family with a cheap phone and a
poor connection keep their records, and does it still hold when the estate
grows? If an item does neither this quarter, it waits.

## Where we are

- Core, crypto, store, sync, node, recovery, health, removal, checkpoints and the command: built and tested. `./scripts/check.sh` is green.
- The browser build (WebAssembly, TypeScript library, ledger testbed) passes its scenarios in desktop Chromium, in CI and with `./scripts/web-test.sh`.
- The command line has run on two Macs and a Galaxy Note 10 (lab rounds 1 and 2).
- Not done: any run on Safari, an iPad or the Galaxy A32, the farm's chosen store, the dogfood week, the cold-start run of the recovery card (S53).
- Most of what landed on 2026-12-22 and 23 has run only on Linux (G-383, G-408, G-417, G-444, G-453, G-463, G-474).

## Sprints from lab round 1 (2026-12-22)

Found on an Apple chip Mac, an Intel Mac and a Galaxy Note 10 on `0ce5877`
(`lab-results/2026-12-22-run-notes.md`). Work them in this order. Each gap row in
`docs/GAPS.md` has what was seen. The same devices are tested again when they land.

- [x] **Sprint 1, Android** (G-270, proven on a Note 10 on `37a549c`). No hard links in the folder store or the hub. Done when the device check, the dogfood test and the app smoke test pass in Termux, and a phone can be the hub.
- [x] **Sprint 2, restore through a hub** (G-288, proven with a fresh hub; a hub with an older roster needs one circle change first, G-298). A restored device can sync and fetch at once, also when no admin device is left, and its refused tries do not shut out the address.
- [x] **Sprint 3, the long-running loop** (G-271, two machines run; the day-long check is open: G-304). `hub --every` and `sync --every` send records written by other commands, and no sequence number is used twice after a quiet day.
- [x] **Sprint 4, doctor** (G-291). A device in a hub circle is not told to set a shared folder.
- [x] **Sprint 5, poor links** (G-283, G-289; a throttled link is open: G-311). Each wait is said, a slow call says `still working`, and `fetch` reports what it used.
- [x] **Sprint 6, small things** (G-287, G-290, G-292, run on three devices). A closed pipe ends quietly, restored devices are named from their id, and only an admin device is asked to test the words.

## What the gap log still holds

On 2026-12-23 the log was checked against the code. 154 gaps were unfinished: 11 were
already fixed, closed or a duplicate, and 54 were accepted because no user needs them
this quarter (each says when to reopen it; two of them were high: G-055, one signer for
app releases in a browser, since fixed by ADR-0061 and ADR-0063, and G-232, no safe
updates for a browser-only device, which ADR-0061 has since narrowed to a host that
replaces the guard, G-820). 90
are left, with one new one (G-486). `python3 -I scripts/gaps.py --open` lists them.

Code a cloud session can still write, most urgent first:

- **G-120**, a browser without Web Locks lets two windows write.
- **G-326**, show the invite number in the `kibiina` command (the browser does).
- **G-486, G-466**, fuzz the app delivery readers, and sign the key changes in a carried file.
- **G-092, G-090**, a new device on a cheap phone: the browser takes the first sync in parts; opening a long history is still slow.
- **G-334, G-376, G-377, G-386, G-473**, smaller safety and data cost work.
- **G-483, G-347**, a browser scenario that times out now and then. The next failure says what the page was waiting on.

The rest needs a device (below), a key or a reading by a person (G-067, G-069, G-070,
G-100, G-166, G-181), or a decision or a repository setting (section 2).

After the sprints: the Galaxy A32, a real `sweep --yes` on pieces over 7 days old, and
the 14 day hub soak on a frozen build.

## 1. Needs a person and a device (a cloud session cannot do these)

- [ ] **Safari and the iPad** (G-043, G-046, G-005, G-041, G-822: the guard worker of ADR-0061). Run `apps/hosting-probe` and the ledger scenarios on the farm iPad. Include camera photos (HEIC, large files), the service worker, Web Locks and storage eviction. This is the biggest unknown left, so it goes first.
- [ ] **The Galaxy A32** (`docs/LAB-RUN-1.md`, `docs/LAB-RUN-2.md`). The Macs and a Note 10 have run; the A32 has not. It settles the most open gaps in one go: open time (G-027, G-272), restore through a hub with the first device off (G-300), hard links, data totals and waits (G-311, G-383), locked browser keys (G-354).
- [ ] **Install on every lab device and run `kibiina-device-check`** (`docs/INSTALL.md`, G-068). It is the quickest way to get the numbers below, and the first run of a prebuilt file on ARM Linux, a Mac and an Android phone. Paste each report into the results log. For an Android phone follow `docs/ANDROID.md` (Termux and the installed browser app).
- [ ] **Lab 0** (`docs/LAB.md`). Argon2 cost on the oldest phone (G-036), replay time on a cheap phone (G-027, G-037), uptime of the home laptop (Q19).
- [ ] **S53, the cold start.** Someone who was not at setup restores from the paper card. Also try `restore --take-over` on a restore that stopped part way (ADR-0041).
- [ ] **S49 to S52 with real people**, the lost-device and lost-words drills, run by someone who did not build them.
- [ ] **The 14 day hub soak** (G-081, G-124): the scripts and the guide are ready (`docs/HUB-SOAK.md`, `scripts/lab/hub-soak.sh`, tested on one machine). It needs two real devices on one network and two weeks. Start it right after Lab run 1.
- [ ] **A hub on a real public server** (G-600, ADR-0056, `docs/HUB.md`, "A hub on the internet"). A small rented Linux machine, a throwaway circle, `scripts/hub-service.sh`, then a phone on mobile data and a red team pass from outside, IPv4 and IPv6. Waits for the maintainer's yes to deploy.
- [ ] **The dogfood week** on devices we already own. Start with `sh scripts/lab/dogfood-smoke.sh` on each device. `kibiina keep`, `fetch`, `sync --every` and now `kibiina hub` exist for it (BRIEF-04, G-057, G-058, `docs/HUB.md`).
- [ ] **Set the `PERSONAL_DENYLIST` Actions secret** (one pattern per line). CI fails until it is set.
- [ ] **Add `PERSONAL_DENYLIST` to the cloud session environment**, if you accept the names living there, so cloud hooks catch names before a push.

## 2. Decisions that wait on the maintainers

- [ ] **Q3, the farm's first store.** A Drive folder, a free object bucket, or the home laptop behind a tunnel. Measure first (G-011 says Drive can hold two files of one name, so put-if-absent is not atomic there). Until chosen, the folder store and the reference HTTP store are all we have.
- [ ] **Q21, the word users see:** "a kibiina" or "a circle".
- [ ] **Q2, word count.** Eight is built. The bookkeeping app asked for six (66 bits, too weak).
- [ ] **Q13, the security review.** Who reads it before resident data goes in.
- [ ] Q5, Q6, Q15 to Q17 and Q22 to Q26 keep their defaults until answered.
- [ ] **From the red-team review** (`docs/RED-TEAM-2026-12.md`): G-134 is fixed (ADR-0030: two admins removing at once both hold, and a healing rotation closes the gap), G-136 (a far-future clock) and G-137 (a check number when adding a device) are fixed. G-139 is half done: move the denylist secret into an environment only `main` can use (`docs/RELEASING.md`, "Moving the denylist secret").
- [ ] **Stop bad pushes on the server** (G-162), a repository setting.
- [ ] **The release key** (G-166, Q32, ADR-0025), then the first tag (G-100).
- [ ] **The publisher key** (ADR-0044): make it offline, with a build that has the passphrase lock (ADR-0060). Six or more unrelated words for the passphrase. Write the 24 words on two papers, run `kibiina app key check`, and keep them in two buildings.
- [ ] **Q39, where the browser app and its shared place live** (G-260, G-275, G-276), and how a first pin reaches a phone (G-230).
- [ ] **The pilot:** who builds the gate book and where it starts (Q34, Q35, G-214), the farmer's slip (Q38, G-211), Luganda words (G-210), legal advice (G-009, G-215).
- [ ] **Q29, where an agent's key lives** (G-056).

## 3. Work a cloud session can do now

In order of value to the farm:

- [x] **A hub in one command and an HTTP store client** (G-058, ADR-0021, `docs/HUB.md`). `kibiina hub`, `kibiina link`, and `sync`, `fetch`, `restore` use it. Done in a cloud session, on loopback only. Still to do by a person: run it on a phone and the old laptop for 14 days (G-081, L1-1).
- [x] **Files over 32 MiB** (G-279, ADR-0036): `keep` cuts a big file into parts with a manifest, up to 16 GiB. `kibiina tidy` frees the sealed copies once the shared place holds them (G-280). `kibiina sweep` retires old versions from a store you own, dry run first (ADR-0037). `fetch` checks free space first, `kibiina versions` and `kibiina bring-back` get an old version, and a change made apart on two devices is said (ADR-0049). Not yet tried on a phone (G-408).
- [ ] **The chosen store's adapter** once Q3 is answered (BRIEF-03). Do the capability check at start (G-012).
- [x] **Browser tests in CI** (G-042). Done: the job is a required check.
- [x] **`cargo audit` and `cargo deny` in CI** (G-020, S57).
- [x] **Install road**: `scripts/package.sh`, `scripts/install.sh`, `scripts/device-smoke.sh`, a release workflow that makes a draft release from a tag, and a `packaging` job in CI (`docs/INSTALL.md`, `docs/RELEASING.md`).
- [ ] **Sign releases** (G-067, Q32, ADR-0025). Built: the installer checks `SHA256SUMS.sig` and `scripts/sign-sums.sh` signs. Waiting on the maintainer: say yes to ADR-0025, make the key (`docs/RELEASING.md`, "The release key") and commit `release/allowed_signers`. Then **release the browser bundle** (G-069).
- [~] **Open time** (G-027, G-037). Done in code: a sealed note of what the device already checked (ADR-0022), 4.2 s to 2.3 s in Chromium, 16.8 s to 8.1 s slowed. Open: the floor (G-090), the first sync of a blank device (G-092), a real phone (G-043).
- [x] **Health for devices that only read** (G-031) and **unsent photos as a health risk** (G-044). Done in code (ADR-0022). Reader heartbeats were approved. An app reminder is accepted as later (G-095).
- [ ] **Admin-set picture budget** (G-045; the hub has a share for each device, ADR-0045, but no budget travels in the circle). Waits until a circle needs it.
- [x] **Hide the words as they are typed** (G-035) in the command line.
- [x] **Per-author storage cap** (G-022). Done for entries that do not count (ADR-0022). Live writers are G-096.
- [x] **Suite id in the format** (G-064, ADR-0019 point 1). Format version 1: a suite byte on every agreement key and sealed box. Format 0 is not read.
- [x] **Post-quantum key delivery, the hybrid wrap** (G-059, G-061, G-062, Q31, ADR-0019 point 2). Suite 2 is X-Wing on `libcrux-ml-kem` and passes the draft's vectors. **A person must read the libcrux audit reports before a release uses it** (G-070).
- [x] **Signed checkpoints that last** (G-063, ADR-0019 point 3): ML-DSA-65 second signature, pinned by the partner. Native only for now (G-073).
- [ ] **A QR request code and a cheap-phone try of the long code** (G-072).

## 4. The second layer: research for another session

Today one circle is a few devices sharing a store. The estate (`docs/ESTATE.md`)
needs more than that. These are questions to answer with evidence before any
code. Raise them, do not build them (ADR-0007: consumers set the order).

- **An always-on hub** (Q23, G-013). A device at home that holds a full copy and acts as a blind store, so phones do not need to be online together. What does it cost in power, upkeep and trust? Does `docs/adr/0010` already cover it?
- **A direct road between devices** (`kibiina-iroh`, G-013). Only if Lab 0 shows the shared store is too slow or too costly. We would have to run any relay ourselves.
- **Read-only outsiders** (Q9, G-004). Investors, an accountant, a partner: a signed export, a view circle, or checkpoints only.
- **Many circles for one estate** (Q22 to Q25). Farm, coffee, bookkeeping and sensors as separate circles, and what, if anything, links them. The default is none until a real second system exists.
- **Other languages** (`kibiina-kotlin`, Q14). Only when the bookkeeping app needs an Android binding. PWA first.
- **Erasure and customer data** (Q8, G-009). Required before any record about a customer goes in.

For each, write down: the problem it solves for a person with little money, how
many people it reaches, what it costs in minutes, bytes and things to remember,
and what we can measure first.

How a stranger gets onto a circle with their own phone or laptop, what is built against what is not, and when a native shell would be worth building is in `docs/ROAD-TO-APPS.md`. Its first step is a link-only run on the A32 and a Mac, after Lab run 1.

The delivery half of that path (signed releases, an installer, rollback) has a design and a prototype in `docs/APP_DELIVERY.md`, proposed in ADR-0033 to ADR-0035. It waits for the maintainer's yes and for checks on a real phone.

A proposed path that uses several of these at once is in `docs/briefs/BRIEF-04-lab-circle-self-hosting.md`: one real project, with its history and releases, hosted inside a circle on devices we already own. It waits for the maintainer's yes and does not move anything above.

## Rules that still hold

No invented cryptography. No consensus or tokens. `kibiina-core` stays pure.
Nothing instance-specific in the repo, and the scan stays on. Every surprise goes
to `docs/gaps/` before it is fixed.
