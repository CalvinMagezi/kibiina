# Prior art

What already exists on GitHub and elsewhere, checked on 2026-12-01 against our
actual situation (ADR-0007): an internal tool for the estate, run by a small
team, on devices we already own, with cheap Android phones and an iPad as the
hardest clients, and no server we must run.

Facts below (stars, licences, dates) come from the GitHub, docs.rs and project
pages read that day. A star count is a rough signal, not a verdict. Where a fact
could not be confirmed it says so. This is a sample of a large field, not a
complete survey.

## Bottom line

1. **Nothing we found does the whole job.** No project combines per-device signed logs, roles with removal and key rotation, recovery from words with a tested restore, a folder or Drive as the only backend, and a browser build that works on an iPad. That combination is what we are writing, and it stays small.
2. **We should not build everything.** Four pieces are better borrowed than written: the direct device-to-device road (iroh), the storage drivers for Drive, WebDAV and S3 (Apache OpenDAL), the estate's hub-tier store later (Garage), and the group permission and group encryption designs (p2panda, Keyhive).
3. **Two big ideas to steal, not code to take.** Delta Chat shows that email and any chat can be a road for an offline-first Rust core that already runs on cheap Android phones. Ink & Switch's Subduction shows how to sync encrypted history by comparing hashes, without a server reading anything.
4. **Two things we had planned to look at, dropped.** cr-sqlite cannot give signed, attributable history, so it fails the "prove the numbers were not rewritten" test. OpenMLS assumes an ordering server for group changes, which we do not have.
5. **The spike in ADR-0003 is reshaped** (see the end): p2panda against our minimal log, with iroh and OpenDAL as components in both, and Evolu kept as the fall-back if we ever fold the whole thing back.

## How each was judged

| Test | Why it matters to us |
|------|----------------------|
| Runs on cheap Android and an iPad browser | The farm manager and staff hold these |
| Works with no internet, on a local network or by file | The estate and the farm have patchy connections |
| No server we must run | Servers become a second job |
| Signed, attributable history | An investor or auditor must trust the records |
| Members, roles and removal | Staff leave, phones are lost |
| Recovery from words, tested restore | The promise that makes people trust it |
| Can a spare laptop or a Drive folder be the store | ADR-0010, no purchases |
| Hours a week our team would spend keeping it alive | ADR-0007 kill criterion |
| Stable enough to build on | A moving API is a recurring cost |
| Licence fine for internal use | Copyleft is fine inside the estate, but not for code we link into ours |

## Verdicts at a glance

| Project | Language | What it is | Verdict for us |
|---------|----------|------------|----------------|
| iroh (n0) | Rust | Dial devices by key over QUIC, with relay fallback | **Adopt as the direct road**, behind our road trait |
| Apache OpenDAL | Rust | One API over folders, S3, WebDAV, SFTP, Google Drive and more | **Adopt as the driver** for every store that is not a plain folder |
| Garage | Rust | S3-compatible store for small, unreliable, self-run clusters | **Later**, as the estate hub tier. Not now |
| p2panda | Rust | Signed append-only logs, group permissions, group encryption, sync | **Spike seriously.** Closest in spirit. Pre-1.0 |
| Keyhive, Beelay, Subduction (Ink & Switch) | Rust | Local-first access control, encrypted sync | **Read and borrow.** Pre-alpha, unaudited |
| Delta Chat core and webxdc | Rust | Email-based messenger core, with mini apps that share state in a chat | **Study.** Proof of the roads idea at scale |
| Willow, Meadowcap, Sideloading | Rust, spec | Data model, capabilities, delivery by any means | **Read the specs.** Skip the code |
| SQLSync | Rust | SQLite with reducers and replication | **Borrow the reducer idea.** Skip the code |
| Graft | Rust | Page-level replication of SQLite to object storage | **Watch.** Alpha. Maybe for big read-only data later |
| cr-sqlite | Rust, C | CRDT merge inside SQLite | **Skip** for the core |
| Automerge | Rust | CRDT documents, now adding Keyhive encryption | **Skip** for now. Right tool for shared documents, not for our log |
| OpenMLS | Rust | Group key agreement (RFC 9420) | **Skip** for epoch keys. Assumes a server that orders changes |
| rustic | Rust | Encrypted deduplicated backups in the restic format | **Borrow ideas.** Maybe a later outer backup |
| Evolu | TypeScript | Local-first SQLite, encrypted sync, 12 word mnemonic | **Keep as the fall-back option.** Checked earlier, not rechecked today |
| bothy, efema, ZamSync, synchole, eidetica | Rust | Young one-person projects in our space | **Skim for ideas.** None safe to adopt |

