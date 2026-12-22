# ADR-0041: An overtaken restore sends nothing, a restore can be run again, and a person can take over a dead one

Status: proposed 2026-12-22. Amends ADR-0017. Changes no file format and no
store rule: the claim files of spec 06 are as they were. Closes G-049, G-323
and G-324.

## Context

A restore signs as the recovery member, so two devices restoring at once take
turns with a numbered claim in the store (ADR-0017). A claim older than 15
minutes with no entry behind it is abandoned. Trying to reproduce G-049, "a
person waits 15 minutes for a dead device", showed two worse things.

1. A device whose turn had expired could still send what it had signed. A very
   slow link is enough. Two different entries then sit at one seq in the
   recovery member's log, every replica quarantines it (spec 03), and the
   eight words stop restoring. This is the one thing the words must never do.
2. A restore that broke after it had read the circle could not be run again.
   The device said it was already in a circle, so "try again" was not true.

## Decision

1. **The claim is a fence.** A device notes the claim it signed under before it
   writes the entry. Before it sends anything as the recovery member, on any
   later sync, it lists the claims for that seq. A higher attempt means someone
   else has the turn: it marks the restore lost, for good, and sends nothing.
   It looks at the start of the sync and again just before it sends.
2. **It sends only where it can look.** While its entry waits to be sent, the
   recovery member's log goes only to a store that lists its claim. A second
   road (a folder, when the turn was taken on a hub) does not get it until the
   first has it.
3. **A restore can be run again** on the same device until it has finished. If
   the entry was already signed, the second run only sends it.
4. **A person can take over.** `kibiina restore --take-over` treats a claim
   older than 2 minutes as abandoned. The person says the other device has
   stopped, and if they are wrong, point 1 is what holds. The age is judged in
   both directions, so a holder whose clock was far ahead can still be taken
   over.

## Consequences

- A device that was overtaken has to start again in an empty place. It has
  lost nothing, since it never had anything that was not in the store.
- The check and the send are two steps. A holder that looked, and is still
  sending while another device waits out 2 minutes and finishes, can still
  fork the log. That needs one small segment to take minutes to upload, and a
  person to say the device had stopped. A store that could refuse a write
  under an old claim would close it, and would be a new store rule.
- A device running an older build has no fence. Do not take over from one.
- A folder that another service copies between devices is not a place where
  put-if-absent means anything across devices (ADR-0017 already depends on
  it). The fence sees a rival only once its claim file has arrived.

## What would make us revisit

A fork of a recovery member's log in the field, or a store that can fence
writes itself.
