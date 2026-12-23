# ADR-0037: Retiring old versions of kept files from a store you own

Status: accepted 2026-12-21 (option 3, as recommended; built as `kibiina sweep`). Proposed 2026-12-20. Follows ADR-0036 and G-280.

## Context

A nightly backup kept in a circle (ADR-0036) leaves a new set of parts in every
store each night. A compressed or encrypted archive made fresh each night shares
almost no parts with yesterday's, so a 2 GiB backup adds about 2 GiB a night.
Nothing is ever deleted from a store (spec 07), so a year is three-quarters of
a terabyte on the home laptop and on the rented server. That is the next thing
that stops a backup circle from being usable, and it costs real money on a
rented disk.

The log keeps every entry forever, and an entry about an old version still
names its pieces. Retiring a version must not make the log lie: a device must be
told plainly that an old version's pieces are gone, not "waiting for the
network" for ever.

## Options

1. **A delete verb in the protocol.** A signed "retire" entry plus a delete on the
   blind store. It touches the one rule every store relies on (a name, once
   written, never changes), every store implementation (folder, hub, HTTP,
   buckets) and the threat model: a delete is the first thing a stolen writer
   key could use to do harm. Biggest change, widest blast radius.
2. **A new circle for each period.** Make a backup circle per quarter and throw
   away the old circle's whole store folder. No protocol change. But every circle
   has its own eight words and its own members, which is a lot to ask of a
   person each quarter, and the app must know which circle is current.
3. **The keeper sweeps its own store.** The device that runs the hub or owns the
   store folder is a member of the circle, so it can read every entry, work out
   which pieces the newest N versions of each path still need (the manifest
   lists a big file's pieces), and delete the rest from the folder it owns, with
   ordinary file deletion. Other stores the keeper does not own (a rented
   server) are cleaned by the same command run where they live, or by
   `rsync --delete` from the cleaned one. The protocol, the spec and the blind
   store's rules do not change: a store you own can always be tidied by you.

## Recommendation

Option 3. It needs no new trust and no new verb, and a person who has the key
and the disk is exactly who may decide what the disk holds. The safeguards it
must have:

- Only a member that holds the epoch key can work out what is referenced, so a
  stranger running the command on a copy deletes nothing (it cannot name a piece).
- It keeps the newest N versions per path (default 3) and every version newer
  than D days (default 14), and never touches a piece younger than 7 days, so a
  piece sent just before its entry arrives is not taken for an orphan.
- If any manifest it needs cannot be read, it deletes nothing and says so.
- It lists what it would delete first (`--dry-run` by default; `--yes` to do it),
  and prints the bytes it will free.
- A device asked for an old version whose pieces are gone says "retired on
  <date>", never "waiting for the network". The entry stays; only the pieces go.
  (Today no command asks for an old version: `fetch` writes the newest one, which
  a sweep always keeps. The wording waits for the verb that restores an old
  version, G-285.)

## Consequences if accepted

- A backup circle is bounded: roughly N times the size of the backup.
- Old versions beyond the window cannot be restored. That is the point, and the
  app (HQ's backup) must say how many versions it keeps.
- Deleted pieces are gone from that store for good. Other copies are only as
  safe as someone's `rsync --delete` is correct, so the first run is always a dry run.
- G-280's `tidy` and this sweep are separate: `tidy` frees a device's own sealed
  copies, `sweep` frees a store.

## Revisit

If a store that cannot be reached with file deletion (a bucket with no delete
right, or a store nobody owns) must hold backups, option 1 is the way and needs
its own ADR with the threat model written first.

## As built

`kibiina sweep [--dir <folder>] [--keep N] [--days D] [--yes]`, in
`kibiina-node/src/keep_sweep.rs`. The folder defaults to the hub's store, then
the shared folder. Nothing here changes the protocol, the spec or the blind store.

- A **version** is one `keep.file` or `keep.big` entry. A removal entry is not a
  version. The newest N per path (default 3, at least 1) and every version written
  in the last D days (default 14, by the entry's own clock) are kept.
- It removes only pieces that a **retired** version names and no kept version
  names. A piece nothing in the log names is left alone, so a photo of a record,
  or a piece that arrived before its entry, is never taken for an orphan. The cost
  is that a circle which keeps other blobs in the same folder must not be swept
  carelessly: a kept file whose bytes equal a photo's would share its pieces
  (G-284). Sweep backup circles, not circles that also hold photos.
- It reads each kept big file's manifest, from this device's pieces or the store,
  without keeping a copy. If it cannot read what a kept version needs, or the log
  holds entries it cannot read or has no key for, it removes nothing and says why
  (the command exits with an error).
- A retired big file whose manifest cannot be read (already retired, or not here
  yet) is left alone and counted. Its parts go before its manifest, so a cut
  sweep never leaves parts that no list names.
- A piece younger than 7 days is never removed. A dry run is the default: the
  report says the pieces and bytes, and `--yes` does it.
- A writer who is a member can add versions of a path and so push an honest
  version out of the newest N. The day window covers the last D days and members
  are trusted to write the files already (ADR-0036), so this adds no new power; the
  dry run is how a keeper sees an odd count first.

Changed by ADR-0049: a sweep also keeps the newest N of each writing device,
counts the time pieces reached the store, and notes in the log what it removed.
