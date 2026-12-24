# ADR-0045: Give each device a share of the hub, and never turn records away for pictures

Status: accepted by the maintainer on 2026-12-23 and built (`kibiina-net`,
`share.rs`). It answers G-394 and the hub side of G-045 and G-096.

## The problem

Any member who may write can fill the circle: a broken app in a loop, a phone
that sends every picture it has, or someone who means harm. The hub has one limit
for everybody (1 GiB by default). When it is full it refuses everything, so one
device's pictures stop another device's milk records from being backed up
(G-394). A budget exists only as a setting inside an app, on the writer's own
phone, which is exactly the phone that may be wrong (G-045).

## Value at scale

The hub is a farm's old laptop or a cheap rented disk, shared by everyone. The
failure is silent for most people and costs the whole farm its backup, not only
the person who caused it. Records are tiny (a busy author writes a few MB a
year), pictures are not (about 200 KB a page). Keeping the two apart protects the
thing that cannot be taken again.

## Options

| Option | For | Against |
|--------|-----|---------|
| A budget in a control entry, judged by every device (G-045 as written) | Travels with the circle | A protocol change. Devices cannot tell what is a picture (ADR-0004). Records over budget would have to stop counting, which loses a farmer's record without a word. A shared folder cannot enforce it anyway |
| A budget each writing device obeys | Easy | Stops only honest, working devices |
| **A share enforced by the hub** | The hub knows who is calling (ADR-0023) and sees every byte. No protocol change | Protects the hub road only |

## Decision

Enforce it at the hub.

1. **Room kept for records.** Of the hub's total, the last 128 MiB takes only
   records. Pictures and kept files (`blobs/`) are refused before that.
2. **A share per device per 30 days,** for devices listed as `member`: 200 MiB of
   pictures and kept files (about a thousand record book pages) and 16 MiB of
   records. Admin devices have no share, so a new hub can be filled and a restore
   works.
3. The person starting the hub can change both numbers, or turn them off. A named
   device can be given more, for a backup job.
4. A refused upload says why in plain words. The pictures stay on the phone and
   are sent later, and health turns amber when they wait (ADR-0022).
5. The roster carries no new field at first. The numbers are settings of the hub.

## As built

* The hub tells pictures from records by name: `blobs/` is pictures and kept
  files, everything else is records.
* The room kept for records is 128 MiB, or an eighth of a limit under 1 GiB.
* A named device has no share at all (`--no-share <number>`), rather than a
  larger one of its own.
* The count is by the hub's clock, by whole days, in `hub.shares`. A clock that
  ran ahead and was put right cannot keep a device out for good. A wrong clock,
  a deleted file or a damaged one only gives a share back early.
* An upload in flight holds its whole size, so many connections at once cannot
  pass a share. Two tries at the same name and bytes hold it once: on a poor
  link a phone sends again before the hub has noticed the first try broke, and
  it must not be told its share is full for that (G-844).
* A client that was turned away sends no more of that kind for an hour.
* A status on a device with a hub and no folder counts the pictures the hub had
  no room for at the last sync, so health can turn amber without asking the hub.
* A file named like a directory is refused (G-475): without that, one small
  upload by any member would have blocked everyone's, shares or not.

## Consequences

* The hub keeps a small count per device.
* A shared folder or a memory card has no share. There, removal is still the cure
  (G-096).
* The share limits how fast a bad device can fill the hub, not what it already
  stored. A store never deletes on its own.
* Phones are not protected from a member who writes too much, beyond ADR-0022.

## What would make us revisit

A real circle hits the default share in honest use, a hub is run for people who
do not trust each other (then shares must be visible and set by the circle), or
circles mostly sync by folder.

## The question that was asked

Is a share enforced by the hub enough (records always get through, no protocol
change), or must the limit travel inside the circle so every store follows it?
The maintainer said yes to the hub.
