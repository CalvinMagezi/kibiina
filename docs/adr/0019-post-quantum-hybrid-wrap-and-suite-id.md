# ADR-0019: Post-quantum: a suite id now, a hybrid key wrap, and signed checkpoints that last

Status: **points 1, 2 and 3 built (2026-12-05).**
The maintainer said yes to the suite id, and said a request code that travels as
a file or a QR is acceptable (answers to the two questions at the end). Point 2
(the hybrid wrap) was built next, on `libcrux-ml-kem` as the maintainer chose,
and point 3 (signed checkpoints) after it. Both are described at the end. Written after reading the specs and the code that seals keys
(`kibiina-crypto`, `kibiina-node::recover`).
Where it differs from G-054 (explainer page) or G-059 (lab branch), this is the
more exact reading, and those rows should point here.

## Context

A circle's history is kept on stores we do not trust, for years, and a store
never deletes. Anyone who copies a store today keeps the copy. If a large
quantum computer arrives later, they can try to open it then. This is "keep it
now, open it later". It matters for a farm's records, a family's money and later
for staff and customer data (Q8).

What a quantum computer changes, part by part:

| Part | Today | Against a quantum computer |
|------|-------|----------------------------|
| Entries: XChaCha20-Poly1305, 256-bit keys | sealed under the epoch key | Search halves the strength to about 128 bits. Fine |
| Hashes: SHA-256, domain labels | ids, tags, checkpoints | About 85 bits for collisions in theory. Fine |
| Device signatures: Ed25519 | every entry | Broken once such a machine exists. Only matters for forging from then on, not for old recordings |
| Key wrap: X25519 sealed box | epoch keys to members, invite codes, the recovery pointer | Broken. This is the exposed part |
| Recovery words: 88 bits, Argon2id | derives an Ed25519 and an X25519 key | Words stay strong (searching 2^88 through a 64 MiB hash is not practical). The public keys made from them do not |

### What the store alone can and cannot do

