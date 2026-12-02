# ADR-0013: Join by code, bundles are store dumps, SQLite on native

Status: accepted 2026-12-02. Settles G-021 and the M3 shapes.

## Context

M3 had to make three choices that the specs left open.

1. A new member cannot open the `member.add` that admits it, because that entry is sealed under a key it lacks (G-021). The first key has to reach it some other way.
2. A `.circle` file must carry a circle by hand over a chat. What is in it?
3. Where does a laptop or phone keep its log so a power cut loses nothing?

The people who join are a relative on a cheap phone or a farm manager's tablet.
The invite has to be text they can paste into a chat, and a mistyped or cut-off
code has to say so in plain words and do nothing.

## Decision

1. **Two short codes, in two directions.** The new device makes a *request code* (its device id, its agreement public key, a label): nothing secret. The admin runs `invite` on it: this writes `member.add` and prints an *invite code* holding the circle id, the circle's name and every epoch key sealed to that device's agreement key. Only that device can open it. A code is `kib1-`, a kind word, then base32 in groups of five with a four-byte check, so a typo is caught before anything is done. The device key is made on the device (spec 01, rule 2), which is why the exchange has two steps.
2. **A bundle is the store, in one file.** It is the sealed segments a blind store would hold, as `(name, bytes)` pairs behind a magic header. Importing is pulling from it, so it passes the same checks as any sync. A chat provider that sees the file learns what a store would: names, sizes, nothing readable. Export carries every author's entries, so a bundle can relay a circle in one hop.
3. **Segments drop what order implies.** Inside a sealed segment the circle and author appear once, each entry drops `seq` and `prev`, and the control head says "same as before" in one byte when it repeats. This brings an entry to about 136 bytes over its payload (budget 140).
4. **SQLite on native, through the `Store` trait.** `rusqlite` with its bundled SQLite, WAL mode, full sync. A committed append survives a power cut and an uncommitted one is gone. The circle in memory is rebuilt from the stored entries on open, through every ingest check again, so a damaged file is noticed. The cost is a C compile of a few seconds the first time. The browser build (M5) will use its own store behind the same trait.
5. **Folder sync is pull then push.** Pull fetches segments not yet dealt with and ingests them, control entries first. Push uploads only this device's own log, including any hole a lost segment left, using put-if-absent. A device never lowers what it holds because a store reports less.

## Consequences

- Spec 02 gains the join flow, spec 05 the bundle and the dropped fields, spec 01 the invite check label.
- The join screen of any app must show the device id fingerprint, not only the label (G-023).
- Recovery by words is still M4. Until then `init` saves a random recovery secret to a file and says plainly that it is the only way back (G-024).
- A leaked invite is useless to anyone but the device it was made for: the keys inside are sealed to that device. A leaked request only lets someone ask an admin, who still decides.

## Revisit

If requests and invites are too long to paste on a cheap phone, shorten them
(for example by sending only the device id and fetching the rest from the store).
Measure it in the S49 run with a relative.
