# Red-team review, December 2026

Read at commit `6f2740d` on `main`, with the open pull requests 20 (the hub), 21 (suite 2, merged since), 24 and 27 read beside it where they touch the same ground. I read the code and the specs as three attackers: someone who can write files into the store, someone who is on the network between a device and the store, and someone who holds a stolen or removed device. I ran what I could against local test instances only. Where a finding says "proved", there is a test that fails on `main` and passes after the fix.

Findings use gap numbers G-130 and up (`docs/GAPS.md`). Post-quantum choices are in ADR-0019 and are not redone here.

## The serious one

**G-134: two admins who each remove a different member at the same time leave the circle split, and one of the removed members can still read.** Removal is a `member.remove` entry plus an `epoch.rotate` entry that carries a new key. If two admins do this before they have heard of each other, both write a new key for the same epoch number. Only one rotation counts (the other is judged invalid, "goes up by one"), but the admin whose rotation lost keeps its own key and never adopts the winner's, because `refresh_keys` skips any epoch it already holds. Run on a real profile with two admins and two writers:

- the two admins cannot read each other's new records, for good;
- the member that the winning admin did not know was removed still holds the key that counts, and reads what the winning admin writes afterwards. Removal, the one thing the design promises about a lost device, did not work for that member.

It needs two admins acting offline from each other, so a farm with one admin is not exposed. It is real the day a second admin exists, and a malicious admin can do it on purpose (backdate the clock, win the race, seal the key only to chosen members). (Fixed since: see G-134 under the findings.) Not fixed in the review itself: the right fix changes the control format, so it needs an ADR and a decision (see the fix section under G-134). A repro that fails today is committed as an ignored test: `cargo test -p kibiina-node --test removal_race -- --ignored`.

## Counts

| Severity | New | Fixed in this set of pull requests | Still open |
|----------|-----|------------------------------------|-----------|
| High | 3 | 3 (G-130, G-132, G-134) | 0 |
| Medium | 7 | 3 (G-131, G-133, G-135) | 4 (G-136, G-137, G-138, G-139) |
| Low | 4 | 0 | 4 (G-175 to G-178) |

Plus one known gap that this review rates again: a removed member or a stolen device can fill every device's storage (G-022, the fix is in pull request 27). Nothing here is critical in the sense of a stranger reading a circle's records. That part held up: every segment is sealed under an epoch key, a store sees tags and sizes, and an invite is sealed to one device.

## What held up

Checked and found sound, so nobody checks it twice:

- Entry parsing is strict and canonical. Seq 0, a null `prev` after seq 1, trailing bytes, oversize kinds and unknown versions are all refused. Signatures are checked with the strict verifier. The id does not cover the signature, so a store could otherwise swap in a second valid form of one signature. Strict checking rules that out.
- A segment is rebuilt from the name plus the entries, and the signature covers the rebuilt header, so a store cannot move an entry to another circle, author or seq.
- Store names cannot leave the folder (`validate_name`, and the hub and the Node reference store apply the same rule). Links are not followed when keeping or fetching a folder, and a path in a `keep.file` record is checked again on the receiving side (`check_path`).
- A forged recovery pointer is not possible without the recovery public key, and a store that squats pointer names only costs the restore a step, because it follows the key rotations in the log.
- The blob scheme: the chunk key depends on the epoch key, so a store cannot test whether it holds a known file.
- The explainer page and the ledger testbed escape what they show. The ledger's photo thumbnail is checked against a strict `data:image/jpeg` pattern.
- CI actions are pinned by hash, tools are checked by hash, the release comes only from `main`, and a pull request is judged by the base branch's scanner.

## Findings

Each has: what it is, how it would be used, the fix. IDs are the gap numbers.

### High

**G-130 A segment that failed to open was never read again. Fixed (pull request 31).**
Pull marked every unreadable segment as dealt with. How it is used: a sync tool that shows a file before all its bytes arrive, or a store or network path that serves junk once, and that author's entries are missing from that device with no later error. A hostile store needs one bad answer per segment. G-028 said it was retried; it was not. Fix: only a segment that opened and names another circle is remembered. Cost: a junk file under a valid name is fetched again on every sync, which only a removed member or a hostile store can cause.

**G-132 A record over the size limit bricked the profile. Fixed (pull request 33).**
Nothing limited a record's size on write. A 2 MiB note was stored, every reader refused it, and the device's own `Profile::open` failed on the next start. How it is used: any app that writes a big record, or a person who pastes a long text, and a farm phone stops opening its own history. Also, a push cut runs by count only, so ten entries of about 1 MiB made a segment over the 8 MiB readers accept. Fix: `seal_entry` refuses a payload over 1,048,536 bytes and a run stops at 4 MiB. Not done: a phone that already holds such a record has no repair tool.

