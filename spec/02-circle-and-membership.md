# 02. Circle and membership

Status: proposed, built in M2 (ADR-0012). Membership is the part most likely to
hide bugs. Keep the rules few and test every one (scenarios S14 to S23).

## Creating a circle

1. The creating device generates its keys, a random epoch 0 key, and a recovery key pair from fresh recovery words (06).
2. It writes the genesis entry: a control entry of kind `circle.create` carrying the creator's agreement key, its own role `admin`, the recovery member (role `admin`, flag `recovery`), and an app tag that names the circle for humans ("farm").
3. The circle id is the hash of the genesis entry's id under `circle/v0/circle-id`. The genesis header carries 32 zero bytes in its `circle` field, because the id cannot name itself. Every later entry carries the real circle id. A replica accepts a zero-circle entry only as seq 1, class control, kind `circle.create`, with a hash that equals the circle it is syncing.
4. The epoch 0 key is sealed to the creator and to the recovery member.

## Joining a circle

A new device cannot open the `member.add` that admits it, since the entry is
sealed under a key it lacks (G-021, ADR-0013). So the first keys travel in a
code, outside the log:

1. The new device makes its keys and shows a **request code**: device id, agreement public key (with its suite byte, spec 01) and a label. Nothing in it is secret. It also shows the **check number** of that request (below).
2. An admin, after comparing the check number, runs `invite` on it. This writes `member.add` and prints an **invite code**: the circle id, the circle's name and every epoch key the device may read, each sealed to its agreement key.
3. The new device opens the keys with its own agreement secret, learns the circle and syncs the history.

The **request code** of a suite 2 device is about 2,400 characters, because it holds the 1,217 byte key. That is too long to type and long for a chat line, so it travels as a file (`kibiina request --out file`, then `kibiina invite @file`) or, later, a QR code (about 2,900 bytes fit). It is not a secret. The invite code carries one 1,193 byte box per epoch.

Both codes are `kib1-`, a kind word and base32 with a four-byte check, so a
mistyped or cut-off code is refused with a plain message. The device id
fingerprint, not only the label, must be shown to the person who approves (G-023).

**The hub's line.** An admin MAY send the line of the circle's hub as a third
code, `kib1-link-`: the line in UTF-8, sealed to the agreement key in the
request (spec 01), with the same check as the other codes. Only that device can
open it, so whatever carries it learns nothing (ADR-0072). The box is not
signed: a changed one can only point the device at a hub that reads nothing.

**The check number.** A request travels by chat or file, where someone can put
their own in its place, or change only the agreement key and keep the device id.
The second is the worse one: the circle's keys are sealed to that key. So the
number two people compare covers the whole request:

```
h = H("circle/v0/join-check", device id, agreement public key with its suite byte, label in UTF-8)
n = the first 8 bytes of h as a big-endian number, modulo 10^16
```

written as sixteen digits in four groups. The new device shows it. The admin's
software MUST show it and SHOULD ask the admin to confirm, on a path other than
the one the request came by, that the new device shows the same. It is not part
of any code or entry.

**The invite number.** The invite can be swapped on the way back too, for one
into a circle of someone else's, where the new device would then write its
records. The circle's name is chosen by whoever makes it, so it proves
nothing.

```
h = H("circle/v0/invite-number", the invite's CBOR body: everything inside the code except the check bytes)
```

written the same way as the check number. The admin's software SHOULD show it
with the invite. The new device SHOULD show it for a pasted invite and ask,
before joining, whether the admin's screen shows the same. It is not part of
any code or entry.

## Control entry kinds

Wherever the table names an **agreement key**, the payload holds the 33 byte
wire form: the suite byte, then the key (spec 01, rule 5). A payload that names
an unknown suite, has the wrong length for its suite (33 bytes for suite 1, 1,217 for
suite 2), or holds a bare 32 byte key, cannot be decoded, so the entry
is invalid under rule 5 below. Vectors V021 and V025 pin this.

