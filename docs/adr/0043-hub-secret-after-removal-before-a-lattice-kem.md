# ADR-0043: Change the hub's secret after a removal, and keep the lattice KEM for later

Status: accepted 2026-12-23 and built. The lattice step it kept for later is built in ADR-0056. It answers G-140 in part and amends
ADR-0023 point 7.

## The problem

The hub's secure road gets its protection against a future quantum computer from
one secret in the link line. A removed member keeps that line. The roster stops
them connecting, but if they record the farm's Wi-Fi afterwards and own a
quantum computer later, they can open the recording. The same is true of anyone
who finds the line in an old chat.

What they would learn is small: names of sealed files, sizes, times and which
devices talked. The records and pictures inside are sealed again with keys the
road never sees (ADR-0019), so they stay closed.

## Value at scale

A farm or a shop changes staff. Today each removal leaves one more person who
holds the road's only long term secret, and nothing ever replaces it. Fixing
that helps every circle that has ever removed anyone, and costs the user no
extra data on ordinary syncs. A lattice KEM protects one more case (the line
leaked and nobody was removed) and costs about 2.3 KB on every new connection,
forever, on links people pay for by the byte.

## Options

| Option | Extra bytes | Protects against a removed member | Protects against a leaked line, no removal |
|--------|-------------|-----------------------------------|--------------------------------------------|
| Leave it | none | no | no |
| **Change the secret after a removal** (and on request) | a few KB once per removal | yes, for traffic after the change | only after someone runs the change |
| X-Wing inside the handshake, hub key fixed | about 1.1 KB a connection, plus 1.2 KB once to learn the key | yes | yes, until the hub's own KEM key is stolen |
| X-Wing inside the handshake, a new key each connection | about 2.3 KB a connection | yes | yes |

The reason for waiting in G-140 (suite 2 was not merged) is gone. X-Wing is in
the build. The question is only whether the bytes are worth it.

## Recommendation

Do the secret change now. Keep the KEM as the next step with a trigger.

1. After a removal, an admin device draws a new hub secret and writes it into the
   circle as an ordinary data record, sealed under the new epoch key. Devices
   pick it up with their normal sync. A removed device cannot open it, because it
   never gets the new key. The protocol does not read the record.
2. A hub that runs as a member (`hub --every`) reads the record itself, and
   nothing extra travels. A blind hub is sent the secret by the admin device,
   sealed in a suite 2 box (X-Wing) to a key the hub offers. Sending it bare
   inside the old channel would hand it to the same recorder.
3. The hub keeps the newest secret and the eight before it, for devices that were
   off. Only devices on the roster get an answer, as today. A device on an old
   secret connects once, syncs, and moves to the new one.
4. A device further behind than that needs a new link line, and the command says
   so in plain words. So does a restore from paper words with an old line.
5. `kibiina hub --new-secret` does the same by hand when a line has leaked.

## Consequences

* A catch-up connection made with an old secret is only as private as that
  secret. It carries one device's backlog, once.
* A few more hellos to try on the hub when a device is behind. The hub is a
  laptop or a small server, and there are at most nine secrets.
* A printed link line goes stale after removals.
* A small change to the hub road. No change to entries, segments or vectors.

## What would make us revisit (build the KEM)

Any one of these: hubs on the open internet become the normal setup rather than
the farm's own Wi-Fi, an app whose file names and times are sensitive in
themselves (health, money transfers) is built on this, or lab numbers show 2.3 KB
a connection does not matter to anyone. When built, it uses X-Wing in the slot
where the secret sits now, and no handshake of our own design (hard rule 1).

## Decided

The maintainer said yes on 2026-12-23: build the secret change, keep the KEM.

## As built

* The record is written by the first sync of an admin device that sees a removal
  the newest record does not name, not by `remove` itself. So a removal made on
  any build, or learned from another admin, is covered. It waits while a removed
  device still holds the current key (ADR-0030).
* The record names the removed devices. When two admins remove people at the
  same time, the record that names the most removals wins, then the newest.
* A device keeps up to three earlier secrets for a hub that has not heard yet,
  and drops them once the hub answers to the newest.
* The hub numbers each secret by the removals it was drawn after, so an admin
  device that is behind cannot put an old one back in front.
* `kibiina hub --new-secret` writes into the circle when the hub is one of its
  admins (with `--every`). A plain hub cannot, so it throws the old secrets away
  and every device links again.
* A blind hub offers its X-Wing key inside the channel. About 2.5 KB once for
  each removal.
* A record is about 100 bytes, plus 72 for each removed device.
