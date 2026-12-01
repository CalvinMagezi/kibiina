# 06. Recovery

Status: proposed. Two parts of this are open decisions: how many words (Q2) and
how a blank device is authorised (below, option A is the default).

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
keys are derived from the recovery words (Argon2id then HKDF with the label
`circle/v0/recovery-keys`). The words are shown once and never stored by the
app. The member is never used for everyday writing.

## Restoring onto a blank device

Option A (default):

1. The person enters the words and names where the circle's blind store is (the **locator** from the recovery card).
2. The device derives the recovery keys and the lookup tag (`circle/v0/recovery-locate`), and fetches the recovery pointer from the store. The pointer is sealed to the recovery key and holds the circle id and the epoch keys.
3. The device generates a **new** device key. It never reuses an old one.
4. It signs a `member.add` for itself as the recovery member and uploads it. Other replicas accept it because the recovery member is an admin.
5. It syncs every segment and rebuilds its state.
6. An existing admin SHOULD later remove the devices that were lost, with a pin.

Option B (considered, not default): require one surviving admin to approve the new device. Safer against stolen words, but fails when no admin survives. Q2 decides whether to offer it as a setting.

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

1. Creates a throwaway empty device in a temporary folder.
2. Runs steps 1 to 5 above using only the words and the locator.
3. Compares the rebuilt state hash with the live replica's. Reports equal, or how many entries differ and why.
4. Deletes the throwaway device. Records the result and the date as a local note in the live replica, which also feeds health.

An app SHOULD offer the test as one button and ask monthly.

## Health

`kibiina-backup::evaluate` implements this today:

- A copy is **fresh** if its replica synced within 14 days.
- **Green**: at least 3 fresh copies, in at least 2 places, restore tested within 35 days.
- **Amber**: 2 fresh copies, or restore never tested, or last test 36 to 90 days ago.
- **Red**: fewer than 2 fresh copies, all fresh copies in one place, or last test older than 90 days.

Places are named by the owner ("farm", "home", "offsite"). Two copies in one
building are one place.
