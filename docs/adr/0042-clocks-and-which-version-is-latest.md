# ADR-0042: A wrong clock must not decide which version is the latest

Status: proposed. Not accepted and not built. It answers G-136, and names G-393 and G-396.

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

## Question for the maintainer

Yes to keeping replay order as it is, and making each record say what it
replaces (instead of the order-by-arrival fix in G-136)?
