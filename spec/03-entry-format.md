# 03. Entry format

Status: proposed. Conformance vectors (V001 to V009, V011 to V029) are
committed in `conformance/vectors/`, so the layout below is now pinned for
format version 1. A change is a new vector set and an ADR. Format version 0 had
no suite ids (ADR-0019). It was retired before any data that matters existed
(ADR-0007), so no reader is kept for it, and its vectors stay in git history, as they were at commit `477768a`. V010 (segment envelope) arrives with spec 05 in M3.

## Encoding

Entries use deterministic CBOR (RFC 8949, section 4.2): definite lengths,
smallest integer encoding, no floats, no tags. The same entry has exactly one
byte string, which is what gets hashed and signed. Only unsigned integers,
byte strings, text, null and arrays are used. There are no maps: fixed
positions mean fixed meaning, and no key bytes are paid for.

## Header

A CBOR array of 11 items, in this order. Version is first so a reader can
stop at a version it does not know.

| Position | Field | Type | Notes |
|----------|-------|------|-------|
| 0 | `v` | uint | Format version. 1 for now. A reader stops at any other value (check 1) |
| 1 | `circle` | 32 bytes | Circle id. Bound into the encryption too, so an entry cannot move circles |
| 2 | `author` | 32 bytes | Device id |
| 3 | `seq` | uint | Starts at 1, no gaps |
| 4 | `prev` | 32 bytes or null | Id of the author's previous entry. Null only at seq 1 |
| 5 | `epoch` | uint | Which epoch key sealed the payload |
| 6 | `class` | uint | 0 = control, 1 = data |
| 7 | `hlc` | array of 2 uints | Hybrid logical clock: wall ms, counter |
| 8 | `control_head` | 32 bytes or null | Newest control entry the author had seen. Null only in the genesis entry |
| 9 | `kind` | text | App-defined name such as `farm.milk_sale`. At most 64 bytes. Names that start with `kibiina.`, `keep.` or `app.` belong to Kibiina (ADR-0066): an app MUST NOT use them for its own records, and a replica that meets one it does not know SHOULD say that a newer build wrote it |
| 10 | `schema` | uint | App-defined payload version |

An entry on the wire is a CBOR array of three items: the header, the sealed
payload (24-byte nonce, then the ciphertext and 16-byte tag) and the 64-byte
signature. **The id is not sent.** It is derived from the header and ciphertext,
so it can never disagree with them. A sealed payload is capped at 1 MiB on the wire, so a payload is at most 1,048,536 bytes. The writer refuses a bigger one (G-132).

## Sealing

1. Payload is CBOR chosen by the app. The protocol treats it as opaque bytes.
2. A fresh 24-byte nonce is drawn from the secure random source.
3. `ciphertext = AEAD(epoch_key, nonce, aad = header_bytes, payload)`. The nonce travels in front of the ciphertext.
4. `ct_hash = H("circle/v0/entry-id" with the ciphertext)`.
5. `id = H("circle/v0/entry-id", header_bytes, ct_hash)`.
6. `signature = Sign(device_key, "circle/v0/header-sig" with id)`.

Because the header is the associated data, tampering with any header field
breaks decryption as well as the signature.

A header is authenticated, not hidden. Members can read it. Stores and relays
must not, so entries are only ever stored or sent in a sealed segment envelope
(05) or inside an encrypted channel (04).

H is SHA-256 unless the spike chooses BLAKE3. Whichever is chosen is fixed by
the vectors.

## Ingest checks, in order

A replica MUST run all of these. Checks 1 to 5 stop the entry being stored. Check 6 only decides whether it counts, and check 7 only whether it can be read.

1. Decode strictly. Reject unknown versions, oversize fields, non-canonical encodings. Decoding also derives the `id`.
2. `circle` matches the circle being synced.
3. The `id` matches the header and ciphertext. Entries from the wire satisfy this by construction, so a header changed after signing shows up as a bad signature (check 4). The check still guards entries handed over as in-memory values.
4. Verify the signature against `author`.
5. Check the chain: `seq` is next, `prev` equals the id of the stored entry at `seq - 1`. An entry at a known seq with a different id is a **fork**: keep the evidence, quarantine the author, tell the user (S27).
6. Judge membership and role (02): a verdict of valid, pending or invalid by author and seq, including the pin. This check never stops an entry being stored (ADR-0012). It decides whether the entry counts.
7. Open the payload under a key held for the entry's epoch. An epoch above 0 can have more than one key, because admins who each removed someone at the same time each wrote one (02, ADR-0030): the payload is tried under each. If no key is held, or it opens under none, the entry is stored and held as **pending** (S14). This check never refuses (ADR-0039): the signature says who wrote these bytes, and refusing them would leave a hole in the author's chain and let two replicas with different keys end with different logs. A payload that never opens is never shown, and a replica that holds every key of its epoch SHOULD tell the person. Vectors V019 and V020 pin this.

### What a replica keeps of entries that do not count

Check 6 never refuses, so on its own a removed, demoted or read-only member
could fill a replica with evidence (G-022). A replica therefore MAY, before
the checks, turn away a new entry whose author has used up a local allowance
for entries that would not count: those the author may not write, and
heartbeats from a role that may write nothing else. It does not apply to
entries the author may write. It is a local limit, not a verdict: two replicas
may keep different amounts of evidence, and the state hash covers only
entries that count, so they still agree on history. The reference limits are
4,096 entries or 2 MiB per author, and 20,000 entries or 16 MiB together for
authors no `member.add` has named yet (ADR-0022).

## Ordering and clocks

Every replica sorts entries by `(hlc, author, seq)`. This is the display and
replay order. It is not truth about real time.

The hybrid logical clock is `max(local wall clock, last hlc seen) + counter`.
To stop one bad clock from poisoning everyone:

- A replica MUST NOT move its own clock more than 24 hours past its wall clock because of a received entry. The entry is still accepted and stored with its claimed hlc, and is flagged `clock_suspect`.
- A device stamps its entries with the larger of its wall clock and the newest stamp it holds that is not more than 24 hours ahead of its wall clock (G-201). What it writes after reading something therefore sorts after it, even when its own clock runs behind.
- A device whose own clock steps backward keeps its hlc monotonic by holding the last value and incrementing the counter (S39).

Apps that need real dates put them in the payload and treat the hlc as an
ordering aid.

Control entries are judged in replay order, except that an entry waits for the
`control_head` it names, and a rotation that skips an epoch waits for the epoch
to move (spec 02, rule 10). A wrong clock cannot make a rotation lose its key.

## Size budget

| Case | Budget | Why |
|------|--------|-----|
| Entry sent alone, 100-byte payload | at most 256 bytes added | WhatsApp and slow links. Measured: 244 (`docs/measurements.md`) |
| Entry inside a segment | at most 140 bytes added | Segments carry circle and author once and drop `prev`, which is implied by order and rechecked on read. Estimated 142 today, to be measured when spec 05 is built (G-016) |

Scenario S47 measures this. If the budget cannot be met, change the format
now, not after the first release.

## Forks

Two different entries with the same author and seq mean a device key is in two
places or a device misbehaved. The replica keeps both as evidence, refuses to
extend either branch, and surfaces "this device may have been copied". The
admin decides whether to remove it. Nothing is merged silently.
