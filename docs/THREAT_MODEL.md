# Threat model

Draft v0. Not reviewed by anyone outside. Until it is, the README says
"experimental" and nobody should store anything they cannot afford to lose or
leak. Updating this file is part of every milestone that changes what can be
seen or done.

## Assets

1. **The history**: records written by members. Loss and silent alteration both matter.
2. **Confidentiality of the history** from anyone outside the circle.
3. **Members' keys**: device keys, epoch keys, recovery words.
4. **Availability**: members can read and write when they need to.

## Who we worry about

| Actor | Can | Cannot |
|-------|-----|--------|
| Static host operator | Serve different code to some users | Read data at rest elsewhere |
| Blind store operator or anyone with its credentials | Read names and sizes, delete or withhold segments, serve old ones, add junk | Read or alter entries without detection |
| Relay operator | Observe who connects and when | Read content |
| Network observer | See that devices exchange bytes | Read content |
| Lost or stolen device, unlocked | Read everything the device holds, write as that device until removed | Read entries sealed after removal |
| Removed member | Keep everything it already read, try to write under old keys | Pass the ingest checks beyond its pin |
| Careless member | Share the invite, lose a phone, type a wrong word | Do more than their role allows |
| Malicious member | Write false entries within their role, copy data out | Rewrite others' entries, remove admins unless admin |
| Someone who learns the words | Impersonate the recovery member and join | Read data without also reaching the store |
| Someone who can read the store and has a short phrase | Guess the phrase offline | Succeed against a long phrase with a slow derivation |

## Out of scope

A compromised unlocked device, malware on a member's phone, a member who
photographs the screen, traffic analysis by a state, and coercion. These are
named so nobody believes the system covers them.

## Threats and answers

