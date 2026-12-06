# ADR-0031: A key carry for members admitted mid change, and rotations that no clock can lose

Status: proposed 2026-12-06. Amends ADR-0030 (point 5, and what a healing rotation is
for) and spec 02 (new entry kind, rules 9 and 10), spec 03 (ordering). Settles G-179
and G-201. New gaps: G-250 to G-254.

## Context

ADR-0030 left two gaps open.

**G-179.** An admin admits a new device and gives it the keys that admin holds.
At the same moment another admin removes someone and writes a new key. After
the two meet, the new device is a member and holds no key of the new epoch.
ADR-0030 fixed the part that stopped it working: an admin writes one more
rotation that seals a fresh key to every member, the new device included. But
whatever was written under the key in between stays closed to it. On a farm
that is the milk records of the day the new phone joined, which is the day the
new phone's owner most needs to see them.

The fix also costs more than it should. A rotation seals a key to every
member, about 1.2 KB each with the hybrid boxes. Handing one member one key
needs 1.2 KB, once.

**G-201.** A rotation is judged in replay order, and replay order is the hybrid
clock. A rotation to epoch 2 whose stamp sorts before the rotation to epoch 1
it follows meets an epoch that is not there yet and is invalid. Its key is lost
to everyone, and records sealed under it cannot be opened. Looking for the
cause showed two:

1. The rule: the order of judging has a hole where the clock disagrees with who
   saw what. Each entry names a `control_head`, the newest control entry its
   author held, and is judged after it. But the newest by stamp is not the same
   as everything the author had read: a rotation can sort before another
   rotation that its author had in hand and that its head does not lead back to.
2. The node did not do what spec 03 says. A device is meant to stamp with the
   larger of its wall clock and the newest stamp it has seen. The simulator did
   that. The node (`Profile`) stamped from its own chain and its wall clock only.
   A phone whose clock runs behind then wrote entries that sort before the ones
   it had just read. That is the ordinary way to meet the first cause.

## Decision

### 1. `epoch.carry`: hand one member the keys it was never given

A new control kind, `epoch.carry`: a member, and a list of `(epoch, key)` pairs,
each key sealed to that member alone (a hybrid box, like every other sealed
key, so the post-quantum suite is untouched). At most 32 keys in one carry.

It is valid when an admin writes it, the member exists and is not removed, and
the list is not empty. It gives the member nothing it should not already be
able to read: the same admin could have put the same keys in a `member.add`.

The control state keeps, for each member, the lowest epoch it was given a key of
by the genesis, a `member.add` or a rotation (its `floor`). The member's **gaps**
are the epochs from its floor up to the current one that it was given no key of.
A valid carry fills the epochs it names, once every rotation has been judged, so
that the order of the clocks cannot decide whether a carry counts. A carry for an
epoch that does not exist gives nothing and does no harm.

Why a floor and not "every epoch": an admin MAY withhold old epochs from a new
member (spec 02, History for new members). Carrying only from the first epoch
the member was given keeps that choice. A recovery member made by
`recovery.replace` gets a floor from the rotation that follows it, so new
words never reach back before the old ones stopped.

### 2. Who writes it, and when

During `sync`, after the pull and before anything else this device writes, an
admin that is not removed and is not the recovery member looks at the gaps. For
each member with a gap it holds a key of, it writes one carry: newest epoch
first, up to 32 keys, sealed under the newest epoch the member already holds.
Next sync carries the rest.

**Only if the member can reach the admin's chain.** A device takes an author's
entry in after every entry before it, and it finds those by the keys it holds.
If this admin has written anything under a key the member lacks, the carry would
sit behind an entry the member cannot fetch, and the state would say the member
holds a key it never receives. So such an admin writes none. The admin that
admitted the member nearly always qualifies: it wrote the add before it heard of
the new key, and it carries first thing in the `sync` that teaches it the key.
If no admin qualifies, the member waits (G-250). The reachability rule is the
reason the carry is written before anything else: a carry first keeps the
admin's chain open.

### 3. A rotation for everyone is only for two cases now

`needs_rotation` is true when a removed device holds a key of the current epoch
(`exposed`, as ADR-0030) or when a member was given no key at all (`keyless`).
A member that holds some key and misses another is a gap, fixed by a carry. The
rotation costs a key for every member, so it is kept for what only it can do:
taking a removed device out of the current key, and reaching a member nobody can
seal a key to under a key it holds.

When both are needed the carry is written first, so the rotation's own entry
can be sealed under the current epoch.

### 4. A rotation that skips an epoch waits for the epoch to move

When replay reaches a rotation more than one epoch above the highest so far, it
is set aside, not refused. Each time a rotation raises the epoch the set-aside
entries are looked at again, in replay order. Only when nothing else can raise the
epoch is the rest judged as it stands, and then a rotation that really skips an
epoch is invalid, as before. So the verdict on a rotation no longer depends on
whether the clock put it before or after the one it follows. Still a pure
function of the entries held: every replica that holds the same entries gets the
same verdicts and the same state hash.

### 5. A device stamps with what it has read

When a device writes an entry, its clock is the larger of its wall clock and
the newest stamp of any author it holds, leaving out a stamp more than 24 hours
ahead of its wall clock (spec 03 already says this; the node did not do it). The
entry it writes after reading something therefore sorts after it, even when the
device's own clock runs behind. This closes the usual way into the first cause.
A far-future stamp is still left out and still sorts last (G-136 stays open),
but under point 4 it no longer costs anyone a key.

## Format

No existing payload changes. `epoch.carry` is a new control kind and the payload
is `[device, [[epoch, sealed key], ...]]`, the same shapes as `member.add`.
Vector V021 holds an example and `conformance/check_vectors.py` encodes it
independently. Two replicas on different versions would disagree: an older one
reads `epoch.carry` as an unknown control kind (invalid), and judges a skipping
rotation in clock order. As in ADR-0030 there is no circle with real data yet,
so there is no migration; one that held real data would need a new
`format_version` on the genesis.

## Consequences

* A member admitted while the key changes reads what was written in the gap,
  once an admin it can reach has synced. The cost is one carry, about 1.2 KB per
  key, instead of a key for every member.
* The state never says a member holds a key that no admin it can reach has sent.
  That is the point of the reachability rule, and it is why G-250 is written
  down.
* A carry is not proof. It holds a sealed key and nothing that tells the member,
  or another admin, whether the key is the right one. An admin is trusted with
  every key already, so a wrong carry is a bug or an attack by an admin, and it
  harms one member's reading. G-252 records the check value that would close it.
* Each device's entries after a long offline stretch take the stamp of the newest
  thing it read, within a day of its wall clock. That is the spec, and it is what
  the simulator already did.

## What would make us revisit

* A circle where the admin that admitted a member has often written under a
  newer key by the time it hears of a gap. Then reachability (G-250) is the
  common case, and the member needs a way to name a folder it holds no key of
  yet, or a heal that goes through an admin chain it can read.
* Sibling keys of one epoch (G-251) turning up in real use: the add and the carry
  would have to say which rotation each key belongs to.
* The first real circle where a member is stuck waiting. A health line (G-254)
  would then be worth the code.
