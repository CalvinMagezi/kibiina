# Gaps log

Everything surprising we find while building and testing goes here, the same
session it is found, before it is fixed. A gap found and fixed silently is
knowledge lost.

## How to write one

Copy the template to the bottom. Number gaps G-001, G-002 in order. Never
renumber. Close a gap by setting its status, not by deleting it.

Severity: **blocker** (cannot ship the milestone), **high** (data loss, leak or
wrong result is possible), **medium** (works but costs users real trouble),
**low** (rough edge).

Status: open, decided (a choice is made and recorded), fixed, accepted (we know
and live with it, with a reason), duplicate.

## Seed gaps known before any code

These come from reading the design, not from running it. They are listed so the
first session does not rediscover them.

| ID | Gap | Severity | Status | Where decided |
|----|-----|----------|--------|---------------|
| G-001 | Browser key storage: no portable non-extractable Ed25519 key, so a stolen unlocked iPad exposes the device key | high | open | spec 01, ADR to write at M5 |
| G-002 | Recovery phrase length: six words is 66 bits, weak against an offline guesser who can read the store | high | open | Q2 |
| G-003 | Contributors can write allowed kinds but the protocol cannot make their entries drafts. Apps must | medium | open | CONSUMERS |
| G-004 | Read-only access for outsiders (investors) is not a role. Needs a view circle or a signed export | medium | open | Q9 |
| G-005 | iOS storage eviction behaviour for installed and uninstalled web apps is assumed, not measured | high | open | S41, hosting probe |
| G-006 | Browsers cannot dial peers directly. The iPad depends on a blind store or relay | medium | accepted | ADR-0005 |
| G-007 | Blob chunk hashes may let a store guess known files | low | open | spec 07 |
| G-008 | More than three admins is not specified | low | accepted | spec 02 |
| G-009 | Erasure versus append-only history, and Uganda's data protection rules | medium | open | Q8 |
| G-010 | Hard links are needed by the folder store. Some file systems lack them | low | open | spec 05 |
| G-011 | Google Drive allows two files with the same name, so `put_if_absent` is not atomic there. Same-name writers could race | medium | open | spec 05, PRIOR_ART |
| G-012 | OpenDAL supports `if_not_exists` only on services that advertise it and refuses otherwise. Each store driver needs a capability check at startup | medium | open | ADR-0010 |
| G-013 | n0's public iroh relays are rate limited and can change at any time. A relay we depend on must be one we run, or we use direct-only | medium | open | PRIOR_ART |
| G-014 | Garage documents no support for conditional writes or versioning. Test before using it as a store | low | open | ADR-0010 |
| G-015 | The ADR-0003 spike was not run in the cloud session: no p2panda try, no Evolu look, no WebAssembly size, no SQLite-in-browser numbers, no iPad. The minimal log was built by the ADR's default rule | medium | open | ADR-0003, M5 gate |
| G-016 | S47: the first format (id on the wire, integer-keyed map) added 289 bytes against a 256 budget. Dropping the id and using a positional array gives 244. In a segment, dropping seq and prev and repeating the control head in one byte gives 136 against 140 | medium | fixed | spec 03, spec 05, `docs/measurements.md` |
| G-017 | The second reader cannot open XChaCha20-Poly1305, so check 7 (open) is checked by Rust tests only. We will not write a cipher to fix this | low | accepted | ADR-0006 |
| G-018 | `Log::get` and the pending scan walk every chain. Fine for tests, too slow for a real farm history. Index by id when the persistent store lands in M3 | low | open | `kibiina-core::log` |
| G-021 | (Settled in M3 by ADR-0013: the first keys travel in the invite code.) A new member cannot open the `member.add` that admits it, because that entry is sealed under an epoch key it does not have. The sealed keys inside the add are therefore for later re-reading, and the first key must travel with the invite (M3 join flow), outside the log. Same for the genesis key: the creator holds it, the recovery member gets it from the recovery pointer (M4) | high | open | spec 01, spec 02, M3 brief |
| G-022 | Check 6 is a verdict, so replicas store entries from removed or demoted members that never count. A hostile member can use storage up to what its old keys allow. Needs a per-author cap or a quarantine rule before real use | medium | open | ADR-0012 |
| G-023 | Two members with the same label or a member added twice is only caught by device id. Labels are free text and could mislead a person approving a join. The join screen must show the device id fingerprint, not only the label | medium | open | spec 02, M5 |
| G-024 | Recovery by words was not built in M3 and a stand-in file sat beside the device key. Fixed in M4: eight words, shown once, never stored | high | fixed | ADR-0014 |
| G-025 | The set of segment names already dealt with grows by one row per segment forever. Fine for a year of farm history (41 segments for 20,000 entries), but compaction must be able to retire old names | low | open | spec 05, M6 |
| G-026 | A bundle or a pull holds whole segments in memory while ingesting. 20,000 entries is a few megabytes. A circle with millions of entries needs streaming | low | open | M6 |
| G-027 | `Log::get` and `Circle::state` walk everything. Opening a profile re-ingests every entry: 20,000 entries took 2.7 s to pull and check in a debug build with optimised dependencies. Measure on the cheapest phone (stop number, ADR-0008) | medium | open | Lab 0, M5 |
| G-028 | Sync trusts the folder's listing for what to fetch. A folder on a flaky share (Drive client, partial sync) may show a name before its bytes are complete. The folder store writes by hard link so a local reader never sees half a file, but a synced copy might. A cut segment fails to open and is retried, so nothing is lost, but the first sync after a bad sync may report unreadable files | low | accepted | spec 05 |
| G-029 | The command line cannot remove a member or rotate the epoch yet, though the rules exist and are tested. The lost-device drill (S52) and the stolen iPad defence need it. Build it before the M5 gate | high | open | M4 start |
| G-030 | Two blank devices restoring at the same moment both signed a `member.add` as the recovery member at the same seq, forking its log. Fixed: a restoring device takes a numbered claim with put-if-absent before it writes, others wait, and an abandoned claim expires after 15 minutes (spec 06, ADR-0017) | high | fixed | ADR-0017 |
| G-031 | Health counts a copy as fresh when its newest entry moved. A device that only reads (a reader, or a contributor with no allowed heartbeat kind) never moves, so it looks stale and is never counted. Fine for the farm (the manager writes daily), wrong for a circle of readers | medium | open | spec 06 |
| G-032 | Names in the store show that a recovery pointer exists and how many key changes there have been | low | accepted | ADR-0014 |
| G-033 | The monthly restore test needs a person to type eight words. Nothing automatic can do it, since the words are never stored. Apps must make it one tap and two minutes and remind monthly. If people skip it, health goes amber then red, which is the intended nudge | medium | accepted | ADR-0014 |
| G-034 | Lost words with surviving devices: no way to make new ones. Fixed: `recovery.replace`, a new pointer, a tombstone at the old tag, and a new epoch key (`kibiina new-words`, "Make new words" in the ledger). Stolen words are not helped: see G-048 | high | fixed | ADR-0017 |
| G-035 | The words are typed in the clear on the screen of the command line, and a terminal keeps scroll-back. Apps must hide them as they are typed | low | open | M5 |
| G-036 | Argon2id at 64 MiB and 3 passes took 0.11 s on the build machine. A cheap phone with little memory may take seconds or run out of memory. Measure on the oldest phone and the iPad in Lab 0, and lower with a reason if needed. The settings are part of the format: a change needs a new pointer version | medium | open | Lab 0 |
| G-037 | Opening a circle replays and verifies every entry: 4.2 s per 20,000 on a laptop, an estimated 17 s on a cheap phone, so about 80 s at 100,000 entries. The farm writes about 20,000 a year, so the one-minute stop number is reached in the fourth year. Needs a trusted local snapshot (verify the heads and a sample, replay from the last checkpoint) before then. Decide with the first real phone measurement | high | open | ADR-0008, ADR-0015 |
| G-038 | Update pinning is detect-and-warn only. The installed page refuses to offer an update whose manifest is not signed by the pinned key, but the browser still activates a waiting worker when every window closes, and a malicious host can serve one. The page cannot veto that. The real defence is hosting we control, a second host with the same files, and the owner checking the release version on the About line | medium | accepted | threat model, mitigation 2 |
| G-039 | Photos of paper records (blobs, spec 07, S46) were not built. Built after M5: ADR-0016, fifty photos over a flaky link pass in Chromium. iPad camera files and memory are untried (G-046) | high | fixed in Chromium | ADR-0016 |
| G-040 | The library has about seventeen calls the ledger app used in its first day (open, createCircle, requestCode, join, invite, append, entries, members, health, sync, startAutoSync, onChange, remove, restore, deviceId, hasCircle, isWriter), not the seven in the plan. Most are setup and recovery that an app wraps once. Count again when the farm app adopts it and cut what it never calls | low | open | CONSUMERS |
| G-041 | IndexedDB only. OPFS was not tried, and nothing shows yet that IndexedDB is not enough on the iPad. Decide from the iPad run of S40 and S41 | low | open | probe canary |
| G-042 | The browser scenarios were not in the pull request gates. The CI job now passes and is a required check | medium | fixed | `.github/workflows/check.yml` |
| G-043 | Safari on an iPad, and any phone, were not tested. Everything in `docs/LAB.md` marked "Chromium" passed in a desktop engine only. Service worker, Web Locks, strict IndexedDB durability and 64 MiB of WebAssembly memory are all places Safari differs | high | open | M5 gate |
| G-044 | A photograph that has only been saved on one device is a single copy until its chunks are sent. Health does not count unsent pictures as a risk, and a lost phone loses them. The ledger says "full picture not sent yet" beside the picture, nothing more. Needs a visible "pictures waiting to send" count in health, and a reminder | medium | open | ADR-0016 |
| G-045 | The picture budget is a setting of the app per device, not a rule of the circle. An admin cannot cap what the circle's store will hold. Needs an admin-set budget in a control entry | low | open | spec 07 |
| G-046 | Not tried: camera files from an iPad (HEIC, 12 megapixel and larger), canvas size limits and memory on Safari, and a phone with little memory decoding a large photograph before making it small. `createImageBitmap` has to decode the full file first. The first real photographs of record pages on the iPad decide whether 1600 pixels at 0.6 is legible and fast enough | high | open | M5 gate |
| G-047 | A deleted or wrong photograph cannot be removed from the store (chunks are never deleted, spec 07), and a record cannot be edited. A correction is a new record. Fine for the farm. A circle with private pictures needs a real delete and a rotation that re-seals | medium | accepted | spec 07 |
| G-048 | Replacing words protects what is written after, not what the old words could already read. If the words were stolen and the thief can read the store, everything before the key change is exposed, and nothing can take it back. The apps must say this when someone replaces words, and tell them to treat it as a leak | medium | accepted | spec 06 |
| G-049 | A restore claim waits up to 15 minutes if the device holding the turn died. Two relatives restoring in the same minute is rare, a dead one rarer. The wait is bounded and the message says to try again, but a person on a bad link may not understand why. Watch for it in S49 and S53 | low | open | spec 06 |
| G-050 | RUSTSEC-2026-0620 in curve25519-dalek 4.1.3. Only the nightly AVX-512 backend is affected and we build with stable. Ignored with a reason until the dalek crates move | medium | accepted | `deny.toml`, `.cargo/audit.toml` |
| G-051 | The private denylist job passed with no secret set, ran only after merge, and nothing scanned commit messages, identities or ref names. Fixed in CI and hooks. A pull request that edits the workflow itself can still weaken it, so review `.github/` changes by hand | high | fixed | `.github/workflows/check.yml`, `scripts/` |
| G-052 | The second reader fails V015 and V016 on a laptop with Python 3.15 and no `cryptography` package, on `main` too. CI passes both. Not yet looked into | low | open | `conformance/check_vectors.py` |
| G-053 | Limits of the scans, found in review. The Claude command guard is best effort (`bash -c`, backticks and git config tricks get past it). A mailbox name ending in a benign word after a non-ASCII letter is treated as benign | low | accepted | `scripts/` |
| G-066 | Nothing in the design is post-quantum, and one part is exposed to "keep it now, open it later". Epoch keys reach members in sealed boxes to an X25519 key (spec 01), and the recovery pointer is a sealed box to an X25519 key derived from the words (spec 06). A blind store keeps those boxes for good, so anyone who copies them today could open them if a large quantum computer ever breaks X25519, and then read every epoch key and with it the history. Entry signatures (Ed25519) and the member agreement keys fall the same way, which would allow forged entries from then on. The sealed history itself is XChaCha20-Poly1305 with 256-bit keys and SHA-256, which a quantum computer weakens but does not break. Found while writing the limits section of the explainer page, by reading specs 01 and 06. Nothing was run. Options to weigh: a hybrid sealed box (X25519 with ML-KEM-768), a symmetric pointer key derived from the words so the recovery path needs no public key step, and a suite identifier in the format so a later suite does not break old logs. A format change needs an ADR and a reader for the old format (ADR-0007, point 4). ADR-0019 on the audit pull request proposes the same direction (a suite id, a hybrid key wrap) | medium | open | spec 01, spec 06, ADR-0006 |
| G-019 | A pending entry (key missing) is stored in the chain before its payload opens. If its key later arrives but the payload does not open, the entry stays pending forever and the author's later entries pile up behind it. Needs a rule in M2 (hold, or mark bad and report) | medium | open | spec 03 check 7 |
| G-020 | S57: `cargo audit` and `cargo deny` were not in CI. Wired as the supply chain job | medium | fixed | `.github/workflows/check.yml`, `deny.toml` |
| G-060 | The reference blind store (`tools/blind-server.mjs`) listened on every interface while saying it was on loopback, compared the token as a plain string, took the token on the command line, answered any web page with CORS `*`, had no Host check (DNS rebinding) and no storage limit, and put error text in its answers. Found by reading. Fixed: loopback by default, a token of 16 characters off loopback, constant-time compare, `KIBIINA_STORE_TOKEN`, `--max-bytes` (507 when full), Host and origin checks, timeouts, 13 tests in `check.sh`. Still none: rate limit per client, deletion, HTTPS | high | fixed | `docs/HOSTING.md`, `tools/blind-server.test.mjs` |
| G-061 | Removal does not survive a quantum computer. `remove` writes `epoch.rotate` sealed under the **old** epoch key, so a removed member or the holder of a stolen device can read it. It holds the new key in X25519 boxes to each remaining member, whose public keys the same person can read in `member.add`. With a store copy and such a machine they open each box, get the next key, and read on. This undoes the lost-device defence (S52). The boxes are inside entries sealed under the epoch key, so a store copy **alone** does not reach them. Found by tracing `kibiina-node::recover::remove` | high, long horizon | open | ADR-0019, spec 02, G-054 and G-059 on other branches |
| G-062 | The recovery pointer and the invite code are single X25519 boxes. The pointer is kept current by any device and holds every epoch key, and the key it is sealed to is visible to every member, so a removed member plus a store copy plus such a machine reads every later key too. An invite code and the request code before it pass through chat apps that keep them, and together they hold epoch keys for a new member. Found by reading spec 06, ADR-0014 and `profile.rs` | high, long horizon | open | ADR-0019, spec 06 |
| G-063 | Ed25519 signatures on entries and checkpoints are forgeable once such a machine exists, so a store holder could rewrite history and sign it. Old recordings stay secret. A second signature from a lattice or hash scheme on checkpoints only (about 2.4 KB, weekly at most) keeps "nothing was rewritten" true without multiplying the cost of every entry | medium | open | ADR-0019 point 3, spec 08 |
| G-064 | No suite id in the format. Every key and box is one fixed construction, so any later change to the wrap or the signature needs a reader for the old format forever once there is resident data (ADR-0007, point 4). It is cheapest to add before the farm pilot holds data | medium | open | ADR-0019 point 1, spec 01 |
| G-065 | The browser scenario S55 for photographs failed by chance on GitHub and passed on the laptop. It searched every sealed file for the three bytes `ff d8 ff`, and random ciphertext holds those about once in 16 million bytes. A negative check on random bytes must use a marker long enough that it cannot appear by chance. Fixed in the CI pull request: the whole 11-byte header Chromium writes, and a file that starts like a picture. Found when the browser job first ran far enough to reach it | low | fixed | `examples/ledger-pwa/test/photos.test.mjs` |

## Template

```
### G-NNN Short title
- Found: date, session, scenario id (or "reading")
- Expected:
- Actual:
- Severity:
- Status:
- Decision or fix: link to ADR, spec change or commit
```

## Log

(nothing found by running code yet)
