# ADR-0042: A wrong clock must not decide which version is the latest

Status: accepted 2026-12-23 and built. It answers G-136 and G-393. G-396 was
already fixed by ADR-0049. See "As built" at the end.

## The problem

Phones often have the wrong date. A battery dies, someone sets the year by hand,
or a thief sets it far ahead on purpose. Replay order is the hybrid clock (spec
03), so anything that says "the newest one wins" believes that date:

* **Kept files.** A version stamped 2090 is the file for everyone, for good. A
  removal stamped 2090 means the file cannot be kept again. Saving a fix with a
  correct date does nothing.
* **Sweep.** `kibiina sweep` keeps the newest versions by the same order. A few
  future-stamped versions push the real ones out of that count, and real
  versions older than 14 days are then deleted from the store (G-396).
* **Heartbeats.** A device's own clock never goes back. After one write with a
  far future date it thinks it was never quiet, so it stops sending heartbeats
  and other devices see it as lost (G-393).

The removal pin does not undo entries below it, so removing the device does not
repair this.

## Value at scale

Every circle, for its whole life. The person affected is the one who saves a
correction and sees the old wrong figure come back, or who loses an old version
to a sweep. They cannot diagnose a date problem on somebody else's phone. The
cost of the fix below is about 32 bytes on a kept file record that replaces an
earlier one, and no extra round trip.

## Options

| Option | For | Against |
|--------|-----|---------|
| Order a suspect entry by when it arrived (the fix written in G-136) | Small | Each device receives entries at a different time, so two devices would show different "latest" values from the same history. This breaks the one promise that replicas agree. Not safe |
| A rule in replay order that caps a stamp using other entries | Fixes every app at once | There is no trusted time in the log to cap against. A format or rule change that old builds would disagree with |
| An admin entry that says "distrust this device's clock from seq N" | Deterministic, admin decides | A new control kind. Someone has to notice the problem and understand it |
| **Each record says what it replaces** | No protocol change. A person can always fix things by saving again. Also shows real conflicts (G-057) | Every app that means "latest" has to follow the rule. Old builds cannot read the new record |

## Recommendation

Leave replay order alone. Decide "latest" by what the writer had seen, not by
the date.

1. A kept file record (`keep.file`, `keep.gone`, `keep.big`) lists the entry ids
   of the versions of that path the writer could see and is replacing. The
   format name changes to `keep/2`.
2. A version that another one replaces is not the latest, whatever its date. The
   versions nobody has replaced are the tips. With one tip, that is the file.
   With two or more, two devices changed it apart: replay order picks what is
   written to disk, and the command says so.
3. Saving again replaces every tip the device can see. So the answer to "a wrong
   value will not go away" is always "save it again".
4. `sweep` never retires a tip, and counts "newest N" along the replaces chain.
5. Apps follow the same rule in their own payloads: a correction names the record
   it corrects. This goes in the app guide. The protocol still never reads
   payloads (ADR-0004).
6. Separately and soon: warn once when an entry is more than a day ahead, and
   make "has this device been quiet" use a local note of its last heartbeat, not
   the stamp on its own last entry (G-393). Neither needs this ADR.

Releases are not affected: they use version numbers, not clocks.

What this does not do: a member who means harm can still write new versions that
replace nothing, and a future date makes those win the tie until somebody saves
again. Removal stops new ones. Control entries keep their present rules.

## Consequences

* All devices in a circle need the new build before `keep/2` records are
  readable. An old build counts them as unreadable. No circle holds data we must
  keep yet (ADR-0007), so now is the cheap moment.
* No change to the format of entries, the state hash or the vectors.

## What would make us revisit

An app that needs "latest" for records written far apart by devices that never
see each other, where asking a person to pick is not possible. Then the admin
"distrust this clock" entry is the next step.

## The maintainer's answer

Yes, 2026-12-23: keep replay order as it is, and make each record say what it
replaces.

## As built

The record is `keep/2`, with these lines between `path` and the rest
(`kibiina-node::keep_links`):

```text
(from <entry id>)*   what this version was made from: what the folder held
(over <entry id>)*   other tips the writer could see and is replacing
```

* **Two lists, not one.** The recommendation above has one list. A save must
  replace every tip the device can see, or a far-dated one it never put in the
  folder would still win. But the other writer must still hear that a change was
  made apart. `from` keeps that: ADR-0049 finds clashes by it, `over` only
  decides which version is in use.
* **Entry ids, not a device and a number.** An id is a hash of the sealed entry,
  so nobody can name a version before it exists. A number could be guessed, and
  one record could then beat everything a device will ever write.
* **In use** is the tip that comes last in replay order. `keep`, `fetch`,
  `versions` and `bring-back` all follow it. `keep` says when it replaced a
  version dated more than a day ahead.
* **Old `keep/1` records are still read.** One with a `keep.over` note was made
  from what the note says. One without replaces the earlier `keep/1` versions,
  as "the last one wins" did when it was written. A new save can replace any of
  them, so a wrong value already in a circle goes away by saving again.
  `keep.over` is no longer written.
* **Sweep** never retires a tip. It counts the newest N back from the version in
  use along what replaced what, and still counts N for each writer (ADR-0049).
* **Heartbeat** (point 6): each device notes when it last wrote by its own clock.
  A noted time later than now counts as quiet. The warning about dates ahead was
  already in `status`.
* **The app guide** (point 5) is in `docs/CONSUMERS.md`.

Cost: about 70 bytes of record for each version replaced, in practice one or two
lines, no extra entry and no extra round trip. `keep.over` entries are gone, so
a save costs one entry less than before.

One limit to know. If an entry stops counting (its author was removed, and it is
past the removal), what it replaced is a tip again, and if it is dated ahead it
wins. Saving again settles it.