| Threat | Answer | Scenario |
|--------|--------|----------|
| Entry tampered in transit or at rest | id and signature checks, AEAD with the header as associated data | S10, S11 |
| Entry moved to another circle | circle id bound into header and encryption | S13 |
| Old data replayed | idempotent merge, heads never move backward | S12 |
| Store serves a stale or doctored view | heads from several roads, checkpoints, "quiet member" health | S32, S33 |
| Store deletes data | every replica holds a full copy and can re-upload | S34 |
| Fork from a cloned key | detect, keep evidence, quarantine, tell the admin | S27, S30 |
| Someone with the store but not the words wants the keys | the pointer is a sealed box to a key derived from 88 bits through Argon2id; guessing costs 2^88 attempts at 64 MiB each | V024, S25 |
| The store learns that a recovery pointer exists and how many key changes there have been | accepted: names are `<tag>/<epoch>.ptr` | G-032 |
| Someone holding lost or stolen recovery words | words can be replaced while an admin device works: the old member is closed at a pin, the key changes, a tombstone refuses the old card. Data read before the change stays exposed to a thief with store access | G-034, G-048 |
| The store learns how many pictures a circle holds and their sizes | accepted: `blobs/<tag>/<hash>` names and file sizes are visible | spec 07, S55 |
| The store tests whether a circle holds a known public file | closed: chunk keys depend on the epoch key | ADR-0016 |
| Removed device backdates entries | pin recorded at removal, judged by seq, never by the claimed head (ADR-0012) | S17, S18 |
| Demoted device keeps writing under its old role by naming an old head | `role.change` carries a pin, the new role applies above it (ADR-0012) | S23 |
| Removed or demoted member fills storage with entries that never count | closed for entries that do not count: a replica keeps up to 4,096 or 2 MiB per author and turns the rest away. A member who may write is not limited | G-022, G-096, ADR-0022 |
| Someone who can write the device's files changes stored entries so a faster open skips a check | the device's note is sealed under its own key and chains every id and signature, so a change is found and that author is checked in full. Someone with the key can edit what this device shows but not what others accept | G-091, ADR-0022 |
| One bad clock poisons ordering | drift bound, flag, local monotonic clock | S37, S38, S39 |
| Lost device with data on it | remove and rotate; limited by what it already read | S52 |
| Words guessed offline | length, slow derivation, optional second factor | Q2, S25 |
| A carried `.circle` file that reaches the wrong person | without the words it opens nothing. With the words it opens the circle, as a store would. The pointer inside is X-Wing | ADR-0065, G-535 |
| Phishing look-alike of the app | bundle signing and update pinning, documented install source | HOSTING |
| A removed member or a stolen device, with a store copy, against a future quantum computer | closed for circles of suite 2 devices: new epoch keys are X-Wing boxes (X25519 and ML-KEM-768), so reading the rotation needs both broken. A suite 1 member keeps X25519 boxes (G-071) | G-061, ADR-0019 |
| The recovery pointer or a recorded invite opened later the same way | closed for suite 2: the pointer and invite boxes are X-Wing, and the recovery ML-KEM key comes from the words | G-062, ADR-0019 |
| History rewritten and re-signed by a store holder after such a machine exists | closed for a partner who pins the first checkpoint's key: checkpoints carry an ML-DSA-65 signature a quantum computer cannot forge. Entry signatures stay Ed25519. A partner with no pin is not protected | G-063, ADR-0019 |
| A web page, or a stranger on the Wi-Fi, writes to or fills the reference blind store | closed: loopback by default, token off loopback, Host and origin checks, a storage limit | G-060 |
| A stranger on the Wi-Fi, a web page or a guesser reaches the hub, fills its disk, or holds its connections | closed for the first three: loopback unless `--lan`, a device must be on the roster (secure road) or prove the token (plain road), `Origin` and `Host` checks, a wrong try held for 2 s and no address shut out, quota and size caps, connection cap and read timeouts. A device not on the roster gets no answer. A listed member device has a share of the hub and pictures cannot take the room kept for records (ADR-0045). Not closed: admins have no share, the old road has none (G-473), and a stranger on the same address can hold its connection slots (G-224) | G-141, G-224, ADR-0021, ADR-0023, ADR-0047 |
| Someone on the internet records the road to a public hub, to open it when quantum computers exist | the channel key holds an X-Wing agreement (ML-KEM-768 and X25519) as well as the link secret. A device whose line names the hub's post-quantum key never connects without it. Not closed: the hub's key is fixed, so its theft together with the line opens recordings (G-598) | ADR-0056, G-598 |
| A crowd of callers from many addresses holds every place on a hub | closed for the ones a single machine can make: callers that have not proved themselves have waiting rooms of their own and make way for newcomers, and a replayed hello never gets further. Not closed: a flood faster than a device's first packet (G-601) | ADR-0056, G-595 |
| A scanner finds and probes a public hub | it sends no byte to a caller who does not hold the link secret, and writes no address in its log | ADR-0056 |
| Someone on the same Wi-Fi watches the hub road | on the secure road sees only that a device of this hub talks to it, and how many bytes (frames are sealed, names and times inside). A recorder with a quantum computer later still needs the link secret, which an admin changes after each removal (G-140, ADR-0043). A replay of a frame is refused by its counter. On the plain road (loopback, or `--plain`) names, sizes and times are visible and a replay repeats only idempotent calls. Not closed: the size and timing of frames, a line leaked with no removal until someone changes the secret, and an attacker in the middle who holds an old secret and makes a device that has not yet been answered with the new one fall back to it (G-454) | G-080, G-084, G-140, ADR-0023 |
| A device removed from the circle keeps using the hub | closed on the secure road once an admin device syncs (or at once for a hub run as a member): the roster drops it, an open connection gets 403 and a new one gets silence. It keeps what it already stored and read. Not closed: the window before that sync, and a removed admin who races it. The secret it kept is replaced, sealed under a key it never gets | G-141, ADR-0023, ADR-0043 |
| A lost phone or a leaked link line lets someone else pose as a device | the line alone is not enough: a device must also hold a key on the roster. The secret in the line only keeps the road private. Change it with `kibiina hub --new-secret` (ADR-0043). A hub with no owner is kept for the right device by `--expect` or `--owner`; with neither, the first device with the line takes it | G-142, ADR-0023, ADR-0047 |
| Someone on the network answers a device that is looking for its hub, or records the question | an answer only proposes an address, and the hello of ADR-0023 with the pinned hub key must still work there, so a false one costs one try and reveals nothing. Questions are random-looking and HMAC'd with the link secret, so strangers can neither ask nor answer, and two questions cannot be linked. The hub answers only near addresses, each question once, 20 a second, with less than it was sent. Not closed: a recorded question replayed after a restart is answered (G-531), a removed device with an old secret learns the hub's address but is refused at the door, and a watcher sees that a device looks for a hub | G-531, ADR-0052 |
| Hostile or buggy dependency | minimal dependencies, audit and deny in CI, no `unsafe` | S57 |
| Parser crash on hostile input | strict decoding, size limits, fuzzing | S56 |

## The app (phone and computer)

The app is a screen over the same engine as the command (ADR-0050, ADR-0051).
It opens no network door of its own: everything that leaves the device leaves
through the engine, to the circle's own devices and places. A lint refuses
network code in the app (`scripts/lint-app.py`, rule 3).

