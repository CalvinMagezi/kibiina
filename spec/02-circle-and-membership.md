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

1. The new device makes its keys and shows a **request code**: device id, agreement public key (with its suite byte, spec 01) and a label. Nothing in it is secret.
2. An admin runs `invite` on it. This writes `member.add` and prints an **invite code**: the circle id, the circle's name and every epoch key the device may read, each sealed to its agreement key.
3. The new device opens the keys with its own agreement secret, learns the circle and syncs the history.

The **request code** of a suite 2 device is about 2,400 characters, because it holds the 1,217 byte key. That is too long to type and long for a chat line, so it travels as a file (`kibiina request --out file`, then `kibiina invite @file`) or, later, a QR code (about 2,900 bytes fit). It is not a secret. The invite code carries one 1,193 byte box per epoch.

Both codes are `kib1-`, a kind word and base32 with a four-byte check, so a
mistyped or cut-off code is refused with a plain message. The device id
fingerprint, not only the label, must be shown to the person who approves (G-023).

## Control entry kinds

Wherever the table names an **agreement key**, the payload holds the 33 byte
wire form: the suite byte, then the key (spec 01, rule 5). A payload that names
an unknown suite, has the wrong length for its suite (33 bytes for suite 1, 1,217 for
suite 2), or holds a bare 32 byte key, cannot be decoded, so the entry
is invalid under rule 5 below. Vectors V021 and V025 pin this.

| Kind | Payload | Signed by |
|------|---------|-----------|
| `circle.create` | app tag, creator, recovery member | creator |
| `member.add` | device id, agreement key, role, label, allowed kinds for contributors, sealed epoch keys for every epoch the member is to read | admin |
| `member.remove` | device id, `pin`: last seq of that device the admin has seen, new epoch number | admin |
| `member.pin` | device id, a higher pin, with a reason. Raises the newest pin of that device: its removal pin, or the floor of its newest role | admin |
| `role.change` | device id, new role, allowed kinds, `pin`: last seq of that device the admin has seen | admin |
| `epoch.rotate` | new epoch number, new key sealed to every remaining member | admin |
| `recovery.replace` | new recovery device id, its agreement key, `pin`: last seq of the old recovery member the admin has seen | admin |
| `store.config` | blind store settings sealed under the epoch key (credentials are circle data, never repo data) | admin |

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
2. From then on the removed device cannot read new entries (it lacks the new key).
3. Entries the removed device wrote with a seq at or below the pin stay valid. Anything above the pin is rejected on every replica, even if its claimed `control_head` predates the removal (S17, S18). This is what stops backdating.
4. If the device had written offline entries the admin never saw, the admin may raise the pin with `member.pin` after checking them. Without that, they are lost to the circle by design.

What removal does not do: the removed device keeps every entry it already
read. Removal stops the future, not the past.

## Concurrent control entries

Admins may act at the same time. Control entries are merged and replayed in
the deterministic order of 03 (clock, author, seq). Two rules settle conflicts:

1. A removal beats an add or a role change of the same device when neither entry's `control_head` includes the other.
2. A removal or demotion that would leave no admin other than the recovery member is invalid on every replica (S20). The replica treats it as invalid, not as an error to surface.
3. A `recovery.replace` closes the current recovery member at its pin and makes the named device the new one, with the admin role and the `recovery` flag. The new device must not already be a member. What the old member signed up to its pin counts, nothing after. There is always exactly one current recovery member.
4. Removal is permanent. A removed device is not added back. A new device key is the way back, and it is a new member.
5. The recovery member cannot be removed or demoted. It can only be replaced.

v0 limit: at most three non-recovery admins per circle, the owner included. Larger
groups need a better rule and a new ADR.

## History for new members

A new member is sealed the keys of every epoch the admin chooses. The default
is all of them, so they read the whole history (S15). An admin MAY withhold
old epochs to hide history from a new member.
