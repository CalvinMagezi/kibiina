# ADR-0017: Restore takes a numbered turn, and lost words can be replaced

Status: accepted 2026-12-05. Settles G-030 and G-034.

## Context

Two things could shut a circle out of its own recovery.

1. Every restoring device has the recovery member sign a `member.add` for it. The recovery member is one author with one log. Two blank devices restoring at the same moment, an owner and a relative on the same afternoon, would both sign the next seq. That is a fork, and every replica quarantines a forked author, so the recovery member would be unusable from then on, for exactly the day it was needed.
2. If the words are lost while the devices work, nothing let anyone make new ones. The circle would stay one lost card away from losing its only way back, with no remedy.

## Decision

1. **A turn before the write.** A restoring device asks the store for a numbered claim (`<tag>/claim-<next seq>-<attempt>.claim`) with put-if-absent, the one operation every store must do atomically. The device that wins writes its `member.add`. A device that loses reads the log again until the winner's entry appears, then takes the next number. Nothing new is needed from the store, and the log is never rewritten.
2. **An abandoned turn expires.** A claim holds the time it was made. After 15 minutes with no entry behind it, the next device tries attempt + 1 and wins or loses the same way. A device whose battery died costs the others a wait, not a lock-out.
3. **A new control entry, `recovery.replace`.** Signed by an admin, it closes the current recovery member at a pin, so what the old words signed up to the pin counts and nothing after, and makes the named new device the recovery member. There is always exactly one current recovery member. Spec 02 has the rules.
4. **The key changes with it.** The admin seals a fresh epoch key to everyone who is left, the new recovery member included, so the old pointer, which the old words can still open, reaches only what was written before.
5. **The old card says so at once.** A tombstone file, sealed to the old recovery key and holding no key, sits where the old words look and sorts first. A restore with the old card finds it, and refuses before it has taken anything from the store. A store that hides the tombstone is caught by the second check, which is every replica's own reading of the log. The restore test applies the same check, so a pass always means the newest card works.
6. **A plain warning for stolen words.** Replacing protects what is written after. It does not take back what the old words could already read, if the thief can read the store (G-048). The apps say so.

## Consequences

- Restores are slower when contested: a device waits for the turn, with a bounded wait and a plain message.
- The store gains small `.claim` files in the recovery directory. They hold a time and random bytes and nothing else, and are never deleted in v0.
- A circle can change recovery words any number of times.
- The restore test and a real restore refuse a replaced card the same way.

## Revisit

If claims pile up, retire them when the entry behind them is seen. If 15
minutes is too long for a person on a bad link, shorten it with a reason here.