**G-134 Concurrent removals split the circle and leave a removed member able to read. Fixed (ADR-0030).** What was built: points 1 and 3 below. Point 2 (`epoch.carry`) turned out not to be needed, because the losing admin's rotation already carries its key sealed to the other admin, so keeping that rotation valid and reading it is enough. The gaps found on the way are G-179 and G-200 to G-203.
See the top of this file. Fix, for a decision (needs ADR-0029):

1. A device keeps every key it was given for an epoch, not one. Entries try each, and the segment tags already follow the key, so both directories are listed.
2. An admin whose rotation lost writes a small `epoch.carry` control entry that hands its orphan key to the current members, sealed under the epoch key that counts.
3. Any admin who finds a valid removal of a member who is still named in the live rotation writes one more rotation without that member. After that, "removed" means "cannot read new records" on every replica that hears everything.

Cheaper stop-gap: `kibiina remove` pulls first and refuses when another admin's removal is in the store that this device has not applied.

### Medium

**G-131 Segment names were saved before the entries they stand for. Fixed (pull request 31).** If the app was stopped between the two writes (a phone ending a background job, a flat battery) the names stayed and the entries were lost, and later segments of that author could not be placed. Fix: entries first, then names, in `sync` and in the restore.

**G-133 Keys and the recovery words were readable by other users of the machine. Fixed (pull request 35).** `state.db` holds every epoch key and had the default mode, as did the profile folder. The recovery card written with `--card` held the eight words. Temporary files for `keep fetch` and the folder store had guessable names opened without `create_new`, so a link planted in a shared or synced folder redirected the write. Fix: folder 0700 when we make it, database and side files 0600, card through `write_private_file`, exclusive temporary files. Not done: nothing is encrypted at rest. A thief who reads an unlocked disk still gets the keys, and removal is the only defence. A passphrase or the platform key store is a decision for the maintainers.

**G-135 Terminal escape sequences from other devices reached the admin's screen. Fixed (pull request 36).** A device label comes from a stranger's request code, and records come from any member. `list`, `members`, `status` and `join` printed them raw. How it is used: cursor moves that overwrite earlier lines to fake who is a member, a title change, or on some terminals a clipboard write. Fix: control characters print as a question mark.

**G-136 One far-future clock wins every "latest" for good. Fixed for kept files (ADR-0042).**
Replay order is the hybrid clock. An entry whose clock is over 24 hours ahead is accepted and only flagged (spec 03), and nothing reads the flag. A writer that sets the wall time to a far future year (a thief with a stolen phone, a member on purpose, or just a phone whose date was set wrong) wins every last-writer-wins rule from then on. `keep` is the clearest case: a `keep.file` or `keep.gone` entry from such a device is always the latest version of that path, and honest edits never replace it. After a removal the pin does not undo it, because entries up to the pin count. The author's own later entries carry the same stamp, since a device continues from its last clock. Fix: order a suspect entry by the time it arrived, not by what it claims, and warn the person once ("this device's clock is a year ahead"). That is a spec change to replay order, so it waits for a yes. Also worth a line on the lab sheet: check the date on every old phone.

Done instead (2026-12-23): ordering by arrival would make devices disagree, so replay order stays and each kept file record names what it replaces (ADR-0042).

**G-137 A new device is added by a code that shows the admin nothing to check. Open (design).**
`kibiina invite <code>` adds the device at once, with the role asked for, and prints no label, no device id and no check string. The request code travels by chat. How it is used: anyone who can swap or forge the message in transit (a hijacked chat account, a mistyped paste into a wrong chat) gets an admin or writer seat in the farm's circle. The admin has nothing to compare. Fix: show a short check phrase (three or four words made from the device id) on the new device when it makes its request and on the admin's screen when the invite is made, and have the admin read it back by voice. It adds one spoken sentence to joining, so it is a product decision for the maintainers. Until then, document that the invite should go to a role no higher than writer and that `kibiina members` is read after every invite.

