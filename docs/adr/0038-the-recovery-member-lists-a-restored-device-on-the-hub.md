# ADR-0038: The recovery member lists a restored device on the hub, and an unlisted device no longer counts as a failed try

Status: proposed 2026-12-22. Amends ADR-0023 points 4 and 5 and its consequence on the lock-out. Changes no file format and no spec. Closes G-288. Amended by ADR-0041 (no caller is counted or shut out any more, and an admin's next sync cures an older hub's list).

## Context

A hub on the secure road (ADR-0023) talks only to devices on its roster. A
blank device holding the eight words gets in with the recovery member's key,
which the roster lists as an ordinary member, and so it can read and write
the circle. That was the whole design of restore through a hub.

The first lab round (G-288) found what it left out. A restore makes a new
member with a new key (spec 06, ADR-0014). The hub has never heard of that
key. The restored device's next `kibiina sync` or `kibiina fetch` is refused
at the door. Only an admin device can tell the hub about a new key, and the
case restore exists for is the one where every other device is lost. So the
device that got everything back could not use the hub again, and the words
could not fix it.

A second thing made it worse. The hub counted each hello from a key it did not
list as a failed try for the address (G-143). The client tries six times and a
person tries again. Ten failed tries shut the address out for a minute, so
the admin device that finally did sync was refused too, and the person saw
the same message with a different cause.

## Options we weighed

| Option | For | Against |
|--------|-----|---------|
| Leave it: an admin device must sync first | Nothing to build | The lost-everything case never works. Restore through a hub is a promise we make in `docs/HUB.md` |
| The hub lets any listed member add keys to its roster | No new rule for the recovery member | Any member, even one the circle has removed but the hub has not heard of yet, could add devices and push the version up so the real admin is refused. Many more people hold member keys than hold the words |
| A new level `recovery` that may only add | The words get the least power | A new word on the wire. And "only add" breaks when the circle has already removed a device the hub still lists, the very case after a lost phone. The words already let their holder make a new admin of the circle (restore does it), so the limit protects nothing |
| **List the recovery member as an admin, and have a restore send the roster** | No wire change. The words give no power over the circle they did not already give. Works with a hub that holds only the hub | The words can now also cut devices off the hub (not the circle). An older hub's roster still lists the recovery member as a member (G-298) |

## Decision

1. **The roster lists the recovery member as an `admin`.** `Profile::hub_roster` marks it so. Nothing changes on the wire or in the hub's rules.
2. **A restore through a secure hub ends by sending the roster, as the recovery member.** `kibiina restore` already has the recovery member's channel key, which is how it got in. After the restore has read the circle, written its own `member.add` and synced, it sends the roster its log gives, which now lists its own new key. It records that it did, so the first `kibiina sync` does not send it again. From that moment `sync` and `fetch` work on the device's own key.
3. **If the roster cannot be sent, the restore still succeeds and says what to do.** The records are back. The message names the two ways out: an admin device runs `kibiina sync` once, or, when every other device is lost, the person who runs the hub moves its `hub.roster` aside and restarts it, and the restored device runs `kibiina sync` first, because an empty hub belongs to the first device that gets through (ADR-0023 point 4).
4. **A device that passes the handshake but is not listed is not a failed try.** It holds the link line's secret, so it is not guessing, and there is no 256 bit key to guess. The hub still answers it with nothing, but no longer counts it against the address. It writes one line to its log for each such key each minute, saying that the device is not on the list and that an admin device's `kibiina sync` adds it. A wrong secret, a bad hello or a wrong proof still counts, and still shuts the address out for a minute after ten.
5. **The client's message when the hello fails** now says that a device that is an admin adds this one when it runs `kibiina sync`.

## Consequences

- With only the hub left, `restore --hub`, then `sync` and `fetch`, work at once, and no listed device is shut out on the way.
- The eight words can now change the hub's roster. They could already make themselves an admin of the circle, remove any device from it and read everything, so this adds one thing to what a stolen set of words can do: cut other devices off the hub until an admin device sends the roster again. That is a nuisance, not a leak. The hub still holds only sealed files.
- Hubs whose roster was written before this change list the recovery member as a member. A restore against such a hub cannot send the roster (G-298). It says so and gives the way out from point 3. Any circle change by an admin (an invite, a removal) raises the version and sends a roster that lists the recovery member as an admin, which cures the hub.
- A hub that is run as a member (`--every`) sets its own roster from its own copy of the circle, and now lists the recovery member as an admin too.
- The per-address lock-out is narrower (G-143): unlisted devices behind a shared address no longer shut out the listed ones. A scanner that holds the link line can still make the hub do a handshake each try, within the connection caps (G-224).
- Nothing in this was run on a real device (G-300). The tests run the restore through a real hub process on loopback.

## Revisit

- If a hub should accept a roster change at the same version from an admin, so old hubs cure themselves with no circle change (G-298).
- If the words should have less power at the hub than an admin device, add a level that can add and cannot remove, once the lab shows that case is worth a new word on the wire.
