# ADR-0065: A carried file can bring a device back

Status: accepted 2026-12-23 under the maintainer's instruction to clear the
debt and take the recommended answers. Amends ADR-0013 (what a `.circle` file
holds) and spec 06. Closes G-535.

## Context

A `.circle` file is the one way to move a circle with no server and no shared
folder. It held sealed segments and keys left for members, but no recovery
pointer. So a blank device with the eight words and the file had no way in: the
words open the pointer, and the pointer holds the keys.

For a family with one phone, a card with eight words and a file sent to a
relative's chat, this is the whole backup. It did not work.

## Decision

1. **Export writes the recovery pointer**, the same sealed box a store holds
   (spec 06), and the tombstones for replaced words. Nothing new in the file
   format: it is a store in one file, and a store has these.
2. **`kibiina restore --file <file.circle>`** runs the restore of spec 06
   against the file.
3. **The file is updated** with the new device: every file it held, plus what
   export writes now. A second restore from that file reads the first one and
   signs after it, not beside it.
4. **The person is told to bring back one device at a time**, and asked to
   confirm when they are at a keyboard.
5. A file made before this has no pointer. It is refused with that reason, and
   the fix is to make a new one on a device that still has the records.

## Consequences

* Whoever holds the file **and** the eight words can read the circle. Before,
  they also needed a store. That is what a backup is for, and the card already
  says the words are the key. The file alone opens nothing, as before. The box is
  X-Wing (suite 2), and guessing the words from the file costs the same
  Argon2id work as guessing them from a store.
* The file is about 1.3 KB larger.
* The browser build has this road too (`restoreFromFile`). A page cannot write
  over the old file, so it asks the person to save a new one in its place.
* A file has no shared place where two devices can take turns (ADR-0017). Two
  restores from two copies of one old file both sign at the same seq. If those
  two devices later meet, the recovery member's log is forked, one of the two is
  not counted, and the words stop adding devices. A surviving admin can make new
  words. Logged as G-841.
* Pictures and kept files are not in a `.circle` file, so this road brings back
  records only. Logged as G-840.
* The file is a snapshot. Words replaced after it was made still open it, and a
  device brought back that way is not counted by devices that saw the change.

## Not chosen

* **Restore that reads but does not sign** until a shared place exists. It
  removes the fork risk and leaves a family with no server unable to write.
* **A new entry form for the recovery member** that may repeat a seq. It changes
  the log rules in spec 03 to fix a case the file update covers.

## Revisit

If a fork from two file restores is seen, or when the apps make restores common
enough that the warning is not enough.