## The ones that matter, in detail

### iroh (n0-computer)

- Rust. Apache-2.0 or MIT. **1.0 was released on 2026-06-15, with 1.0.1 on 2026-06-29.** The wire protocol and the language APIs are declared stable, so a v1 endpoint talks to any other v1 endpoint. Official Kotlin, Swift, Python and Node bindings. The project says it builds for WebAssembly and runs in the browser, and 1.0.1 includes Android compatibility fixes.
- Why it matters: this was the moving target we were wary of in ADR-0003. It no longer is, at least for the transport. A phone with the Kotlin binding can reach the hub directly. The Subduction command line shows an `--iroh-direct-only` mode meant for a local network with no relay, which is our "Wi-Fi with no internet" case.
- Cautions: the public relays run by n0 are rate limited and can change at any time, so we must not depend on them. Relay binaries are open source, and we would run our own on a server we already have if we need one. A browser build probably still needs a relay (our earlier reading, not confirmed today). The stability of iroh-blobs and iroh-docs is not stated on the 1.0 page: iroh-docs was at 0.98 in the sources I saw. So: use iroh as a transport only. Keep our own log and our own chunk format.
- Use: the Road trait gets an iroh implementation for hub, laptop and Kotlin shell. The PWA keeps using blind stores.

### Apache OpenDAL

- Rust. Apache project. One operator API over local folders, S3, WebDAV, SFTP, FTP and Google Drive, among others.
- Why it matters: our blind store contract is put, get, list. OpenDAL gives a driver for each place a store could live, so we write the contract once and avoid writing a Drive client.
- Found while checking: OpenDAL has a conditional write, `if_not_exists`, but only for services that advertise it, and it returns an error rather than ignore the condition. **Google Drive allows two files with the same name**, and OpenDAL's Drive code works around that by looking up the file first. So `put_if_absent` is not atomic on Drive (gap G-011). Our names are content derived, so two writers racing write the same bytes, but a mismatch must be treated as evidence of a fork, not silently overwritten.

### p2panda

- Rust. Apache-2.0 or MIT. 568 stars, 1,408 commits, 159 open issues, no releases listed on the page. It says plainly that APIs are unstable until 1.0.
- Crates that overlap our work: `p2panda-core` (signed log data types), `p2panda-sync` (sync for append-only logs), `p2panda-store`, `p2panda-auth` (group management with per-member permissions), `p2panda-encryption` (group encryption with post-compromise security), `p2panda-spaces` (data encryption for multi-device groups), `p2panda-blobs`. Experimental bindings through UniFFI.
- Why it matters: it is the project closest to our thinking. The README says it is broadcast-only at heart and names shortwave, packet radio, Bluetooth Low Energy, LoRa and a USB stick as transports. That is our "any road" idea, from people who have thought about it for years.
- Cautions: Android and WebAssembly support for the current crates is not stated on the page (an older Android app, Meli, and the older `p2panda-rs` with WebAssembly bindings exist, and the older library was AGPL). Pre-1.0 means a rewrite risk. Its group model may not give us the "pinned last accepted entry" rule for removal.
- Use: the main subject of the spike. Measure it against our minimal log (see the end).

