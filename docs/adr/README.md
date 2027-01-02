# Architecture decision records

One short file per decision that someone will later ask "why". Number in order,
never renumber, never delete. A decision that changes gets a new record that
says it supersedes the old one.

| ADR | Title | Status |
|-----|-------|--------|
| 0001 | The name is Kibiina | accepted, checks pending |
| 0002 | Single-writer logs and no consensus | accepted |
| 0003 | Adopt before build: the spike | decided for M1 (minimal log), spike checks open |
| 0004 | Opaque payloads | accepted |
| 0005 | Pull-first transport through blind stores | accepted |
| 0006 | Crypto crates | accepted |
| 0007 | Internal first | accepted, points 3 and 5 superseded by 0011 |
| 0008 | The log is the truth, the database is a view | accepted, subject to spike numbers |
| 0009 | Rust core, a second reader later, no Go | accepted |
| 0010 | Any device we own can be a blind store | accepted |
| 0011 | Open source from the start | accepted |
| 0012 | Membership is judged by seq, in causal order, and never refuses at the door | accepted |
| 0013 | Join by code, bundles are store dumps, SQLite on native | accepted |
| 0014 | Recovery by eight words, a pointer in the store, a test that writes nothing | accepted |
| 0015 | The browser build: WebAssembly in memory, JavaScript for storage and network | accepted |
| 0016 | Photos of records: sealed on the device first, sent in the background | accepted |
| 0017 | Restore takes a numbered turn, and lost words can be replaced | accepted |
| 0018 | One explainer page, kept inside the repository | accepted, amends 0011 point 6 |
| 0019 | Post-quantum: a suite id now, a hybrid key wrap, signed checkpoints that last | points 1 and 2 accepted and built, point 3 proposed |
| 0020 | The explainer page may carry its own pictures and video | accepted, amends 0018 |
| 0021 | The hub: a blind store over HTTP, in the command, with proofs and no TLS stack | proposed |
| 0022 | A trusted snapshot for opening, and "safe" that counts honestly | proposed |
| 0023 | The hub's secure road: an encrypted channel, and a key for each device that follows the circle | proposed, amends 0021 |
| 0025 | Releases are signed with an offline key, and the installer checks it | proposed |
| 0030 | Two removals at once both hold, and a rotation heals what a race leaves | proposed, amends 0012 |
| 0031 | A key carry for members admitted mid change, and rotations that no clock can lose | proposed, amends 0030 |
| 0033 | A release is a signed object, and a pinned publisher decides who may publish | accepted, direction only |
| 0034 | Delivery by any road, an installer that switches in one step, and the app runs from the device's own storage | accepted, direction only |
| 0035 | What app delivery is for, what it will not do, and when we stop | accepted, direction only |
| 0036 | A file bigger than one blob is kept as parts and a manifest | accepted |
| 0037 | Retiring old versions of kept files from a store you own | accepted |
| 0038 | The recovery member lists a restored device on the hub | proposed |
| 0039 | A bad or locked entry blocks nothing, and every key is named and can be found | proposed, amends 0030 and 0031 |
| 0040 | A listing comes in pages, one question says what is new, and each place has its own notes | proposed |
| 0041 | An overtaken restore sends nothing, a restore can be run again, and a person can take over a dead one | proposed, amends 0017 |
| 0042 | A wrong clock must not decide which version is the latest | accepted |
| 0043 | Change the hub's secret after a removal, and keep the lattice KEM for later | accepted, amends 0023 |
| 0044 | A sleeping next key, so a lost or stolen publisher key is not the end | accepted, built, amends 0033 |
| 0045 | Give each device a share of the hub, and never turn records away for pictures | accepted |
| 0046 | Keys in the browser are locked with a key that cannot be exported | accepted, amends 0015 |
| 0047 | The hub slows a wrong try and shuts nobody out, takes a short owner number, and lets an admin raise a level | proposed |
| 0048 | An update that fails safely | proposed |
| 0049 | Kept files: old versions, changes made apart, and a sweep that does not trust dates | accepted |
| 0050 | Our own Kibiina app for Android, Windows and macOS | accepted |
| 0051 | The engine as a service: one owner of a home, JSON lines, cancel, back off, a sealed device key | proposed |
| 0052 | A hub that changed its address is found again, with no typing | proposed, amends 0021 and 0023 |
| 0053 | Pairing by a scanned code: a short lived secret on screen, two people's yes, then keys and records over the room's network | proposed |
| 0054 | The Android shell: supervised engine, sealed device secret, staying alive | proposed |
| 0055 | The desktop shell: tray and window processes, engine inside, the system key store | proposed |
| 0056 | A hub on the open internet: a post-quantum hello, a waiting room, and one command to run it | proposed, builds 0043's later step |
| 0057 | Installers, and updates only our publisher can make | proposed, carries out T12, builds on 0033, 0044 and 0060 |
| 0058 | Circle apps inside the Kibiina app: a box, a records bridge, admin vouch and stop | proposed, adds to 0033 to 0035 and 0048 |
| 0059 | Private files on Windows: a list of their own, set with the tools Windows ships | accepted |
| 0060 | The publisher key file is locked with a passphrase | accepted |
| 0061 | A guard worker in the browser that only runs whole, signed releases | proposed, amends 0015 and 0034 |
| 0062 | A browser and a hub on the same network | proposed, nothing built |
| 0063 | A second signer for app releases | proposed, adds to 0033 and 0044 |
| 0065 | A carried file can bring a device back | accepted |
| 0066 | Say when a newer build wrote something | accepted |
| 0067 | An admin can hand the publisher's fingerprint to the circle | accepted, adds to 0033 |
| 0068 | Sealed circle apps run where there is no window | accepted, adds to 0058 |
| 0069 | Photos on records from the app | accepted, follows 0016 |
| 0070 | Serving a website to strangers, behind a forwarder on the same machine | proposed, adds to 0034 |

Format: Context, Decision, Consequences, and what would make us revisit.
| 0071 | A database is kept as snapshots with one home, which a person moves | proposed, built on 0036 |
| 0072 | A program can let a device in, and never sees the hub's secret | proposed, built on 0013 |
| 0073 | Data beside a photo on a record | proposed, built on 0069 |
| 0074 | Kept folders can have names, and a prune removes only what the folder had | accepted, builds on 0036 and 0049 |
| 0075 | Say what is known about a copy, and nothing more | accepted, builds on 0012, 0036 and 0072 |
