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
| G-042 | The browser scenarios run by hand with `./scripts/web-test.sh` and are not in the pull request gates, because they need the wasm tools and Chromium. A CI job exists but has never run | medium | open | `.github/workflows/check.yml` |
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
| G-054 | A code circle has no storage rules. A blob is at most 32 MiB and nothing is deleted (spec 07), so a project's history only grows. The app must decide what it keeps (source and documents, never build output or downloaded dependencies) and report growth per commit. Found by reading, for BRIEF-04 | medium | open | BRIEF-04, spec 07, G-047 |
| G-055 | A "release needs two members" rule can be enforced by the app or a native shell, but in the browser it can only warn, because a browser can activate a waiting worker without asking the page (G-038). A hub-served front end is also not a secure context on a plain local address (LAB L0-3). Found by reading, for BRIEF-04 | high | open | BRIEF-04, G-038, ESTATE |
| G-056 | Where an automated member keeps its key is undecided. A cloud session must not hold a secret (HANDOVER), and a builder and a verifier must not share a key or a machine. Until decided, agents that write to a circle run on a device we own. Found by reading, for BRIEF-04 | medium | open | BRIEF-04, Q29 |
| G-057 | `kibiina keep` and `fetch` (BRIEF-04 phase B) are the smallest folder keeper. Not handled: two devices changing one file between syncs (the later entry in replay order wins and no conflict is shown, though both stay in the log), file permissions and the executable bit (not kept), hidden names such as `.git` (never kept or written, on purpose), files over 32 MiB (left out with a reason), and the local piece store under the profile folder, which only grows (G-050 and G-054 are the same problem on the store side). Each file is read whole into memory, up to 32 MiB | medium | open | `crates/kibiina-node/src/keep.rs` |
| G-058 | The hub was described as a CLI mode built in M3 (ESTATE.md, BRIEF-04), but the CLI only had a one-shot `sync` through a shared folder. Found by reading the command table. A hub today is `kibiina sync --every <seconds>` on the always-on device, against a folder that a sync tool or a mount shares. A hub that serves other devices itself over the network, with no shared folder, is not built, and the CLI cannot yet talk to the HTTP reference store (`tools/blind-server.mjs`) | medium | partly fixed | `docs/LAB.md`, G-013, Q23 |
| G-059 | No post-quantum analysis exists anywhere in the docs or specs. Found by search. Epoch keys reach members in a sealed box built on X25519 (ADR-0006), so anyone who copies a store today (a Drive folder, a hub, a stolen disk) and later gets a quantum computer could open every epoch key and so all the history. That is the harvest now, decrypt later case. The recovery keys are a public key pair derived from the eight words, which a quantum computer could attack from the public half, and Grover search halves the words' strength. Ed25519 signatures (entries, checkpoints, signed releases) are not at risk of recorded traffic, only of forgery after such a computer exists. The symmetric parts (XChaCha20-Poly1305, SHA-256, 256-bit keys) are fine. Needs an ADR before data that must stay private for years goes in: a hybrid key wrap (X25519 plus ML-KEM-768), what it adds in bytes per member and to the WebAssembly size, and whether an audited Rust implementation exists (hard rule 1) | high | open | ADR-0006, spec 01, spec 06, Q31 |
| G-019 | A pending entry (key missing) is stored in the chain before its payload opens. If its key later arrives but the payload does not open, the entry stays pending forever and the author's later entries pile up behind it. Needs a rule in M2 (hold, or mark bad and report) | medium | open | spec 03 check 7 |
| G-020 | S57: `cargo audit` and `cargo deny` were not in CI. Wired as the supply chain job | medium | fixed | `.github/workflows/check.yml`, `deny.toml` |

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
