# 03. Entry format

Status: proposed. The byte layout is frozen only when the first conformance
vectors are committed in M1. Until then change it freely, but update the
vectors plan and the size budget in the same change.

## Encoding

Entries use deterministic CBOR (RFC 8949, section 4.2): definite lengths,
sorted map keys, smallest integer encoding. The same entry has exactly one
byte string, which is what gets hashed and signed.

## Header

| Field | Type | Notes |
|-------|------|-------|
| `v` | uint | Format version. 0 for now |
| `circle` | 32 bytes | Circle id. Bound into the encryption too, so an entry cannot move circles |
| `author` | 32 bytes | Device id |
| `seq` | uint | Starts at 1, no gaps |
| `prev` | 32 bytes or null | Id of the author's previous entry. Null only at seq 1 |
| `epoch` | uint | Which epoch key sealed the payload |
| `class` | `control` or `data` | |
| `hlc` | wall ms, counter | Hybrid logical clock |
| `control_head` | 32 bytes or null | Newest control entry the author had seen. Null only in the genesis entry |
| `kind` | text | App-defined name such as `farm.milk_sale`. At most 64 bytes |
| `schema` | uint | App-defined payload version |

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

A replica MUST run all of these and MUST NOT store the entry if any fails.

1. Decode strictly. Reject unknown versions, oversize fields, non-canonical encodings.
2. `circle` matches the circle being synced.
3. Recompute `id`. It must match the claimed id.
4. Verify the signature against `author`.
5. Check the chain: `seq` is next, `prev` equals the id of the stored entry at `seq - 1`. An entry at a known seq with a different id is a **fork**: keep the evidence, quarantine the author, tell the user (S27).
6. Check membership and role at `control_head` (02), including the pin.
7. Open the payload under the epoch key. If the key is missing, hold as pending (S14).

## Ordering and clocks

Every replica sorts entries by `(hlc, author, seq)`. This is the display and
replay order. It is not truth about real time.

The hybrid logical clock is `max(local wall clock, last hlc seen) + counter`.
To stop one bad clock from poisoning everyone:

- A replica MUST NOT move its own clock more than 24 hours past its wall clock because of a received entry. The entry is still accepted and stored with its claimed hlc, and is flagged `clock_suspect`.
- A device whose own clock steps backward keeps its hlc monotonic by holding the last value and incrementing the counter (S39).

Apps that need real dates put them in the payload and treat the hlc as an
ordering aid.

## Size budget

| Case | Budget | Why |
|------|--------|-----|
| Entry sent alone, 100-byte payload | at most 256 bytes added | WhatsApp and slow links |
| Entry inside a segment | at most 140 bytes added | Segments carry circle and author once and drop `prev`, which is implied by order and rechecked on read |

Scenario S47 measures this. If the budget cannot be met, change the format
now, not after the first release.

## Forks

Two different entries with the same author and seq mean a device key is in two
places or a device misbehaved. The replica keeps both as evidence, refuses to
extend either branch, and surfaces "this device may have been copied". The
admin decides whether to remove it. Nothing is merged silently.
