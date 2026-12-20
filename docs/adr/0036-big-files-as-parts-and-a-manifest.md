# ADR-0036: A file bigger than one blob is kept as parts and a manifest

Status: accepted 2026-12-20. Builds on spec 07 and ADR-0016. Closes G-279.

## Context

`kibiina keep` saved every file under a folder as one blob (spec 07), and a blob
is at most 32 MiB. Photographs of record pages are far below that. A backup is
not: an encrypted copy of one app's database is hundreds of megabytes after a
year, and it is the first thing a person with little money and a poor
connection must be able to hold in two places they trust, without trusting
either place to read it. The first consumer asking is an assistant app that
makes a backup every night and wants one copy on a home laptop and one on a
rented server. It could cut its own files to size, but then every app would
write its own cutter, its own list of parts and its own bugs about a half
written restore.

## Decision

1. **The blob limit stays at 32 MiB.** Spec 07 and the protocol are not touched.
   Nothing here changes how a blob is sealed, named or stored.
2. **A big file is cut into parts of exactly 32 MiB, the last one shorter.** Each
   part is sealed as an ordinary blob, so the same part twice is stored once,
   and a part that did not change costs nothing the next time.
3. **A manifest blob lists the parts**: for each, its size, epoch and content
   hash, then its piece names. The manifest is itself sealed as a blob and is
   small (under 20 MiB for the biggest file, usually a few kilobytes).
4. **One entry of kind `keep.big` names the file.** It holds the path, the total
   size, the manifest's blob reference and an *identity*: a hash over the total
   and every part's content hash, in order. The entry stays a few kilobytes
   however big the file is, so the 1 MiB limit on an entry is never near.
5. **A file of 32 MiB or less is written exactly as before** (`keep.file`), so
   existing circles, entries and readers do not change. The cap on a big file is
   16 GiB.
6. **A reader that does not know `keep.big` skips it**, as it skips any kind it
   does not know (G-282). Nothing in the core, the sync road or the hub reads it.
7. **Checked before anything is written**: every number in the entry and the
   manifest must agree (the total, the part sizes, the part count, the number of
   pieces per part), every piece is hashed against its name before it is kept,
   every part is opened and checked against its content hash, and the parts'
   hashes must give the identity in the entry. The file is written next to its
   place and renamed over it, so it appears whole or not at all, and a run that
   is cut off leaves nothing half written.
8. **Memory stays near one part.** Sealing and opening go a part at a time. The
   file on disk is read twice when it changed (once to see that, once to seal)
   and not at all when it did not.
9. **`fetch` never replaces what was not kept first**, the same rule as for small
   files. The identity of the file on disk is worked out the same way for both.

## Consequences

- An app can keep a backup folder in a circle and get the same resume, dedupe and
  blind-store properties as for photographs, with the cost of a change in
  proportion to what changed, if the backup is written so that unchanged
  regions stay in the same place. A compressed or encrypted archive made fresh
  every night usually is not, and costs the whole file each time (note this to
  any app that wants to save bytes).
- The sealed copy of a kept file is held on the device as well as the file
  itself (G-280). For small files that was cheap. For backups it is not, so
  `kibiina tidy` gives the space back once every shared place holds the piece.
  It is a command, not a side effect of sync, so a person or a nightly job
  decides when; an app that keeps backups should run it after each sync.
- A member who may write can claim a file as big as 16 GiB. Memory is bounded,
  disk is not (G-281).
- `docs/FUZZING.md` gains the target `keep_big`, which reads hostile entries and
  manifests.

## Revisit

If a real backup is over 16 GiB, raise the cap and re-check the manifest's size
(about 70 bytes of text per 64 KiB piece). If a backup tool needs byte ranges
inside a big file, add them as a separate kind, not as a change to this one. If
backups pile up in the shared place faster than anyone can pay for (nothing
retires an old version yet), that is the next design.
