# ADR-0022: A trusted snapshot for opening, and "safe" that counts honestly

Status: proposed 2026-12-05. Amends ADR-0008 (the log is still the truth, a note
speeds up checking it) and ADR-0012 (a replica may turn away entries that do not
count, past a limit). Settles G-037, G-031, G-044 and G-022 as far as code can.

## Context

Two things in the December audit decide whether a farm on a cheap phone can
trust the layer for years.

**Opening gets slower every year.** Opening a circle checks every stored entry
again. Almost all the time is the signature check. 20,000 entries took 4.2 s in
Chromium and about 17 s with the CPU slowed to a cheap phone, so a farm that
writes 20,000 a year passes a minute in its fourth year (G-037).

**"Your data is safe" was too generous in some places and too strict in
others.** A phone that only reads never counted as a copy (G-031). Pictures
that had not been sent were not a risk at all, though a lost phone loses them
(G-044). And a removed or demoted member could fill a replica with evidence
that never counts (G-022).

## Decision

### 1. A sealed note of what this device has already checked

After a device has checked an entry, it keeps a small note: for each author,
the newest seq checked, that entry's id, and a hash chain over every
`(id, signature)` up to it. The note is sealed with XChaCha20-Poly1305 under a
key made from the device's own secrets (`H("circle/v0/local-snapshot", "key",
seed, secret)`), with the circle id bound in. It lives in the device's small
settings (`snapshot/v1`), so the browser writes it with the same journal as
everything else. It is local. It is never sent to a store, a hub or a peer.

**What the note trusts.** That this device's own earlier checks were right, and
that nobody who can write the device's key file has altered it. Someone who can
do that can already sign as the device and read every key it holds, so the note
adds no power to them beyond editing what this one device shows. Their entries
still go through every check on every other device. The note trusts nothing
from a peer, a store or a hub.

**How an open uses it.** The device hashes the stored entries again and compares
them with the chain. If an author's chain matches, the signature check is
skipped for that author's entries, except:

- every control entry (who may write is decided there, and there are few),
- a rolling slice of the others, at least 128 entries or 1/32 of them, which
  moves on every open, so every signature is checked again within 32 opens
  (the audit),
- every entry newer than the note, which covers a crash between writing entries
  and writing the note.

The other six checks (circle, id, chain, role, payload opens) run for every
entry on every open. An id is hashed again from the stored header and
ciphertext, so a changed payload is found whatever the note says.

**When it checks everything.** No note, a note this device cannot open (another
device's, or damaged), another circle's note, a note made under other rules
(`RULES` in `snapshot.rs`), a chain that no longer matches (that author only),
or the person runs `kibiina check`. Any failure of any check refuses the open,
as before. A wrong note can only cause more work, never less checking of an
author whose entries changed.

**The rules number is the migration lever.** Raise `RULES` whenever a change to
the checks, to who may write what, or to a signature suite means an entry that
passed before might not pass now. Every device then checks everything once. The
suite id work (ADR-0019) must do this.

**Why not anchor the note to a signed checkpoint.** A checkpoint is another
member's statement. The device's own earlier check is a stronger basis for its
own copy. Checkpoints are also being reworked (ADR-0019, point 3). A blank
device joining a big circle still checks everything once, while it syncs
(G-092). A later version can let a device start from a checkpoint signed by two
admins, and that is a larger trust decision that belongs in its own ADR.

### 2. A reader's copy is counted

Every member may write the reserved `kibiina.heartbeat` kind, whatever the
role, with an empty payload (spec 02, spec 06). Readers and contributors with no
allowed kinds therefore send the daily heartbeat, and other devices see their
copy move. This changes check 6 by one rule. Entries from a role that may write
nothing else are "light": a replica keeps up to 4,096 of them per author (eleven
years of daily heartbeats). Older replicas judge a reader's heartbeat invalid
and keep it as evidence, and they still see the author's newest seq move, so
they count the copy too. Health says how many fresh copies are read-only.

### 3. Pictures not yet sent are a risk

The app or the folder keeper counts sealed pieces that are on this device and
in no store (pieces, bytes, age of the oldest) and tells the report. Younger
than a day they are listed. Older than a day, or of unknown age, the circle is
amber. Older than a week it is red. The browser records the time a piece was
made. Pieces saved before this change have no time and read as unknown. The
circle cannot see another device's waiting pieces.

### 4. A limit on what a replica keeps of entries that do not count

A replica turns away a new entry (`OverQuota`, a local refusal, not a verdict)
when its author has used up the allowance for entries that would not count:
entries the author may not write (removed, demoted, wrong kind) and light
heartbeats. 4,096 entries or 2 MiB per author. Authors no `member.add` has named
yet share one allowance of 20,000 entries or 16 MiB, because a new device's
entries can arrive before the entry that adds it. Entries an author may write
are never limited, so an honest circle never meets this. The state hash covers
only entries that count, so replicas that keep different evidence still agree
on history. A turned-away entry is refused for good, not held as waiting, so a
hostile author cannot make a device fetch the same segment on every sync.

`status` lists every author's entries and bytes, the part that does not count,
and anyone turned away.

## Consequences

- Open time, 20,000 records, real SQLite, one core: 1.13 s checking everything,
  0.14 s with the note. Chromium on the same machine, page start to the list
  being readable: 4.2 s before, 2.3 s now. With the CPU slowed 4x: 16.8 s before,
  8.1 s now. What is left is mostly not signatures (G-090).
- Each open and each write rewrites a note of about 100 bytes per author.
- The note adds no public-key cryptography, so it adds nothing to the
  post-quantum problem and takes nothing from it.
- A demoted device that writes while it may not, past the limit, makes a hole in
  its own chain, and entries it writes after being promoted again would wait for
  the hole (G-094). Apps must not write while the role forbids it.
- A live writer has no limit. A member who may write can still fill a store, and
  removal is the cure (G-096).

## Revisit

If the audit slice costs a noticeable pause on the cheapest phone at 100,000
entries, make the slice time-boxed. If a real circle meets the limits, raise
them with the numbers written here. If the first sync of a big circle on a cheap
phone is too slow, decide on starting from a signed checkpoint (G-092).