| Threat | Answer | Not closed |
|--------|--------|------------|
| Another app, or another program of the same person, drives the engine | the engine is a child of the app and listens on no port: it reads requests from the app's pipe only (ADR-0051). On a computer a second start only knocks on the first (ADR-0055) | a program running as the same person on a computer can read the app's files, and the key store may give it the key |
| Another app sends a harmful or wrong `.circle` file | only `content:` addresses are read, a copy is size capped, the person is asked before anything is added, and the engine checks every entry as it does from any road | a person who says yes to a file from their own circle's words holder gets what that file holds |
| A strange request or answer crashes or confuses the engine | strict parsing, and fuzzing of single lines, whole sessions and discovery packets | fuzzing finds faults, it does not prove there are none |
| The phone is backed up to a cloud or moved to another phone, keys and all | backup and device transfer are off (`allowBackup`, extraction rules) | a phone maker's own tool that ignores these |
| The device key is read off the disk | Android: sealed with an AES-256-GCM key that stays in the Keystore (ADR-0054). Computer: the macOS keychain or Windows Credential Manager (ADR-0055) | The circle keys in `state.db` are sealed with the same key (G-500), and records there are stored as they travel, sealed under the circle keys. Keeper links, a keeper's own store secrets and pictures a person has opened are not sealed by us: the phone's disk encryption covers them while it is locked. A phone with no working key store runs unsealed |
| The keyboard or a password filler keeps the words or a link line | every box asks not to be filled or learned from | a keyboard that ignores the request, or records what is typed. Choose a keyboard you trust |
| Someone takes a picture of the words or a code from the screen list or a screen share | secret screens ask Android not to be captured or shown in the recent apps | a second camera. Computers have no such switch |
| Something else on the phone or the network learns what a person does | `scripts/privacy-test.py` runs a circle of two devices and fails if any packet goes anywhere but the other device (or a 32 byte hub question on the local network), or if a name, a record or a secret is on the wire in the clear | it watches our programs, not Android or the computer itself (G-683) |
| A changed app is installed | Android accepts an update only with the same signing key. Releases of the command are signed objects (ADR-0033, ADR-0044) | the first install, and lab builds of the desktop app that are not signed |
| A circle app from a stranger sends the records it sees somewhere | a sealed app (ADR-0068) runs in a web worker, which has no window: no WebRTC, links or navigation, and its page policy allows nothing but its own server. It cannot reach the network on any engine tried | a web page app can (WebRTC, G-666), so the app says so before one is added. A browser fault. Firefox and Safari not run (G-848) |
| Someone on the same Wi-Fi, or who photographs the pairing code, joins or listens (pairing is pull request 111, ADR-0053) | the code holds a 32 byte secret, lives ten minutes, serves one device and burns after ten wrong callers. Nothing is written until the admin approves and the new device says the 16 digit check number matches | a person who is shown a stranger's code can still accept that invitation |

## Post-quantum, channel by channel

A recorder can keep sealed traffic today and try to open it when a large
quantum computer exists. Where each part stands:

| Part | Against a later quantum computer |
|------|----------------------------------|
| Records and kept files | safe: symmetric sealing with 256 bit keys (ADR-0019) |
| Epoch keys sent to members, the recovery pointer, invite codes | safe for suite 2 devices: X-Wing (ML-KEM-768 and X25519). A suite 1 member stays on X25519 (G-071) |
| Checkpoints | safe for a partner who pinned the signer: ML-DSA-65 |
| Entry signatures | **not** safe: Ed25519. A forger could sign new entries, but cannot move history a partner holds with a pinned checkpoint (G-063) |
| Recovery words | safe in practice: 88 bits, each guess through a 64 MiB hash (ADR-0019) |
| The hub road on the local network | safe while the link secret stays secret. It is mixed in before the first key (ADR-0023). Change it after a removal (ADR-0043) |
| The road to a public hub | safe: an X-Wing hello as well as the secret (ADR-0056). The hub's own key does not rotate (G-598) |
| Pairing by a scanned code | safe unless the code was photographed: the 32 byte secret is symmetric. Even then the circle keys inside are X-Wing sealed, and the keeper's link secret is what leaks |
| The device key on the disk | safe: AES-256-GCM in the Android Keystore, or the computer's key store |
| The discovery question | carries nothing to open. Its check is a keyed hash |

The honest gap is signatures. Signing every entry with a lattice key would add
about 2.4 KB to each record, which a person paying for data by the byte should
not carry yet. The weekly checkpoint covers history instead.

## The weakest point to say out loud

A web app delivered from a free host trusts that host on every first load. If
the host is compromised, it can serve code that reads decrypted data in the
page. Mitigations, in order of strength:

1. Install to the home screen and update only on an explicit action.
2. Sign the bundle with a release key and have the service worker refuse unsigned updates (milestone M5).
3. Keep the bundle small and build it reproducibly so anyone can check a published hash.
4. Mirror the bundle on a second host and compare hashes.

None of these protects the very first install. The honest line for users is:
install from a link you got from a person you trust.

## What each party sees, as a contract

This table is the contract for S55. If the code starts leaking more, either the
code or this table is wrong.

| Party | Sees |
|-------|------|
| Static host | requests for the app's files |
| Blind store | object names (random-looking tags and hex ranges), sizes, times, connecting addresses |
| Relay | encrypted frames, device ids of both ends, times, sizes |
| Another circle's member | nothing |

## Reporting

A `SECURITY.md` with a contact route is written at M0 before the repository is
public. Until then the repository stays private.

## Data protection

Records about people (workers, customers) are personal data. Uganda's Data
Protection and Privacy Act, 2019 applies to some of this, including rights to
correct and to erase. Append-only history sits awkwardly with erasure. The
tentative answer is a redaction entry that hides a value for readers and a
rotation that drops old keys for devices that sync again. Get local legal
advice before storing customer records (Q8). This is not legal advice.
