# 01. Keys and identity

Status: proposed. Algorithm choices are the defaults the spike should confirm.
Use audited implementations only. Do not write primitives.

## Keys

| Key | Type | Lives | Purpose |
|-----|------|-------|---------|
| device signing key | Ed25519 | on one device, never copied | Signs every entry that device writes. Its public half is the device id |
| device agreement key | X25519 | on one device | Lets others seal an epoch key to this device |
| epoch key | 32 random bytes | on every member, per epoch | Seals payloads with XChaCha20-Poly1305 |
| recovery key pair | Ed25519 and X25519 | derived from the recovery words | A member flagged `recovery`, used only to admit a new device after loss |

## Rules

1. Keys are generated on the device that will hold them, from the platform's secure random source.
2. A device key MUST NOT be exported, backed up or copied to another device. Restoring a backup of a device's disk onto a second device creates two devices with one key, which breaks I2 (see fork handling in 03). The restore path always creates a new device key and re-admits it (06).
3. The epoch key is the only symmetric key that protects payloads. It is sealed to each member's agreement key when shared, with a sealed box: an ephemeral X25519 key and XSalsa20-Poly1305, the libsodium `crypto_box_seal` construction (ADR-0006). A new member cannot open the `member.add` that admits it, since that entry is sealed under a key it lacks. Its first key arrives with the invite, outside the log (G-021).
4. Every hash and every key derivation uses a domain label from the table below. A value made for one purpose MUST never verify for another.
5. **Suite ids (ADR-0019).** Every public agreement key on the wire is 33 bytes: one suite byte, then the key. Every sealed box starts with one suite byte, then the box. Suite 1 is the X25519 sealed box described in rule 3, and it is the only suite today. A reader MUST NOT guess at a suite it does not know: a control payload that names one cannot be decoded, so the entry is judged invalid under rule 5 of spec 02 and kept as evidence, and a sealed box that names one does not open. The suite byte is not secret and does not authenticate itself. Changing it only makes a box fail to open. A later suite (a hybrid with ML-KEM, ADR-0019 point 2) adds a number and a wire length. It does not change the entry header again.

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
| `circle/v0/recovery-locate` | Where a blank device looks for the recovery pointer |
| `circle/v0/recovery-keys` | Deriving the recovery key pair. The Argon2id salt, and with `/sign` and `/agree` the two HKDF info strings |
| `circle/v0/blob-key` | Per-blob encryption key, nonces, content hash and the blob directory tag (spec 07) |
| `circle/v0/blob-chunk` | The name of a sealed blob chunk |
| `circle/v0/checkpoint` | Checkpoint hash |
| `circle/v0/invite-check` | Four-byte check on request and invite codes (typo detection, not security) |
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
| Browser and installed PWA | IndexedDB. WebCrypto cannot hold a portable Ed25519 key everywhere, so signing runs in WebAssembly | Any script on the origin can read it. A stolen unlocked iPad exposes it. Mitigation: removal by an admin (02) |

This is a real gap and is tracked as G-001 in `docs/GAPS.md` (to be opened by the first session that touches key storage).

## Identity is not a person

A device id names hardware plus an install. People are attached by a label an
admin writes in the control log ("farm iPad", "a relative's phone"). The label is
human text and carries no authority. Authority comes only from the control log.