| Kind | Payload | Signed by |
|------|---------|-----------|
| `circle.create` | app tag, creator, recovery member | creator |
| `member.add` | device id, agreement key, role, label, allowed kinds for contributors, sealed epoch keys for every epoch the member is to read, and a check for each (ADR-0039) | admin |
| `member.remove` | device id, `pin`: last seq of that device the admin has seen, new epoch number | admin |
| `member.pin` | device id, a higher pin, with a reason. Raises the newest pin of that device: its removal pin, or the floor of its newest role | admin |
| `role.change` | device id, new role, allowed kinds, `pin`: last seq of that device the admin has seen | admin |
| `epoch.rotate` | new epoch number, new key sealed to every remaining member, and the new key's check (ADR-0039) | admin |
| `epoch.carry` | one member, the epoch keys it was never given, sealed to it alone (at most 32), and a check for each (ADR-0039) | admin |
| `recovery.replace` | new recovery device id, its agreement key, `pin`: last seq of the old recovery member the admin has seen | admin |
| `store.config` | blind store settings sealed under the epoch key (credentials are circle data, never repo data) | admin |

The **check** of a key is `H("circle/v0/key-check", circle_id, epoch, key)`
(32 bytes, the epoch as 4 big-endian bytes). It names which of an epoch's keys a
sealed box holds without giving the key away. It is the last element of the
payload: `member.add` has 6 or 7 elements, `epoch.rotate` and `epoch.carry` 2 or
3. The shorter form, written before ADR-0039, is still read. A list of checks
has one for each sealed key and is never empty. A device that opens a box
MUST compare the check and MUST NOT keep a key that does not match.
Vectors V021 and V029 pin both forms.

Control entries are ordinary entries of class `control`. They are encrypted
under the epoch key like data, so a blind store sees no difference.

## Roles

| Role | Reads | Writes data | Writes control |
|------|-------|-------------|----------------|
| admin | yes | all kinds | yes |
| writer | yes | all kinds | no |
| contributor | yes | only the kinds listed for them | no |
| reader | yes | no | no |

Every role may also write one reserved kind, `kibiina.heartbeat`, with an
empty payload: how a reader's copy is seen to be alive (spec 06, G-031). It
changes nothing about what a reader may do to the records.

Every role reads, because every member holds the epoch key. A person who
should see only a summary (an investor, a partner) is not a role. They get an
export or a separate view circle (OPEN_QUESTIONS Q9).

Contributor is the role for a field worker's reports and for a relative adding
old records. Whatever they write is a normal entry; the app decides whether
such entries count as drafts until an admin confirms them.

## Validity of an entry

An entry is **valid**, **pending** or **invalid**. This is a verdict, never a
refusal: every entry that passes the other ingest checks is kept, and invalid
ones are kept as evidence and never counted (ADR-0012).

An entry from author A at seq `s` is judged like this:

1. A is not a member yet (no valid `member.add` or genesis names it): **pending**. The add may still arrive.
2. A was removed and `s` is above A's pin: **invalid**, whatever head the entry names.
3. A's role at `s` is the newest role span whose floor is below `s`. A control entry needs the admin role. A data entry needs a role that allows its kind (a contributor only the kinds it was given), or is the reserved heartbeat kind, which every role may write. Otherwise **invalid**.
4. A control entry is judged after the control head it names, and a head that has not arrived leaves it **pending**. A head that is not a control entry makes it **invalid**.
5. Its control payload must decode and its effect must be allowed (below), or it is **invalid**.

Judging by seq means the author cannot choose a more flattering view: seq only
goes up. An entry that is pending because its epoch key is missing is held and
opened when the key arrives (S14).

## Removing a member

1. An admin writes `member.remove` with a pin equal to the highest seq of that device the admin holds, then `epoch.rotate` sealing a new key to everyone left.
2. From then on the removed device cannot read new entries (it lacks the new key). If another admin removed someone else at the same time, there are two new keys and each removed device holds one: a healing rotation settles it (below, rule 8).
3. Entries the removed device wrote with a seq at or below the pin stay valid. Anything above the pin is rejected on every replica, even if its claimed `control_head` predates the removal (S17, S18). This is what stops backdating.
4. If the device had written offline entries the admin never saw, the admin may raise the pin with `member.pin` after checking them. Without that, they are lost to the circle by design.

What removal does not do: the removed device keeps every entry it already
read. Removal stops the future, not the past. That includes records written
under a key the device was given before the writer heard of the removal: after
two admins removed different members at the same time, each removed member
holds the other admin's key until a healing rotation (Concurrent control entries,
rule 8) reaches the circle.

## Concurrent control entries

