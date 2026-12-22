# ADR-0041: The hub slows a wrong try and shuts nobody out, takes a short owner number, and lets an admin raise a level

Status: proposed 2026-12-22. Amends ADR-0021 point 6 (the lock-out), ADR-0023 points 4 and 5, and ADR-0038 point 4. Changes no file format and no spec. Closes G-138, G-143 and G-298, and narrows G-142.

## Context

Three things about the hub hurt the people it is for.

1. **One stranger could close the door on a whole circle.** Ten wrong tries
   from an address shut it out for a minute. Behind a tunnel, a VPN or one
   phone company address, everybody shares it. Ten bad requests a minute kept
   a farm out for as long as someone cared to send them. The documented way to
   reach a hub from the internet is a tunnel.
2. **An unclaimed hub goes to whoever is first.** `--owner` stops that, but it
   wants 64 hex digits typed from one screen to another, so people skip it.
3. **A hub with a list made by an older command stayed wrong.** It held the
   recovery member as a plain member (G-298). An admin with nothing new to say
   could not cure it, because the hub only takes a higher version.

## Decision

1. **No address is shut out.** A wrong proof, a hello that fails and a device
   that is not on the list are held for `fail_delay` (2 seconds) and then
   turned away, with the socket kept open meanwhile so nothing is learned
   sooner. A right caller never waits. The held connection keeps its slot, so
   the caps that exist (64 in all, 16 for one address when the hub is on the
   network) also cap how fast anyone can try: 8 a second for one address, 32 a
   second in all. The log says so once a minute for each address.
2. **`kibiina hub --expect <number>`.** The number is the first 16 hex digits
   of the owner device's channel key, in fours. `kibiina status` shows it
   before the device has seen any hub. While the hub has no owner, only a key
   that starts with it may claim the hub. It is refused with `--owner` or
   `--every`, which already name who decides. Fewer than 16 digits is refused:
   64 bits is past anyone making a key to fit, and the key is not secret but is
   not published either.
3. **At the same version an admin may raise a level.** The list must name the
   same devices and no level may go down. Anything else at the same version is
   refused as before. An admin device resends when the list it would send
   differs from the one it last sent, not only when the version moved.

## Options we weighed

| Option | For | Against |
|--------|-----|---------|
| Lock out by device key instead of address | Names the offender | A guesser makes a new key each try. A bad hello has no key |
| A longer or growing delay for each address | Slower guessing | The shared address again: one stranger makes the honest wait |
| Keep the lock-out, only for loopback off | Nothing to build | Behind a tunnel the hub is on loopback and the address is one for all |
| **A fixed delay, no memory** | A stranger costs the circle nothing | Guessing is faster than it was |

## Consequences

- Guessing is faster than under the lock-out (G-343). The keys the hub makes
  have 192 or 256 random bits, so it changes nothing for them. A key a person
  picks for the old road through `KIBIINA_HUB_TOKEN` is the exception. A
  captured proof on that road could already be tried offline, far faster.
- A stranger can still hold connection slots by saying nothing, or by being
  turned away over and over. That was true before (G-224). Behind one shared
  address they hold the slots the circle would use. The delay is far shorter
  than the 15 seconds a silent connection may already hold.
- A removed device in a retry loop costs the hub a sleeping thread and no more.
- A restored or just invited device that is not listed yet waits 2 seconds on
  each of its tries.
- The same version rule gives an admin no power it did not have: an admin may
  already send a higher version with any content. Two admins whose lists differ
  at one version can raise a level that the other had lowered, until they sync
  with each other and the version moves.
- Update the hub before the admin device. An old hub refuses the same version,
  the admin notes it as sent, and it is sent again only after a circle change
  (G-345).
- Run on loopback only, on one machine (G-346).

## Revisit

- If the lab shows a hub on a cheap phone struggling with 32 failed hellos a
  second, lengthen the delay or cap the waiting connections apart from the
  working ones.
- If a hand-picked key for the old road turns out to be common, refuse weak
  ones at start.
