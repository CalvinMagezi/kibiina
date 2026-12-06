# ADR-0030: Two removals at once both hold, and a rotation heals what a race leaves

Status: proposed 2026-12-06. Amends ADR-0012 (what counts as a valid rotation) and
spec 02 (concurrent control entries) and spec 03 (ingest check 7). Settles G-134
and the gaps found while fixing it (G-179 and G-200 to G-203). Posts the format question
to the maintainers: see "Format" below. G-179 and G-201 are settled by ADR-0031,
which replaces point 5 below.

## Context

The December red-team review found one serious hole (`docs/RED-TEAM-2026-12.md`,
G-134). Removal is a `member.remove` entry and an `epoch.rotate` entry that
carries a new key, sealed to every member who is left. Two admins who each
remove a different member before they have heard of each other both write a new
key for the same epoch number. The rule was "a rotation goes up by one", so only
the first in replay order counted. The other admin kept its own key, because a
device skipped any epoch it already held. The result, on a real profile with two
admins and two writers:

* the admins could not read each other (each wrote under a key the other did
  not use),
* the member the winning admin did not know was removed still held the key that
  counted, and read new records.

A farm with one admin is not exposed. It is real the day a second admin exists,
and a malicious admin can set it up on purpose.

The red-team report proposed three things: keep every key given for an epoch, a
small `epoch.carry` entry to hand over an orphan key, and a healing rotation. We
keep two and drop the third. The loser's rotation already carries its key, sealed
to the other admin, so nothing needs carrying as long as that rotation is kept
and read. That is simpler, and it adds no new entry kind.

## Decision

### 1. Every valid rotation counts, and an epoch can have several keys

`epoch.rotate` is valid when the author is an admin (as today) and its epoch is
at least 1 and at most one above the highest epoch so far. Two rotations to the
same epoch are **siblings**: both are valid, and both keys belong to the epoch.
At most eight rotations count per epoch (`MAX_ROTATIONS_PER_EPOCH`); more are
invalid, so one admin cannot fill every replica with keys.

The control state keeps, for each epoch, the valid rotations in replay order and
**who each one sealed its key to** (`rotations`), and who has been given a key of
each epoch by the genesis, a `member.add` or a rotation (`holders`). Both are
pure functions of the control log, so every replica that holds the same entries
holds the same state (ADR-0012 still stands).

### 2. A device keeps every key it is given, and tries each

A device opens the box addressed to it in every valid rotation, not only the
first one for an epoch. It keeps all the keys. An entry of an epoch opens under
any of them. Segments are listed under every key's directory (spec 05), which
the segment tags already allow, since a tag follows the key.

An entry that cannot be opened now may only be waiting for a key that has not
reached this device yet. So ingest check 7 changes: **at epoch 0 a failure to
open still refuses the entry** (there is one key, the genesis's, so a failure is
a bad entry, and vectors V019 and V020 stand). **At any later epoch an entry that
does not open is held as pending**, like an entry whose epoch key is missing
(S14), and opens when the key arrives. Refusing it would leave a hole in the
author's chain that no later key could fill. The signature already says who wrote
the bytes, and a pending entry counts against its author's allowance (G-022) like
any other.

### 3. What is sealed under which key

New records, and the segment and picture directories of a new epoch, use one key
of the epoch: for a record, the smallest key (by bytes) among those a **currently
valid rotation** gave this device. Devices that hold the same keys choose the
same one, and a key from a rotation that was later judged invalid is never
chosen, so a removed admin's key cannot become the key the others write under.
A device that holds only an invite's keys, or no rotation of the current epoch,
uses the smallest key it holds for the epoch.

### 4. A removed device that still holds a key of the current epoch is healed

`exposed()` is the set of removed members who were given a key of the current
epoch. It is not empty exactly when some rotation, or the add of a member since
removed, reached a device that was later removed. After a race it holds the one
removed member that each admin did not know about.

While it is not empty, an admin that is not removed and is not the recovery
member writes **one more rotation** to the next epoch, sealed to every member who
is not removed (the recovery member included). It happens during `sync`, after
the pull, so no extra word is needed from a person. The new rotation's own entry
is sealed under the newest epoch whose key every recipient holds, so a member
who only holds an older key can read it (see 5).

After it, the current epoch's holders are exactly the members who are left, so
`exposed()` is empty on every replica that hears everything. If two admins heal
at the same time they write siblings of the next epoch, both sealed to the same
people, and nothing more is needed. If another removal is still on its way, the
same rule runs again when it arrives: one healing rotation per removal learned
late, at most. A removed admin's rotation (above its pin) is invalid, so its key
never joins the holders and never triggers a heal.

What this does not fix, and cannot: records written under a key a removed device
holds, before this device heard of the removal, stay readable to that device.
Removal stops the future, not the past (spec 02). The window is the time the two
admins were apart plus the time until one syncs.

### 5. A member admitted while a key change was in flight is reached too

`unreached()` is the set of members, not removed, who were given no key of the
current epoch. It is the second thing a healing rotation fixes. It happens when
an admin invites a device with the keys it holds while another admin rotates.
The healing rotation seals the new key to that member too. The member can read
what is written after it. What was written under the in-flight key before the
heal stays unreadable to it (G-179).

## Format

No byte of any payload changes. `epoch.rotate` has the same fields. What changes
is the verdict on two kinds of rotation that used to be invalid: one to an epoch
that already has a rotation, and one to an older epoch. Two replicas that run
different versions would judge them differently and so would disagree on the
state hash.

No circle of real data exists yet (the pilot has not started), so there is no
migration. The spec text for 02 and 03 changes in the same pull request, and
the vector set gains the cases below. If a circle that holds real data ever has
to move across a change like this, it is a new `format_version` on the genesis,
which spec 03 already reserves. That is a decision for the maintainers, and it
is cheaper to take it now than after the pilot starts.

The hybrid post-quantum suite is untouched: a sealed key is still a hybrid box
(spec 01, ADR-0019) and the keys are still 32 random bytes. A harvest-now
attacker who records a removal today still needs both halves of the box to read
the new key.

## Consequences

* A second admin is safe to add. Both removals hold on every replica that hears
  everything, and the admins read each other throughout.
* Cost: one extra rotation per race, at most one per admin, each about 1.2 KB
  per member that is left (hybrid boxes). At the limit of three admins and a
  dozen members that is under 50 KB, once, on a rare day.
* A device keeps more than one key for an epoch, so the recovery pointer and an
  invite carry every key. Both grow by a hybrid box per extra key, only after a
  race.
* Every `sync` of an admin looks at `needs_rotation()`. The check is a lookup in
  state the replay already built.
* Ingest check 7 is weaker at epochs above 0: an unopenable entry is kept, not
  refused. A member can fill its own allowance with such entries and no more
  than it could with valid ones.
* A spamming admin can write rotations that include a removed member and make the
  other admins heal each time. It costs it one entry and each honest admin one
  rotation, and an admin can be removed. We accept it and record it (G-202).

## What would make us revisit

* A real circle where admins are rarely online together: the window in which a
  removed device can read new records grows with it. A rule that stops writing
  under a key known to be exposed, or a `epoch.carry` that gives late members the
  keys they missed (G-179), would then be worth building.
* More than three admins. The count of siblings and the heal rule both assume a
  small group, as ADR-0012 does.
* A second admin whose clock is far from the first (G-136, G-201). A rotation
  that sorts after a later epoch's rotation is invalid and its key is lost to
  the others.
