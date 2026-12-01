# 02. Circle and membership

Status: proposed. Membership is the part most likely to hide bugs. Keep the
rules few and test every one (scenarios S14 to S23).

## Creating a circle

1. The creating device generates its keys, a random epoch 0 key, and a recovery key pair from fresh recovery words (06).
2. It writes the genesis entry: a control entry of kind `circle.create` carrying the creator's agreement key, its own role `admin`, the recovery member (role `admin`, flag `recovery`), and an app tag that names the circle for humans ("farm").
3. The circle id is the hash of the genesis entry under `circle/v0/circle-id`.
4. The epoch 0 key is sealed to the creator and to the recovery member.

## Control entry kinds

| Kind | Payload | Signed by |
|------|---------|-----------|
| `circle.create` | app tag, creator, recovery member | creator |
| `member.add` | device id, agreement key, role, label, allowed kinds for contributors, sealed epoch keys for every epoch the member is to read | admin |
| `member.remove` | device id, `pin`: last seq of that device the admin has seen, new epoch number | admin |
| `member.pin` | device id, a higher pin, with a reason | admin |
| `role.change` | device id, new role, allowed kinds | admin |
| `epoch.rotate` | new epoch number, new key sealed to every remaining member | admin |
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

Every role reads, because every member holds the epoch key. A person who
should see only a summary (an investor, a partner) is not a role. They get an
export or a separate view circle (OPEN_QUESTIONS Q9).

Contributor is the role for a field worker's reports and for a relative adding
old records. Whatever they write is a normal entry; the app decides whether
such entries count as drafts until an admin confirms them.

## Validity of an entry

An entry from author A with `control_head` H is valid if the membership table
computed from the control log up to H says A is a member whose role allows the
entry's class and kind, and A's seq does not exceed A's pin if A has been
removed. H is part of the signed header, so A cannot choose a different H
after the fact.

If a replica has not yet received H, the entry is held as pending, not
rejected (S14).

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
2. A removal that would leave no admin other than the recovery member is refused by every replica (S20). The replica treats it as invalid, not as an error to surface.

v0 limit: at most three non-recovery admins per circle. Larger groups need a
better rule and a new ADR.

## History for new members

A new member is sealed the keys of every epoch the admin chooses. The default
is all of them, so they read the whole history (S15). An admin MAY withhold
old epochs to hide history from a new member.
