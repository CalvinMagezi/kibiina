# 06. Recovery

Status: built in M4 (ADR-0014). Eight words (Q2's default). A blank device is
authorised by option A, below.

## What can go wrong

| Event | What saves you |
|-------|----------------|
| One device lost or broken | Every other replica. Remove the lost one, add a new one |
| All phones lost, laptop survives | The laptop replica |
| Everything at one site lost (fire, theft) | The blind store and any replica elsewhere |
| Every device lost, blind store survives | The recovery words and the card |
| Blind store lost, devices survive | The devices. Re-upload to a new store |
| Words lost, devices survive | Make a new recovery member while devices still work |
| Words lost and every device lost | Nothing. This must be said plainly when the words are made |

## The recovery member

At creation the circle gets a member flagged `recovery`, with admin role, whose
keys are derived from the recovery words. The words are shown once and never
stored by the app. The member is never used for everyday writing.

**The phrase.** Eight words from the BIP-39 English list (2048 words, 11 bits each,
88 bits). The words are numbered 0 to 2047 in list order and their 11-bit numbers
are joined, first word first, into 88 bits. A phrase is read in any case and
spacing, and a word may be shortened to its first four letters.

**The keys.** `master = Argon2id(password = the eight words in lower case joined by single spaces, salt = "circle/v0/recovery-keys", memory 65536 KiB, passes 3, lanes 1, output 32 bytes, version 0x13)`. Then `HKDF-SHA256(master, no salt)` expanded with the info `circle/v0/recovery-keys/sign` to 32 bytes for the Ed25519 seed, and with `circle/v0/recovery-keys/agree` to 32 bytes for the agreement secret. That secret is the X-Wing secret key of suite 2 (spec 01), so the recovery member's ML-KEM-768 key and its X25519 key both come from the eight words, and a pointer sealed to the public half is opened only with them. Vector V024 pins this, with the public key (the ML-KEM half is checked by V027).

## Restoring onto a blank device

Option A (default):

1. The person enters the words and names where the circle's blind store is (the **locator** from the recovery card).
2. The device derives the recovery keys. The lookup tag is the first 16 bytes, in hex, of `H("circle/v0/recovery-locate", recovery_agreement_public)`. It lists `<tag>/` in the store and opens the newest `<epoch as 8 hex>.ptr` that opens. The pointer is a sealed box (its first byte is the suite, spec 01) to the recovery member's public agreement key. The tag hashes the whole key with its suite byte, so it changes if the suite does. The box holds the circle id and every epoch key up to that epoch, every one when an epoch has more than one (ADR-0030). A key that came after the pointer was written is not lost: the recovery member is sealed to every rotation, so the restore opens it from the log. Any device that learns a new epoch key writes the matching pointer, so the pointer is kept current without the words. Files that do not open are skipped.
3. The device generates a **new** device key. It never reuses an old one.
4. The device takes a turn first. The recovery member signs one `member.add` per restoring device, so its log grows by one entry each time, and two devices signing at the same seq would fork it. So each device asks the store for a numbered **claim**: it puts `<tag>/claim-<next seq as 8 hex>-<attempt as 4 hex>.claim` with put-if-absent, holding the time in milliseconds and 8 random bytes. Only one device wins the name. The others read the log again until the winner's entry appears, and then take the next number. A claim older than 15 minutes with no entry behind it is abandoned, and the next device tries attempt + 1. A person who knows the other device has stopped MAY shorten that to 2 minutes, counted whichever way the two clocks differ (ADR-0041).
   - **The claim is a fence.** Until its own entry is in the store, a device MUST, before it sends anything the recovery member wrote, list the claims for that seq. If one has a higher attempt than its own, it has been overtaken: it MUST send nothing as the recovery member, then or later. Until its entry is in the store it MUST send it only to a store that lists its claim.
   - A restore that stops part way MAY be run again on the same device. It keeps the circle it read, and if the entry was already signed it only sends it.
5. The recovery member signs a `member.add` for the new device (admin if the circle has room for another admin, otherwise writer) and uploads it. Other replicas accept it because the recovery member is an admin.
6. It syncs every segment and rebuilds its state.
7. An existing admin SHOULD later remove the devices that were lost, with a pin.

Option B (considered, not default): require one surviving admin to approve the new device. Safer against stolen words, but fails when no admin survives. Q2 decides whether to offer it as a setting.

## Restoring from a carried file

A `.circle` file holds the pointer, so it can stand in for the store (05,
ADR-0065). The device runs the steps above against the file, then writes the
file again with its own entries added and nothing taken away. There is no shared
place to take a claim in. The device MUST tell the person to bring back one
device at a time, and each later restore SHOULD use the file the last one wrote.

## When the words are lost

If every device is lost and the words with them, nothing can be done. If the
words are lost but a device that is an admin still works, make new ones at once:

1. The admin makes new words, so a new recovery member, and writes `recovery.replace` (02). The old recovery member is closed at its pin.
2. The admin changes the epoch key and seals it to everyone who is left, the new recovery member included.
3. The next sync writes the new pointer, and a **tombstone** `<old tag>/ffffffff.ptr` sealed to the old recovery key and holding no key. A restore with the old card finds it first and says so, before taking anything from the store.
4. The old card is refused everywhere: by the tombstone, and by every replica's reading of the log, since the old member's entries above the pin never count.

This protects what is written after the change. It does not take back what
the old words could already read. If the words were **stolen** rather than lost,
and the thief can read the store, everything up to the key change is exposed.
Say so plainly to the person making new words.

## The recovery card

One printable page, made at circle creation:

| Part | Secret? | Content |
|------|---------|---------|
| Words | **yes** | The recovery words, numbered |
| Locator | no | Which store and where, in plain words and a short code |
| Circle name | no | What this is, in the owner's words |
| Instructions | no | Five plain steps to restore |

The words and the locator MAY be kept in different places. The locator alone
reveals nothing useful. The card is tested by someone who was not at setup
(S53). If they cannot finish, the card is wrong, not the person.

## Strength of the words

Argon2id slows guessing but does not rescue a short phrase. A person who can
read the blind store's ciphertext can guess offline. With a 2048-word list:

| Words | Bits |
|-------|------|
| 6 | 66 |
| 7 | 77 |
| 8 | 88 |

`kibiina-backup::entropy_bits` computes this. The default proposed here is 8
words. The bookkeeping app requirement of six words (66 bits) needs a decision (Q2)
and, if kept, a second factor such as a short device passcode mixed into the
derivation.

## The restore test

`kibiina restore-test`:

1. Sends everything the live device holds to the store (a sync), so the two are compared like with like.
2. Creates a throwaway empty device in a temporary folder.
3. Runs steps 1 and 2 above, then reads the whole log, using only the words and the store. It writes **nothing** to the store and does not add itself.
4. Compares the rebuilt state hash with the live replica's. Reports equal, or how many entries are missing or extra.
5. Deletes the throwaway device. A passing run is recorded with its date as a local note in the live replica, which feeds health. A failing run is reported and not recorded.

The test needs the words typed, because they are never stored. That is what makes it a real test.

An app SHOULD offer the test as one button and ask monthly.

## Health

`kibiina-backup::evaluate_with` implements this today:

- A copy is **fresh** if its newest entry was seen to move within 14 days. Every member, a reader too, sends a one-entry heartbeat (kind `kibiina.heartbeat`, reserved, empty payload) when it syncs after a quiet day, so a quiet device is told from a lost one and a read-only copy is counted. The report says how many of the fresh copies are read-only. A heartbeat shows that a device synced, not that its disk is sound.
- A copy's **place** ("home", "farm") is what an admin, or the device itself, said last in a `kibiina.place` entry: the device's id in hex, a line end, then the place (at most 128 bytes, no control characters). A note made on one device stands over it on that device. A copy with no place counts as "unnamed", and all unnamed copies count as one place.
- **Green**: at least 3 fresh copies, in at least 2 places, restore tested within 35 days.
- **Amber**: 2 fresh copies, or restore never tested, or last test 36 to 90 days ago.
- **Red**: fewer than 2 fresh copies, all fresh copies in one place, or last test older than 90 days.

- **Pictures waiting to be sent** (G-044). A device that holds sealed pieces of pictures that no store has yet is the only copy of them. The app or the keeper counts them for its own device and tells the report. Up to a day old they are listed and change nothing. Older than a day, or of unknown age: **amber**. Older than a week: **red**. The circle cannot see another device's waiting pieces.
- **Entries that do not count** are listed per device in `status` with their size, so a runaway share is visible, and any author turned away at the limit (spec 03) is named.

Places are named by the owner ("farm", "home", "offsite"). Two copies in one
building are one place.
