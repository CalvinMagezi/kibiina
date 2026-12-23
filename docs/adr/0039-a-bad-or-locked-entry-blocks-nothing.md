# ADR-0039: A bad or locked entry blocks nothing, and every key is named and can be found

Status: proposed 2026-12-22. Amends ADR-0030 and ADR-0031 and spec 02, 03 (check
7) and 05. Settles G-019, G-250, G-251, G-252 and G-254. New gaps: G-333 to
G-335.

## Context

Four ways for one device to read less than the others, all found in review.

1. **A payload that does not open** (G-019). For epoch 0 the entry was refused.
   The author's later entries then had nowhere to go: each was "out of order"
   for good. Worse, a device that had stored such an entry before it held the
   key could not open its own database afterwards, because every start runs the
   checks again and this time refused it.
2. **An admin's chain the member cannot walk** (G-250). A member takes an
   author's entry only after every entry before it, and finds those by the keys
   it holds. An admin that wrote under a new key before it heard of a member
   could not carry that key to it: the carry sat behind entries the member could
   not fetch. If the admin that admitted the member was gone, the member waited
   for good.
3. **Two keys for one epoch** (G-251, G-252). The state counted keys per epoch,
   so a member with one of two sibling keys counted as covered. A carry held no
   way to tell a right key from a wrong one.
4. **Silence** (G-254). A member that waited for a key said nothing.

This is the farm's ordinary day: two phones are offline, one admin takes a
departed worker out, the other adds the new one. The new worker's phone is the
one that cannot read today's milk.

## Decision

### 1. Check 7 never refuses

An entry whose payload opens under no key held is stored and pending, whatever
its epoch. Its signature already says who wrote those bytes. Every replica then
holds the same chain whatever keys it has, which is also what checks 1 to 6
already do (ADR-0012: keep the evidence, decide separately what counts). The
payload is never shown, and a device that holds every key of the epoch says the
record was damaged when written.

### 2. A key check

`H("circle/v0/key-check", circle_id, epoch, key)` is written beside every sealed
epoch key: a check per key in `member.add` and `epoch.carry`, one in
`epoch.rotate`. The key is 32 random bytes, so the hash gives nothing away, and
SHA-256 keeps 128 bits against a quantum search.

The state then knows which of an epoch's keys each member was given, so a
member owed a sibling is carried that one, and no admin carries the same key
twice. A member compares the check after opening a box and keeps no key that
does not match.

### 3. Keys are also left in the store, sealed to the member

For each member that was not given a key by the genesis, an add or a rotation,
an admin that holds it writes the circle id and those keys, sealed to the member
with the same hybrid box as everything else, under a name the member can work
out from its own public key (spec 05). It is the recovery pointer's shape and
box, so stores and the hub need no change.

The member looks only when something is waiting or missing. What it finds is a
hint and nothing more, since anyone who can write to the store could have left
it: the keys say which folders to read. The entries in them go through every
check, and the key is kept once a rotation in the log names its check (or, for
epoch 0, the genesis opens under it). This also repairs a carry that sealed the
wrong key.

So the reachability rule of ADR-0031 is gone: any admin with the key carries it.

### 4. Health says it

`health` says "some records are still closed to this device: an admin needs to
sync", or that a key sent to this device does not work, or that records were
damaged when written. Each turns green to amber.

## Format

The check is one more element at the end of three payloads. The shorter forms
are still read, so circles written before this keep working, counted per epoch
as before. **Older builds do not read the longer forms**: to them the entry is
a bad control payload, and their state differs. Every device in a circle has to
be updated together. The only circles that exist are lab circles, so the format
version is not raised (G-333). Vectors V019 and V020 changed verdict, V029 is
new. The snapshot's `RULES` went to 4, so every device checks everything once.

## What we weighed

* **Publish the blocking entries again under an older key.** No new kind of
  file, but a removed member holds the older key and would read the headers of
  what was written after it left.
* **A check value only, no drop.** Settles G-251 and G-252 and leaves G-250.
* **Keep refusing epoch 0 and repair the chain another way.** There is no other
  way that keeps one chain per author.

## Consequences

* A member admitted during a key change reads the gap after one sync by any
  admin that holds the key, whoever admitted it.
* The store sees one more opaque directory per member that was ever owed a key,
  with about 1.3 KB in it. It learns that some device was owed something.
* An admin does one small write per such member, once a day.
* A rotation whose box for one member is wrong is still not repaired: that
  member says so, and nothing sends the key again (G-334).

## What would make us revisit

* A circle with real data that cannot be updated all at once: then the genesis
  needs a new format version.
* Stores where a stranger can write: the drop directory, like the segment
  directories, could be filled with junk (G-335).
