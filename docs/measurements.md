# Measurements

Facts measured on the code, with the date. Never guesses. Each row says how to
reproduce it.

## S47: bytes an entry adds to a 100-byte payload (2026-12-01)

`cargo test -p kibiina-crypto --test size -- --nocapture`

| Case | Budget (spec 03) | Measured | Verdict |
|------|------------------|----------|---------|
| Entry on its own (header, nonce, tag, signature, CBOR framing) | 256 | **244** added (344 bytes total, header 135) | within budget |
| Entry inside a segment | 140 | **142** estimated | 2 over, to settle in M3 (G-016) |

Where the 244 goes: header 135 (circle, author, prev and control_head are
34 bytes each), nonce 24, tag 16, signature 64 and 5 bytes of framing and
lengths. The first try, with an id on the wire and a map with integer keys,
added 289 and failed the budget. Dropping the id (it is derived) and using a
positional array brought it to 244. This is the change spec 03 was told to
make "now, not after the first release".

The in-segment figure removes circle, author and prev (three fields of 34
bytes), because a segment carries them once or implies them by order. The
real number needs the segment format (spec 05, M3).

## Not yet measured

| What | Needed for | Where |
|------|------------|-------|
| Replay time of a real farm history on the cheapest phone | the "over a minute means change course" stop number (ADR-0008) | Lab 0 and M5 |
| WebAssembly size of the core and crypto | the iPad PWA (ADR-0009) | M5 |
| SQLite for the browser: size, 100,000 inserts, replay time | ADR-0008 | Lab 0 (L0-7) |
