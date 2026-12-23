# ADR-0049: Kept files: old versions, changes made apart, and a sweep that does not trust dates

Status: accepted 2026-12-23 and built (overnight batch H). Follows ADR-0036 and
ADR-0037. It does not answer ADR-0042: which version is the newest is still
decided by replay order. ADR-0042, accepted and built later the same day,
changes that. Records now carry what they were made from, `keep.over` is read
and no longer written, and a sweep counts along what replaced what.

## The problem

A person with one phone and a poor link keeps the farm book as a file. Four
things could hurt them:

* A phone dated far ahead saved a few versions, and `kibiina sweep --yes` then
  deleted the real ones from the store (G-396, reproduced by a test).
* Two people changed the book apart. One figure won and nothing was said (G-057).
* The losing figure was still in the history, and no command could get it (G-285).
* A record can claim any size, and `fetch` found out by filling the disk (G-281).

Also, `keep` from a folder that had not fetched saved its untouched old copy
over somebody else's newer one (G-410).

While building the second fix, another turned up: the next `sync` of any device
that still held a swept piece sent it straight back, at the cost of the data
(G-403).

## Value at scale

Every circle that keeps files. The cost is one small entry per `keep` run that
changes something (about 100 bytes a changed file, sealed once), one per sweep
that removes something, and no extra round trip. Nobody has to remember anything.

## Decisions

1. **A sweep counts versions by writer as well as by date.** A version stays if it
   is among the newest N of its path in replay order, **or** among the newest N
   that its own device wrote (by the number in that device's log, which no clock
   changes). The days window counts the writer's date **or** the time the pieces
   reached the swept store, whichever keeps more. A date more than a day ahead is
   not believed. A sweep therefore only ever keeps more than before.
2. **A writer notes what each version was made from** (`keep.over`): the version
   its folder last held. A folder remembers that in two small files under the
   device's home. Two versions made from the same one, apart, are said once in
   each folder, with the command that gets the other back. A save made after
   being told is noted as made from both, which settles it. Nothing about which
   version wins changes. The same memory stops a folder that has not fetched from
   saving its untouched old copy over a newer version, which `keep` did before.
3. **A sweep notes what it removed** (`keep.retired`) and puts the note in the
   store it swept. A device that has the note does not send those pieces again,
   does not count them as waiting, and may `tidy` its own copies. Asked for such a
   version, it says "retired on <date>". The newest version of a path by each
   writer is never treated as retired, whatever a note says.
4. **`kibiina versions` and `kibiina bring-back`** list every version and write one
   to a new file. Nothing is ever written over.
5. **`fetch` looks at the free space first**, before anything is read from a
   store. A file that does not fit is left out and said, smallest files first, so
   one huge claim cannot crowd out the rest. `--ignore-space` skips the check. A
   piece bigger than its record allows is refused.

Both new records are ordinary entries of app-defined kinds (ADR-0004). A build
that does not know them skips them. No format, spec, vector or state hash
changes.

## Options not taken

* **Refuse or reorder far-future entries.** That changes replay order, which is
  ADR-0042's question and waits for the maintainer.
* **List what a record replaces inside the record** (ADR-0042, `keep/2`). Old
  builds could then not read any kept file. A separate note costs a few bytes more
  and breaks nothing. If ADR-0042 is accepted, its field can take over from
  `keep.over`.
* **Refuse the whole fetch when one file does not fit.** One wrong claim would
  then stop every other file.

## Consequences

* A circle where several devices write the same path keeps up to N versions for
  each of them, including devices since removed (G-407).
* Warnings start with versions written by this build. Older versions have no
  note and are never called a clash.
* On a system where free space cannot be asked (Windows), nothing is checked
  (G-405).

## What would make us revisit

A backup circle where versions kept for old devices cost real money. Then an
admin's "forget this device's versions" would be the next step.