I traced where the sealed boxes sit, because the first reading ("the store holds
boxes, so a copy is enough") is not quite right.

- The boxes that hand epoch keys to members (`member.add`, `epoch.rotate`) are payloads of control entries, and those entries are sealed under the epoch key. A store copy shows only ciphertext. The box is **inside** the symmetric layer.
- The recovery pointer (`<tag>/<epoch>.ptr`) is a sealed box **in the clear**, but the key it is sealed to is not public to the store: the store sees only a 16-byte hash of it (the tag). Breaking X25519 needs the public key, and a hash cannot be reversed by a quantum computer either.

So a stranger with only a store copy is not the main case. The real cases are
people and things that already know some keys:

| # | Who | What they hold | What a quantum computer gives them | Gap |
|---|-----|----------------|------------------------------------|-----|
| 1 | A removed member, or whoever has a lost or stolen device | The old epoch key, so they can read the `epoch.rotate` entry, which is sealed under the **old** key (`recover.rs`, `remove`). It holds the new key boxed to each remaining member's public agreement key, which `member.add` also shows them | They open the boxes, get the next epoch key, read the next rotation, and so on. **Removal stops working**, which is the defence the threat model relies on for a lost iPad (S52) | G-061 |
| 2 | The same people | The recovery member's public agreement key, which every member sees in the log. The pointer is kept current by any device and holds every epoch key so far | With a store copy they open the pointer and get every key, including ones made after they were removed | G-062 |
| 3 | Anyone who recorded a join | The request code (public agreement key) and the invite code (epoch keys boxed to it), both sent through a chat app that keeps them | They open the keys later and, with a store copy, read everything that member could read | G-062 |
| 4 | Anyone, after such a machine exists | Public keys in the log | Forge a device's entries or a checkpoint, and rewrite history in a store they control. Old recordings stay safe, but the promise "nothing was rewritten" ends | G-063 |

Cases 1 and 2 are the sharp ones: they undo the one thing the design says about a
lost device. They need a quantum computer, so they are not urgent for the pilot.
They are urgent to **decide**, because of the next point.

### Why now

ADR-0007 says no data that matters is in a circle yet. Changing a wire format
costs almost nothing today (one reader, no resident data, 24 conformance
vectors). After the farm has a year of history, every format change needs a
second reader for the old format, forever (ADR-0007, point 4). A suite id that
costs a byte now buys the right to change the wrap later.

## Decision (proposed)

1. **Put a suite id in the format now** (spec 01, 02, 06). One byte on the things that name an algorithm: the agreement key in `member.add` and `circle.create`, the sealed boxes, the pointer, the invite code, and the checkpoint. Suite 1 is what exists today. Readers must refuse an unknown suite with a plain message and keep the entry as evidence (like ADR-0012), never guess. Cost: about 1 byte per key and box. Risk: low. This is the part to do whatever else is decided.
2. **A hybrid key wrap as suite 2.** Every sealed box becomes two boxes that must both open: X25519 as now, plus ML-KEM-768 (FIPS 203). The wrap key is a hash of both shared secrets and both ciphertexts, so breaking one primitive is not enough, and a flaw in the new one cannot make us weaker than today. Used for `member.add`, `epoch.rotate`, invite codes and the pointer.
   - **The recovery member's ML-KEM key is made from the words**, not drawn at random. ML-KEM key generation takes a 64-byte seed, so the same HKDF step that gives the Ed25519 and X25519 keys gives this seed. A pointer sealed to the public half can still be written by any admin and opened only with the words (the property ADR-0014 point 3 needs).
   - **Sizes.** An ML-KEM-768 public key is 1,184 bytes and a ciphertext is 1,088. Wraps happen once per member per key change, never per entry, so a rotation for ten members is about 11 KB, once. The 256-byte entry budget is not touched. The **request code** is the hard part: 1,184 bytes does not fit a code a person types. It travels as a file or a QR (a QR holds about 2,900 bytes), or the code carries a 32-byte hash and the key is fetched from the store. This is the cost for the people this is for, and it needs a try on a cheap phone before the format is fixed.
   - **Library.** Hard rule 1 allows audited standard constructions only. Candidates: `libcrux-ml-kem` (formally verified, used by others for this purpose) and RustCrypto's `ml-kem` (pure Rust, newer, check its review state). Decide with the WebAssembly size next to it (ADR-0015 measured 515 KB; each candidate must be measured), and record the choice in ADR-0006. Deterministic key generation from a seed must be exposed by the one chosen.
3. **Signed checkpoints that last.** Per-entry signatures stay Ed25519: a lattice signature is 2,420 bytes (ML-DSA-44) and would multiply the cost of every record. Instead a **checkpoint** (spec 08), written rarely, carries a second signature from the admin with ML-DSA-44 or SLH-DSA, over the heads of every log. After a quantum computer exists, a forger can make new Ed25519 signatures but cannot move a checkpoint that was already signed with the lattice or hash signature. Cost: about 2.4 KB per checkpoint, once a week at most. Same library question as above.
4. **Do not do** a post-quantum signature on every entry, a post-quantum transport (there is none, the transport is a blind store), or any home-made scheme. If a standard does not fit, we wait.
5. **Order.** (a) Suite id, with the format change and new vectors. (b) Measure: ML-KEM size in the wasm build, time on the cheapest phone, request code over chat and QR on the iPad. (c) Hybrid wrap and the pointer. (d) Signed checkpoints. Each step is its own pull request and ends with the second reader (`conformance/check_vectors.py`) able to read the new vectors, or a note on why it cannot (G-017).

## Consequences

- Removal keeps its promise against a future quantum computer, if (b) shows it is affordable.
- The code for invites, pointers and removal gets a second path to test. S52 (lost device) and S25 (pointer) get a variant for each suite.
- The request code gets bigger. If the cheap-phone try shows people cannot pass it, the fallback is a short code plus the key by file or QR, and that is a plain-words problem, not a protocol one.
- A circle made today stays readable. A suite-1 circle can move to suite 2 by a rotation (`epoch.rotate` in suite 2 re-wraps every key), which is a button for an admin, not a migration.

## What would make us revisit

- A review of the threat model says the cases above are below the bar for this layer. Then do point 1 only and note the rest as accepted (G-061 to G-063).
- No audited ML-KEM implementation fits the browser size or the cheap phone. Then the symmetric alternative is worth a design: every member holds a long-lived secret given at join, and a rotation seals the new key under it with the AEAD we already have (no new primitive, 48 bytes per member). It fixes case 1 but not cases 2 and 3, and it moves the problem to the join.
- NIST or the CFRG change guidance on hybrids before we ship.

## Questions for the maintainer

1. Yes to point 1 now, and a yes or a hold on points 2 and 3?
2. Is a request code that must be a file or a QR acceptable for staff on cheap phones? (Q25 says personal phones and some shared tablets.)

## Answers and what was built (2026-12-05)

1. Yes to point 1 now. Points 2 and 3 stay proposed and go in their own pull requests.
2. A request code that must travel as a file or a QR is acceptable.

Point 1 as built (format version 1):

- `kibiina-core::suite`: suite 1 is the X25519 sealed box. An agreement key is 33 bytes on the wire (suite byte, key). Internal types stay 32 bytes.
- The control payloads `circle.create`, `member.add` and `recovery.replace`, and the request code, carry the 33 byte form. An unknown suite, or the old bare 32 byte key, cannot be decoded (`UnknownSuite`, `BadEncoding`).
- `SealedBoxes::seal_to` puts the suite byte first and `open_sealed` refuses any other. That covers `member.add`, `epoch.rotate`, the invite code and the recovery pointer with one change.
- The header's `v` is now 1. Format 0 had no suite ids. It is **not read** (ADR-0007, point 4 exception: no data that matters exists, so a reader for it would carry weight for nobody). Its vectors are not kept as files: they stay in git history as they were at commit `477768a`, never edited. (A frozen copy in the tree would need a new path in the secret-scan allowlist, which a pull request may not change for itself. Add one if a later bump wants frozen copies beside the new set.) A circle made on an earlier build must be made again.
- The domain labels keep `v0`. It names the protocol family, not the format version (spec 01).
- The invite code and the checkpoint code were not given their own suite byte. The invite holds sealed boxes, which carry one. The checkpoint code (spec 08) changes with point 3, when its signature scheme changes.
- Vectors V025 (unknown suite, bare key) and V026 (sealed box suite byte) are new. The second reader checks V025 fully and V026 up to the box itself.

## Measurement for point 2: ML-KEM-768 in WebAssembly (2026-12-05)

A throwaway crate outside the workspace, built with the same `wasm` profile as
the browser build (size-optimised, LTO, panic abort), three functions each:
key generation from a 64 byte seed, encapsulate, decapsulate. Timed in Node 22
on a server core (Xeon, 2.1 GHz), 200 runs each. The cost is the whole module,
which includes a little glue and the SHA-3 code that the real build would share
with nothing else, so treat the sizes as an upper bound.

| Library | Module, raw | Gzip level 9 | Keygen | Encapsulate | Decapsulate |
|---------|-------------|--------------|--------|-------------|-------------|
| RustCrypto `ml-kem` 0.3.4 | 42,468 bytes | 17,840 bytes | 0.34 ms | 0.40 ms | 0.98 ms |
| `libcrux-ml-kem` 0.0.12 (portable) | 87,787 bytes | 26,415 bytes | 0.32 ms | 0.34 ms | 0.68 ms |

Against the browser build (514,610 bytes, 202,008 gzipped): +8% raw and +9%
gzipped for `ml-kem`, +17% raw and +13% gzipped for `libcrux`. A 4x slower
phone is still about 4 ms per decapsulation, so time is not the cost. Size is
the cost, and it is small next to the 515 KB already sent once and then cached.

Both libraries produce **identical bytes** from the same seed and the same
message (public key 1,184 bytes, ciphertext 1,088 bytes), and each opens the
other's ciphertext. So a circle does not depend on the library, and we can
change the choice later without a format change.

What decides the choice is review state, not size. The `ml-kem` README says
plainly that it "has never been independently audited". Hard rule 1 and
ADR-0006 want audited implementations. `libcrux-ml-kem` is formally verified
by its authors and used by others for this purpose, but I did not read its
audit reports, so that must be checked before it is adopted. The recommendation
for the hybrid wrap pull request is `libcrux-ml-kem`, for +45 KB, unless the
review check says otherwise. The seed API (`from_seed`, 64 bytes) exists in both,
which is what lets the recovery member's ML-KEM key come from the eight words.
Not measured: a real cheap phone, and the request code as a QR on the iPad
(Lab 0).

## The hybrid wrap as built (2026-12-05)

Point 2 is suite 2 in the format. Spec 01 has the byte layouts, ADR-0006 the crates.

- **X-Wing, not a design of ours.** X25519 and ML-KEM-768 joined by SHA3-256, as in draft-connolly-cfrg-xwing-kem. The draft's three test vectors pass byte for byte (V027, `crates/kibiina-crypto/tests/xwing.rs`), so we agree with other implementations of the standard. Our only addition is framing: the box key is `H("circle/v0/wrap-key", ss)` and the box is XChaCha20-Poly1305 with the suite byte and both ciphertexts as associated data.
- **One secret, two suites.** The 32 byte agreement secret is the X-Wing secret key, so nothing about key storage changes (`profile.rs`, IndexedDB and the recovery derivation all still hold 32 bytes). The public key is what grows, to 1,217 bytes.
- **The recovery key comes from the words.** The recovery agreement secret is already derived from the eight words (ADR-0014), so its ML-KEM key is too. Any device can still write a pointer, and only the words open it.
- **New devices make suite 2.** Suite 1 is still read and written, so a circle can hold both. A box is sealed under the suite of the member it is for.
- **What this closes.** Cases 1 to 3 of the table above: the `epoch.rotate` boxes that a removed member or a stolen device can read, the recovery pointer, and recorded invite codes now need both a quantum computer and a break of ML-KEM. For a circle made of suite 2 devices, that is every box. A circle with a suite 1 member is only as strong as that member's boxes. **There is no migration button yet** (G-071): moving a suite 1 member to suite 2 means removing and re-adding the device. Case 4 (forged signatures) is point 3, not done.
- **Cost, measured.** Browser build (WebAssembly, `--profile wasm`): from 533,652 to 640,278 bytes (+106,626, +20%), gzipped from 208,438 to 235,096 (+26,658, +13%). Per member, a sealed epoch key grows from 81 to 1,193 bytes, and a public key from 33 to 1,217. The genesis entry, written once, is about 5 KB larger. The per-entry overhead in a segment is unchanged (132 bytes added to a 100 byte payload, S47). Time is under 1 ms per operation on a server core (see above).
- **The request code is long.** About 2,400 characters. `kibiina request --out file` writes it to a file and `invite @file` and `join @file` read one, so it travels as an attachment. A QR code is not built, and neither a file nor a QR has been tried on a cheap phone or the iPad (G-072, Lab 0).
- **Review state.** `libcrux-ml-kem` is formally verified by its authors and the X-Wing vectors pass. A person must still read its audit reports before any release that uses it (G-070).

## Signed checkpoints as built (2026-12-05)

Point 3 is in spec 08. What differs from the proposal above:

- **ML-DSA-65, not 44.** The ADR sized ML-DSA-44 (2,420 byte signature). 65 is category 3, the same level as ML-KEM-768 in the wrap, and the extra 900 bytes cost nothing for something made once a week. It is `libcrux-ml-dsa`, the same vendor as `libcrux-ml-kem`, so the one audit review (G-070) covers both. Public key 1,952 bytes, signature 3,309. RustCrypto's `ml-dsa` agrees with it in a test (dev dependency only, not audited, never shipped).
- **No new secret.** The ML-DSA key is made from a labelled hash of the device's signing seed, so nothing changes in key storage or in a restore.
- **A pin is needed.** The proposal said a second signature "cannot be moved once signed". That holds for a partner who already holds the checkpoint. For a partner who meets the circle later, a forger could bring a checkpoint under a key of their own. So the partner keeps the fingerprint of the first key and checks later checkpoints against it (`kibiina verify --pin`). This is trust on first use, with the strength of the first meeting. Where a stronger anchor exists (a printed card, a published root) it can carry the fingerprint.
- **Optional in the browser build.** ML-DSA adds about 167 KB to a standalone WebAssembly module, and the saving from shared code is not enough to justify that for a signature the browser seldom makes. The `pq-checkpoint` feature of `kibiina-node` (default on for the command line) turns it on. Browser checkpoints carry no second signature, and a browser that is handed one reports `unchecked`, never good. Turn it on when a browser consumer needs durable checkpoints (G-073).
- **Cost.** A checkpoint code is about 10,500 characters instead of about 350, and travels as a file. Signing takes under 3 ms and checking about 1 ms on a server core (Node, WebAssembly, ML-DSA-65). Nothing changes for entries.
- **What this does not fix.** Entry signatures stay Ed25519: forging a device's entries after a quantum computer exists is still possible, but it can no longer be passed off to a partner who holds a pinned checkpoint, because the history they hold would not match. That is the claim this closes (G-063). It does not protect a partner with no pin.