### Keyhive, Beelay and Subduction (Ink & Switch)

- Rust, Apache-2.0. Keyhive 248 stars. Keyhive says it is pre-alpha, unaudited, and "DO NOT use this release in production". Subduction is marked an early release preview with an unstable API. Automerge's July 2026 notes say work continues to bring Keyhive end to end encryption into automerge-repo.
- Why it matters: these are research answers to our two hardest problems. Keyhive: who may read what after a member is removed, with no central authority (convergent capabilities and a group key scheme called BeeKEM). Subduction: sync encrypted history between peers, comparing content hashes and fingerprints, so the party in the middle cannot read anything. Our spec 04 and 06 should be read against both.
- Use: read their lab notes before we freeze spec 02 and 04. Do not depend on the code.

### Garage (Deuxfleurs)

- Rust. **AGPLv3.** An S3 compatible object store for small self-hosted, geo-distributed clusters, run in production by its authors since 2020. It copies whole objects to several nodes (no erasure coding) and aims to survive network failures, latency and disk failures. Docs.rs lists version 2.4.1.
- Facts that matter: no object versioning. Whether conditional writes (`If-None-Match`) work is not documented, so we must test it directly. No hardware minimum is stated. Examples of real clusters use three sites.
- Why it matters: the estate will have several hubs on different power and Wi-Fi. Garage is how several of them could act as one store. Not needed for the farm pilot, where a folder, a Drive folder and a USB disk are enough.
- Licence: fine for running inside the estate. We run it as a separate service and do not link it into our code.

### Delta Chat core and webxdc

- Rust core (`chatmail/core`): 949 stars, over 10,800 commits, used by the Android, iOS and desktop apps. Email transport (SMTP and IMAP), OpenPGP encryption, multi-device through iroh peer channels, and a group membership protocol that needs no server state. The licence was not shown on the page I read.
- webxdc: small HTML apps shared as a file in a chat. Each device runs its own copy, the app has no network access, and it shares state by sending updates through the chat. That is offline-first, with the chat as the only road.
- Why it matters: it proves, in the field and at scale, that a Rust core on cheap phones can sync over email and ordinary chat with no server of its own. It is the best evidence for the "any medium is a road" decision, and for writing a segment as a file that any chat can carry.
- Not a base for us: it is a messenger. It has no roles, no recovery from words and no restore test in our sense.

### Willow, Meadowcap and Sideloading

- `willow-rs` on GitHub **was archived on 2025-10-23** and moved to Codeberg. A crate called `willow25` is on docs.rs at version 0.5.0. `iroh-willow` is marked not released.
- Why it matters: the Sideloading spec describes eventually consistent data delivered by any means, a USB stick included, and Meadowcap describes capabilities that can be handed down. Both overlap our bundles and roles.
- Use: read the specs. The data model is namespaces and paths, not per-device logs, so we would not adopt the code.

## The rest, in a line each

