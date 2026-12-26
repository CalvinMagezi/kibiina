# 01. Keys and identity

Status: proposed. Algorithm choices are the defaults the spike should confirm.
Use audited implementations only. Do not write primitives.

## Keys

| Key | Type | Lives | Purpose |
|-----|------|-------|---------|
| device signing key | Ed25519 | on one device, never copied | Signs every entry that device writes. Its public half is the device id |
| device agreement key | X-Wing (X25519 and ML-KEM-768), suite 2. Suite 1 (X25519) is still read and written | on one device, made from one 32 byte secret | Lets others seal an epoch key to this device |
| epoch key | 32 random bytes | on every member, per epoch (an epoch has more than one after two admins rotate at once, 02, ADR-0030) | Seals payloads with XChaCha20-Poly1305 |
| recovery key pair | Ed25519 and X-Wing | derived from the recovery words | A member flagged `recovery`, used only to admit a new device after loss |

## Rules

1. Keys are generated on the device that will hold them, from the platform's secure random source.
2. A device key MUST NOT be exported, backed up or copied to another device. Restoring a backup of a device's disk onto a second device creates two devices with one key, which breaks I2 (see fork handling in 03). The restore path always creates a new device key and re-admits it (06).
3. The epoch key is the only symmetric key that protects payloads. It is sealed to each member's agreement key when shared, with a sealed box: an ephemeral X25519 key and XSalsa20-Poly1305, the libsodium `crypto_box_seal` construction (ADR-0006). A new member cannot open the `member.add` that admits it, since that entry is sealed under a key it lacks. Its first key arrives with the invite, outside the log (G-021).
4. Every hash and every key derivation uses a domain label from the table below. A value made for one purpose MUST never verify for another.
5. **Suite ids (ADR-0019).** Every public agreement key on the wire starts with one suite byte, and so does every sealed box. A reader MUST NOT guess at a suite it does not know: a control payload that names one, or gives a key of the wrong length for its suite, cannot be decoded, so the entry is judged invalid under rule 5 of spec 02 and kept as evidence, and a sealed box that names an unknown suite does not open. The suite byte is not secret and does not authenticate itself. A box is sealed under the suite of the member it is for, so one circle can hold members of both suites.

   | Suite | Public key on the wire | Sealed box |
   |-------|------------------------|------------|
   | 1, X25519 | `01` then the 32 byte X25519 key: 33 bytes | `01` then a libsodium `crypto_box_seal` box (rule 3) |
   | 2, X-Wing | `02`, then the ML-KEM-768 key (1,184 bytes), then the X25519 key (32): 1,217 bytes | `02`, ct_M (1,088), ct_X (32), a 24 byte nonce, then XChaCha20-Poly1305 of the plaintext. 1,193 bytes for a 32 byte key |

   **Suite 2 follows draft-connolly-cfrg-xwing-kem.** The device's 32 byte agreement secret is the X-Wing secret key. `SHAKE256(secret, 96 bytes)` gives the ML-KEM-768 seed (the first 64 bytes, `d` then `z`) and the X25519 secret (the last 32). Encapsulation draws a 64 byte `eseed`: the first 32 bytes are the ML-KEM message, the last 32 the ephemeral X25519 secret. The shared secret is `SHA3-256(ss_M || ss_X || ct_X || pk_X || 5c2e2f2f5e5c)`. Our framing on top: the box key is `H("circle/v0/wrap-key", ss)`, and the associated data is everything before the nonce (suite byte, ct_M, ct_X). Both halves must hold: breaking X25519 alone or ML-KEM alone does not open a box, and a flaw in ML-KEM cannot leave us weaker than suite 1. V027 holds the draft's own test vectors, V026 a box of each suite.

   Suite 1 uses the 32 byte secret as the X25519 secret directly. The two suites therefore do not share key material, though one secret serves both. A new device makes suite 2 keys. The recovery member's ML-KEM key comes from the eight words, because the secret does (spec 06, ADR-0014).

## Domain labels

The `v0` in a label names the protocol family. It is not the format version
(that is the `v` field of the entry header, spec 03), and it does not change
when the format version does. Changing a label would change every hash made
with it.

| Label | Used for |
|-------|----------|
| `circle/v0/entry-id` | Entry id |
| `circle/v0/header-sig` | Signature input |
| `circle/v0/circle-id` | Circle id from the genesis entry |
| `circle/v0/segment-tag` | Segment name tags |
| `circle/v0/recovery-locate` | Where a blank device looks for the recovery pointer. Over the whole public key with its suite byte |
| `circle/v0/wrap-key` | The key that seals a plaintext under a suite 2 shared secret |
| `circle/v0/checkpoint-pq-seed` | The seed of a device's ML-DSA checkpoint key, from its signing seed |
| `circle/v0/recovery-keys` | Deriving the recovery key pair. The Argon2id salt, and with `/sign` and `/agree` the two HKDF info strings |
| `circle/v0/blob-key` | Per-blob encryption key, nonces, content hash and the blob directory tag (spec 07) |
| `circle/v0/blob-chunk` | The name of a sealed blob chunk |
| `circle/v0/keep-big` | What identifies a file kept as parts: its size and each part's hash (ADR-0036, ADR-0071) |
| `circle/v0/db-cut` | The keyed table that says where a database dump is cut into parts (ADR-0071) |
| `circle/v0/checkpoint` | Checkpoint hash |
| `circle/v0/invite-check` | Four-byte check on request and invite codes (typo detection, not security) |
| `circle/v0/key-check` | The check that names an epoch key in a control entry (spec 02) |
| `circle/v0/key-drop` | The directory and file name of keys left for a member (spec 05) |
| `circle/v0/join-check` | The number two people compare before a device is let in (spec 02) |
| `circle/v0/state-hash` | Hash over the ids of the entries that count, in replay order, to compare two replicas |

Adding a label means editing this table in the same change.

## Hash framing

`H(label, part...)` is SHA-256 over: one byte, the label length; the label in
UTF-8; then for each part a four-byte big-endian length and the part. The label
is at most 255 bytes. Because every part is length-prefixed, `("ab", "c")` and
`("a", "bc")` hash differently, and because the label is first, a value made
under one label cannot match another. Signatures are Ed25519 over the label
`circle/v0/header-sig` followed directly by the 32-byte entry id (no length
prefix). Signatures are checked with the strict rules (no malleable signatures,
no small-order keys). The crates are in ADR-0006.

## Where secrets live, by platform

| Platform | Device key at rest | Known weakness |
|----------|--------------------|----------------|
| Native (laptop, phone) | Operating system keystore where one exists, else a file with owner-only permissions | A file is readable by anyone with the unlocked account |
| Browser and installed PWA | IndexedDB, locked with a non-extractable WebCrypto AES-256-GCM key in the same database (ADR-0046). WebCrypto cannot hold a portable Ed25519 key everywhere, so signing runs in WebAssembly | Any script on the origin can still open and use it. A stolen unlocked iPad exposes it. Assume a copied browser profile does too. Without a secure context it is not locked. Mitigation: removal by an admin (02) |

This is a real gap, narrowed by ADR-0046 and tracked as G-001 in `docs/GAPS.md`.

## Identity is not a person

A device id names hardware plus an install. People are attached by a label an
admin writes in the control log ("farm iPad", "a relative's phone"). The label is
human text and carries no authority. Authority comes only from the control log.
