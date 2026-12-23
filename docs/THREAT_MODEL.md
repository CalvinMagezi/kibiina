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
