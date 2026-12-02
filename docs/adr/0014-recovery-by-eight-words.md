# ADR-0014: Recovery by eight words, a pointer in the store, and a test that writes nothing

Status: accepted 2026-12-02. Answers Q2 by its default. Settles G-024.

## Context

The promise of the whole layer is that a circle can be rebuilt by someone who
has nothing but a card and a place the records are kept. M4 had to make that
true and make it testable. Four choices were open: how long the phrase is, how
a blank device finds the circle, how it is let back in, and how a person can
check the promise without risking anything.

The people who will hold the card are relatives and managers, not engineers. A
phrase they can write down, spell over a bad phone line and type on a cheap
phone has to carry enough strength that someone who can read the store's
ciphertext cannot guess it.

## Decision

1. **Eight words, 88 bits.** From the BIP-39 English list (2048 words, MIT licence, recorded in `crates/kibiina-backup/src/WORDLIST-NOTICE.md`). The first four letters of every word are unique, so a person may type four letters. No second factor: a passcode would be one more thing to forget, and it would make a lost passcode as bad as lost words. Six words (66 bits) stay refused for any circle that holds more than a farm's daily notes (Q2). If the bookkeeping app still wants six, it must say so, and the cost is a second factor.
2. **Keys from words.** Argon2id (64 MiB, 3 passes, 1 lane, the label as salt), then HKDF-SHA256 to two keys: the recovery member's Ed25519 signing key and its X25519 agreement key. The words are shown once and never stored. A command that needs them reads them from the keyboard or a pipe, never from an option.
3. **The recovery pointer.** Every device that knows a new epoch key writes `<tag>/<epoch>.ptr` into the store, sealed (sealed box) to the recovery member's *public* agreement key, holding the circle id and every epoch key so far. Sealing needs no secret, so an ordinary admin can keep the pointer current, and only the words can open it. The tag is derived from the public key.
4. **Segments split at a key change.** A segment holds one epoch and is sealed under that epoch's key. Without this a device that holds only the old key can never find the entry that carries the new one (found while building the removal test).
5. **Restore is option A of spec 06.** The blank device derives the keys, finds the pointer, reads the circle, makes a *new* device key and has the recovery member sign a `member.add` for it (admin if there is room, writer if not). It never reuses an old device key.
6. **The restore test writes nothing.** It builds a throwaway device in a temporary folder, runs the restore up to reading the circle, compares the hash with the live device and deletes the folder. Only a passing run is recorded. It needs the words, so it needs a person with the card. That is the price of never storing them.
7. **Health is measured, not asked.** A device that can write sends a one-entry heartbeat when it syncs after a quiet day. `status` calls a copy fresh when its newest entry was seen within 14 days, names places on this device only, and uses `kibiina-backup::evaluate`.
8. **Removal changes the key.** `remove` writes the removal with a pin, seals a fresh epoch key to everyone left, and the other devices learn it from the log on their next sync.
9. **Checkpoints** are as in spec 08: a signed statement of the heads, and a proof that carries header bytes and ciphertext hashes only, so a partner learns that nothing was rewritten and nothing about the records.

## Consequences

- A monthly restore test means someone types eight words monthly (G-033). The apps must make that one tap and two minutes.
- If the words are lost while devices survive, the circle needs a new recovery member. That is not built (G-034).
- Two blank devices restoring at the same moment would fork the recovery member's own log, which quarantines it (G-030).
- Names in the store show that a recovery pointer exists and how many key changes there have been (G-032). That is the cost of a pointer a blank device can find with only words.
- The 64 MiB setting is a guess for the cheapest phone until Lab 0 measures it (`docs/measurements.md`).

## Revisit

If the words prove too hard to keep or type, shorten the list of choices people
must make, not the entropy: for example one word list per language, or a QR on
the card. If a restore on the oldest phone takes more than a few seconds,
lower the memory cost and say why here.