**G-138 The hub (pull request 20), read before it merged. Fixed. ADR-0023 (merged after this was written) adds per-device keys and an encrypted road, which answers point 3. Point 1 is fixed by ADR-0047: no address is shut out and a wrong try is slowed. Point 2 is G-084.**
The design is careful. Three things to settle before it is used beyond loopback:
1. The lock-out is per source address ("ten wrong proofs shut that address out for a minute"). Behind a tunnel, a VPN or one mobile carrier address, every device shares an address, so a stranger who sends ten bad requests locks the whole circle out, and can repeat it each minute. The documented way to reach the hub from the internet is exactly a tunnel. Fix: do not close the door by address. Slow a wrong proof down with a fixed delay and a cap on connections instead, which costs a stranger time and costs the circle nothing.
2. A captured proof can be replayed for ever (no clock, no nonce, by design). A replay can only read ciphertext or repeat a write that is already there, so this is accepted, but a captured `GET /?list=` proof lets an eavesdropper keep reading the list of sealed names. Names are keyed hashes, so it leaks activity, not content.
3. One shared key for every device (G-082), no TLS (G-080). Removing a member does not remove their access to the hub. The hub cannot read anything, but a removed member can still fill the 1 GiB quota. Pair this with G-022.

**G-139 The private denylist can be read by anyone who can push a branch. Open (repository settings).**
The denylist job gets `PERSONAL_DENYLIST` on `push` events and runs the branch's own copy of the scanner. A branch that edits `scripts/personal-data-scan.sh` or the workflow can print the secret in its own run. Cloud coding sessions push branches here, so a prompt injected into such a session is one way in. Fix, in the repository settings, not in code: put the secret in an environment that only `main` may deploy to, and run the denylist scan on branches with the base branch's scanner only (the pull request job already does that).

### Low

**G-175 The installer carries on without a checksum, and releases have no provenance.** `install.sh --file X` with no `--sha256` prints that it did not check and installs anyway. The checksum fetched from the same release stops a broken download, not someone who controls the release (G-067). Fix: refuse unchecked installs unless `--no-check` is given, add `--proto '=https'` to `curl`, and publish a build attestation from the release workflow (`actions/attest-build-provenance`) so `gh attestation verify` is a real trust anchor.

**G-176 Secrets in memory and on disk are plain.** There is no zeroing of seeds and epoch keys, `device.key` is hex in a file, and the browser keeps the seed in IndexedDB (G-001). Accepted for the pilot: the defences are removal and the owner-only modes of G-133. Revisit when a passphrase or the OS key store is chosen.

**G-177 The browser store client trusts the store's answers.** `HttpStore.list` casts the JSON to `string[]` without checking, and `get` reads any size into memory. A hostile or broken store can crash the page or run a cheap phone out of memory. Fix: check that every listed name is a string within the length rule, and cap a response at the size a segment can have.

**G-178 Small things.** (a) `Log::ingest` makes an empty chain for an author before the membership verdict, so an unknown author shows in `authors()` with nothing in it. (b) The ledger service worker looks for a file in every cache, so a file that exists only in a waiting, not yet verified version can be served to the old version if the old page asks for that name. Neither is reachable without a removed member or a hostile host. (c) `keep` and `blind` paths do not reject Windows device names (`CON`, `NUL`). Fix when Windows is a target.

### Known gap, rated again

**G-022 A removed member or a stolen device can fill the storage of every device.** The segments are sealed under epoch keys, so a stranger cannot do this, but a holder of any old key can. An entry that names an epoch nobody has a key for is stored without being opened, no author is needed, and each author has no limit. Pull request 27 adds per-author limits. Rate: medium until that merges. Until then, remove a lost device quickly and prefer a short list of admins.

## Post-quantum, beyond ADR-0019

Nothing new that changes the order of work. Two points to keep beside the ADR:

- The recovery member's Ed25519 key is derived from the words but its public half sits in the log. A machine that breaks Ed25519 gets the recovery signing key without ever guessing the words. This is the same exposure as G-063, not a new one, but it means the paper card is not a post-quantum secret by itself. The second signature in pull request 24 covers it for checkpoints; entries need the same.
- The Argon2id salt is a fixed label, so a precomputed table is shared by every circle. At 88 bits of input it is not practical to build, so this stays a note. If the card ever carries fewer bits (a shorter phrase to make typing easier) a per-circle salt becomes necessary.

## What I did not do

- No fuzzing run beyond the existing S56 tests, no long soak.
- Safari, the iPad and a real phone were not available. Everything marked "proved" ran on a Linux x86_64 machine.
- The WebAssembly build and the TypeScript library were read, not driven. The browser scenarios were not run here (CI runs them).
- The release workflow was read, not run. I pushed no tag.
- Pull requests 20, 24 and 27 were read at the tip of their branches on 2026-12-05 and will have moved.