- **SQLSync** (Apache-2.0, 2.9k stars): reducers over SQLite with optimistic writes. The idea of an app shipping a reducer is already in ADR-0008. I could not confirm recent releases: `sqlsync-reducer` 0.3.2 dates from January 2025.
- **Graft** (same author, Apache-2.0 or MIT, alpha, "contact the author before using in production"): replicates SQLite pages to object storage on demand. A possible later answer for large read-only data such as maps and surveys on phones.
- **cr-sqlite** (MIT, 3.8k stars): CRDT merge inside SQLite. It merges rows but does not give each change a signed author, encrypts nothing, and its build notes call for the Rust nightly toolchain. The last push I could confirm was October 2024, though one tracker showed newer activity. Dropped from the spike.
- **Automerge** (Rust core, 0.10.0 on crates.io in July 2026): excellent for shared documents and active. Our data is records in an audit trail, not documents.
- **OpenMLS** (RFC 9420): mature group key agreement with epochs. It needs something to put group changes in a single order, which is what a server does and what we lack. This is my reading of the design, not something I tested. For groups of a few dozen, admin-signed epoch keys sealed to each member (spec 02) are simpler.
- **rustic** (Apache-2.0 or MIT, restic format, OpenDAL backends, lock-free for many clients): worth borrowing the hot and cold repository split from. A candidate for a later outer backup of the whole store.
- **bothy** (Apache-2.0 or MIT, 2 stars, 24 commits, 0.2 on 2026-10-22): local SQLite, immutable files exchanged through the user's own Google Drive, XChaCha20-Poly1305 with an Argon2id wrapped key, conformance vectors, a Flutter demo. Very close to our Drive and immutable segment ideas, but a lost password cannot be recovered and the format may change before 1.0. One hour of reading is worth it.
- **efema** (MIT, a relay that orders sealed entries, single author, 0.11.0 on 2026-11-24): no access control or TLS yet.
- **ZamSync** (Rust, one developer, featured in This Week in Rust #656): write-ahead log replication with hybrid logical clocks and version vectors, mTLS, built around clinics on 2G links. Hub and spoke, not peer to peer. Its write-up on simulating a 2G link is useful for our lab.
- **synchole** (no releases, described as an architecture scaffold) and **eidetica** (many parts still marked TODO): too early.
- **Evolu** (TypeScript): checked earlier. Kept in the spike as the fall-back.

## What nobody has, which is our actual work

| Part | Closest existing | Gap |
|------|------------------|-----|
| Roles with a pinned cut-off for removed members, no server | p2panda-auth, Keyhive | Neither states the pin rule. Our spec 02 stays |
| Recovery from words and a restore test, with a health rule that counts places | none found | Ours |
| A folder, Drive folder or USB disk as the only store | bothy (young), restic-style repositories | Ours, with OpenDAL underneath |
| One small client that runs on a cheap Android and in an iPad browser | iroh (transport only), p2panda (unconfirmed) | Ours |
| Plain-words join flow for non-technical staff | none | Ours |

## What changes in our plan

1. **ADR-0003 spike**: p2panda against our minimal log, each tried with iroh as the road and OpenDAL as the store driver. Evolu stays as the fall-back reference. cr-sqlite is removed. iroh-docs is removed, because we use iroh for transport only.
2. **ADR-0010**: stores get an OpenDAL driver. Garage is named as the likely hub tier later.
3. **Spec reading list** before freezing specs 02, 04 and 06: Keyhive notebook, Subduction notes, Willow Sideloading, the p2panda auth design.
4. **Gaps**: G-011 to G-014 added to `docs/GAPS.md`.
5. **Lab**: L0-9 added (iroh with no internet).
6. **No change** to ADR-0007 to ADR-0009. If anything this supports them: the pieces worth borrowing are small, and the log, recovery and health stay ours.

## Sources

- https://github.com/p2panda/p2panda
- https://github.com/inkandswitch/keyhive and https://github.com/inkandswitch/subduction
- https://iroh.computer/blog/v1 and https://github.com/n0-computer/iroh
- https://opendal.apache.org/docs/specifications/conditional-operations/ and https://opendal.apache.org/docs/services/gdrive
- https://garagehq.deuxfleurs.fr/ and its S3 compatibility and goals pages
- https://github.com/chatmail/core and https://webxdc.org/docs
- https://github.com/earthstar-project/willow-rs and https://docs.rs/crate/willow25/0.5.0
- https://github.com/orbitinghail/sqlsync and https://github.com/orbitinghail/graft
- https://github.com/vlcn-io/cr-sqlite
- https://github.com/bothy-sync/bothy and https://docs.rs/crate/efema/0.3.0
- https://users.rust-lang.org/t/zamsync-offline-first-rust-sync-engine-for-low-connectivity-environments/140800
- https://automerge.org/blog/2026-july/
- https://rustic.cli.rs and https://github.com/rustic-rs/rustic
