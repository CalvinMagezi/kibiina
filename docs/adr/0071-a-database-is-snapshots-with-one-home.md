# ADR-0071: A database is snapshots with one home

Status: proposed. Built on 0036 and 0004.

## Context

The owner wants small apps, with their databases, to run on devices in their own
circle and not at a hosting company. A server database is one live file that one
process writes. Kibiina is the opposite shape: every device writes its own log
and the logs are merged (ADR-0002, ADR-0008). Merging two copies of a database
that both took writes is not something a file can do.

What a circle can do well is carry copies of it, sealed, to other devices, and
say which one device is the live one.

**What problem, for whom, at what scale?** An app must outlive the laptop it
runs on, without a rented server and without a person remembering to copy files.
One owner and a few small apps today, over links that are sometimes slow or
paid. So a change must cost about the size of the change, and nothing may need
a new service.

## Decision

1. **One home.** Each database has a name and one device that keeps it, its
   home. The first device to keep a name is its home.
2. **Snapshots, not replication.** `db keep` takes a consistent copy (SQLite's
   online backup, or whatever a command prints, such as `pg_dump`) and keeps it
   as sealed parts. `--every` repeats that beside `sync`.
3. **A person moves the home.** `db take NAME FILE` writes the newest snapshot
   to a new file and records that the home is now this device. Nothing elects a
   home and no timeout moves it: there is no clock or vote to do it with
   (ADR-0002), and a wrong guess would make two live databases.
4. **Terms decide which snapshot counts, not clocks.** Each move is a new term,
   one more than before, and names the snapshot it started from. The newest
   snapshot is the latest one by the home of the current term. What an old home
   saves after the move stays in the log, is listed, and is never "in use".
5. **The restore drill is a command.** `db check NAME` rebuilds the newest
   snapshot on any device, checks it (a SQLite file is opened and checked) and
   throws it away.

### Records

Two kinds, both reserved names (ADR-0066). The payload is lines of text, the
first one `db/1`, and a reader refuses anything it does not expect.

* `kibiina.db.home`: `name`, `term`, and `from` (the id of the snapshot a move
  started from, absent in the first term).
* `kibiina.db.snapshot`: `name`, `term`, `source` (`sqlite` or `dump`),
  `total`, `identity` (as in ADR-0036), and the blob reference of the manifest.

### Parts

The manifest is that of ADR-0036, first line `dbparts/1`, with parts of 8 KiB to
128 KiB where ADR-0036 has 32 MiB. A part that did not change is not sealed or
sent again.

A SQLite file is cut every 64 KiB, because its pages stay in place. A dump is
cut where its bytes say: a rolling sum over the last bytes, with a table made
from the circle's current key (label `circle/v0/db-cut`). With fixed cuts, one
changed row in a 4.3 MB Postgres dump sent all 4.3 MB again, because the row
moved and everything after it shifted. With cuts that follow the bytes the same
change sent 155 KB. The table is keyed so that a store cannot run the same cut
over a file it guesses and compare the part sizes.

## Consequences

* What was written after the last snapshot is lost with the home. This is a
  backup that is quick to bring up, not a replica.
* The person stops the app on the old home after a move. The old home stops
  keeping the database once it has synced, and says so.
* Two devices that take the same database while apart make the same term. The
  log orders them, and both see the same answer after they sync. The one that
  lost is told the home is elsewhere.
* Old snapshots are never removed (G-855).
* Files an app keeps outside its database (uploads) are not part of this.
* Older builds show the two kinds as written by a newer one (ADR-0066).
* The manifest is sent whole with each snapshot. It is about 140 bytes a part,
  so a few kilobytes for a 4 MB database and a few megabytes near the 1 GiB
  cap.

## What would make us revisit

A database that changes too fast for snapshots (then ship the write-ahead log),
or an app that must keep serving with no person present (then something has to
decide that the home is gone, which needs a third voter).
