# ADR-0019: Post-quantum: a suite id now, a hybrid key wrap, and signed checkpoints that last

Status: **proposed**, 2026-12-05. Needs the maintainer's yes, because it changes
the wire format (spec 01, 02, 06). Nothing here is built. Written after reading
the specs and the code that seals keys (`kibiina-crypto`, `kibiina-node::recover`).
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