Admins may act at the same time. Control entries are merged and replayed in
the deterministic order of 03 (clock, author, seq). Two rules settle conflicts:

1. A removal beats an add or a role change of the same device when neither entry's `control_head` includes the other.
2. A removal or demotion that would leave no admin other than the recovery member is invalid on every replica (S20). The replica treats it as invalid, not as an error to surface.
3. A `recovery.replace` closes the current recovery member at its pin and makes the named device the new one, with the admin role and the `recovery` flag. The new device must not already be a member. What the old member signed up to its pin counts, nothing after. There is always exactly one current recovery member.
4. Removal is permanent. A removed device is not added back. A new device key is the way back, and it is a new member.
5. The recovery member cannot be removed or demoted. It can only be replaced.

6. **Rotations are siblings, not rivals** (ADR-0030, G-134). An `epoch.rotate` is valid when an admin writes it, its epoch is at least 1, and it is at most one above the highest epoch so far. Two admins who each remove someone before they have heard of each other both write a rotation to the same epoch. Both are valid. The epoch has both keys, and a device that was sealed either one can read what is sealed under it. At most eight rotations count for one epoch (`MAX_ROTATIONS_PER_EPOCH`), the rest are invalid. A rotation signed above its author's pin is invalid like any entry of a removed admin, and its key joins nothing.
7. **Holders.** The state records, for every epoch, who was given a key of it: the genesis (the creator and the recovery member, epoch 0), a valid `member.add` (the epochs it lists) and a valid rotation (every device it sealed to).
8. **A rotation that heals.** `exposed` is the set of removed members who hold a key of the current epoch. `keyless` is the set of members, not removed, who were given no key at all. While either is not empty, an admin who is not removed and is not the recovery member writes one `epoch.rotate` to the next epoch, sealed to every member who is not removed, the recovery member included. A device does this by itself during `sync`. The rotation's own entry is sealed under the newest epoch whose key all its recipients hold, so a member who holds only an older key can open it. After it both sets are empty on every replica that has heard everything, and "removed" means "cannot read what is written under the new key".
9. **A carry hands over missing keys** (ADR-0031, G-179). A `epoch.carry` is valid when an admin writes it, the member it names exists and is not removed, and it holds at least one key. The state records its epochs as held by that member, but only for epochs that exist once every rotation has been judged: a carry for an epoch that does not exist gives nothing. The `floor` of a member is the lowest epoch the genesis, a `member.add` or a rotation gave it a key of. Its `gaps` are the epochs from its floor to the current one that it was given no key of. A member admitted while another admin changed the key has one. Where an epoch has two keys (rule 6), the member is owed each: a `member.add` or a carry counts for the rotation whose check it names, and a rotation counts for its recipients. An admin that holds a key of a gap, is not removed and is not the recovery member writes one `epoch.carry` per member, newest epoch first, sealed to that member alone, during `sync` and before anything else it writes. The entry is sealed under a key the member holds. The member may still be unable to read as far as it, when the admin's chain has earlier entries under a key the member lacks: rule 11 is how it gets through. A recovery member added by `recovery.replace` has a floor from the rotation that follows it and is not carried older keys: the old words stop at the replacement.
10. **A rotation that skips an epoch waits for the epoch to move** (ADR-0031, G-201). A rotation to an epoch more than one above the highest so far is set aside and judged again each time a rotation raises the epoch. Only when nothing else can raise it is it judged as it stands, and then it is invalid. So a clock that is wrong, and sorts a rotation before the one it follows, cannot cost the circle a key.
11. **Keys are also left where the member can find them** (ADR-0039, G-250). For each member that was not given a key by the genesis, an add or a rotation, an admin that holds it (not removed, not the recovery member) writes the circle id and those keys, sealed to that member alone, to the store (05, Keys left for a member). The member needs nothing but its own public key to find it. What is found there is only a hint: it says which folders to read. A device keeps such a key once its own log bears it out: a rotation that names the key's check, or, for epoch 0, the genesis opening under it.

v0 limit: at most three non-recovery admins per circle, the owner included. Larger
groups need a better rule and a new ADR.

## History for new members

A new member is sealed the keys of every epoch the admin chooses. The default
is all of them, so they read the whole history (S15). An admin MAY withhold
old epochs to hide history from a new member.
