# ADR-0056: A hub on the open internet: a post-quantum hello, a waiting room, and one command to run it

Status: proposed 2026-12-23 and built. Builds the step ADR-0043 kept for later. Amends ADR-0023 (the hello), ADR-0047 (no wait on a public hub) and ADR-0045 (what a file counts). Changes no spec and no circle format.

## The problem

Two phones on mobile data cannot reach each other: the carrier stands between
them. So a circle that is not on one Wi-Fi needs one machine with a public
address. Until now we told people not to put the hub there, and to use a tunnel
or a VPN. A record keeper's relative will not set up either.

## Value at scale

One small rented machine, about the price of a little data each month, keeps a
farm's records reachable from anywhere. A cooperative that already runs a server
can carry many circles on it, one service each. Without this, a circle that is
apart syncs only by carrying files.

## What changes on the open internet

1. **Anyone on the path can record, and keep the recording.** ADR-0043 named
   this as its trigger. The only post-quantum protection was the secret in the
   link line, and a line is shown on screens and pasted into chats.
2. **Anyone can knock, from as many addresses as they like.** 64 silent
   connections from four machines filled every place the hub had.
3. **Scanners learn what answers.** The hub said "this hub speaks only the
   secure road" to any web request.
4. **Logs gather.** The hub wrote callers' network addresses.

## Options for the post-quantum step

| Option | Extra bytes | Stands up to a leaked line | Notes |
|--------|-------------|----------------------------|-------|
| X-Wing on every connection, hub key fixed | about 1.1 KB each | yes | ADR-0043's estimate. A quiet day in the background (48 rounds) pays 54 KB more, about a third on top |
| X-Wing on every connection, new key each time | about 2.3 KB each | yes | Also survives theft of the hub's key later. Twice the price, forever |
| A second secret carried in the circle | none | partly | The first device and a restore have no circle yet, and a removed member's copy needs its own rotation |
| **X-Wing once, then a secret handed over inside that channel** | about 2.7 KB once for each link secret | yes | No screen ever shows the second secret |

## Decision

### The hello

1. A hub has an X-Wing key (`hub.kem`). The link line names it by 16 bytes of
   its SHA-256: `khub://<hub key>.<fingerprint>:<secret>@host:port`. A device
   that holds a line with a fingerprint never connects without it, so nobody on
   the road can talk it down. An older command refuses such a line outright.
2. The device asks for the key once: `KBNK`, 16 random bytes and an HMAC of
   them under the link secret. The hub says nothing to anyone else. The device
   checks the answer against the line.
3. It then opens with `KBN2`: an X-Wing ciphertext in front of the usual Noise
   message. The channel's pre-shared key is
   `HKDF-SHA-256(salt = link secret, ikm = X-Wing shared secret, info = "kibiina-hub-pq/1" || SHA-256(ciphertext))`.
   The pattern stays `Noise_IKpsk0`. X-Wing takes the slot where the secret sat,
   as ADR-0043 said it would (hard rule 1).
4. Inside that channel the device asks `GET /?resume` and gets
   `HMAC(hub's resume key, link secret)`. Later connections use `KBN1` as
   before, with the pre-shared key
   `HKDF(salt = link secret, ikm = resume secret, ...)`. They cost no extra
   byte. The hub refuses `?resume` on a channel made from the link secret alone.
5. When the link secret changes after a removal (ADR-0043), the resume secret
   changes with it. A removed device cannot work out the new one.
6. Every new line, on any hub, names the key. A home hub still takes a line
   without it, so devices linked before this keep working. A public hub does not.

### The rooms

7. A connection waits in one room until it proves itself, and only then takes a
   place among the circle's connections. A full waiting room makes way for the
   newcomer by shutting the oldest waiter of whoever holds the most places. A
   caller whose hello was good moves to a landing that strangers cannot push it
   out of, and a replayed hello gets no further, since it cannot seal the next
   frame. This holds on every hub, not only a public one.
8. One device holds at most 8 connections, the newest ones.

### `kibiina hub --public`

9. Only the secure road, only post-quantum. No answer at all, not one byte, to
   anyone who does not get through the hello. No wait before turning a caller
   away: the wait was for keys a person picked, and this road has none. No
   search on the local network. IPv4 and IPv6 from anywhere.
10. It needs `--address` (a machine behind a provider's network cannot see its
    own public address) and an owner named before it starts.
11. No hub, public or not, writes a caller's network address in its log.
12. A file counts at least 1 KiB against a member's share, so a member cannot
    fill the disk with millions of tiny files.
13. `scripts/hub-service.sh` installs it as a locked-down systemd service in one
    command, and keeps the link line out of the journal
    (`--no-line`, `--show-line`).

## Consequences

- A recording of the road stays closed to a future quantum computer unless it
  also breaks X-Wing, or gets the hub's resume key or a device's copy of a
  resume secret. A device's copy sits beside the circle's records, so a thief
  of the device already has more.
- The hub's X-Wing key is fixed. Someone who takes `hub.kem` from the machine
  and holds the line and a quantum computer can open what they recorded (G-598).
- A recording of the first contact shows the hub's public key and nothing else
  about the circle.
- A line is 33 characters longer (G-144).
- A lost `hub.pq` on a device costs 2.7 KB, once.
- An attacker who can open connections faster than a device's first packet
  arrives can still slow it (G-601). The tries it survived in this build are in
  `docs/HUB.md`.
- One hub serves one circle. Many circles on one machine are many services
  (G-599).

## Not tried

Loopback and one container's own address only. No public address, no real small
server, no real systemd, no phone on mobile data (G-600).

## Revisit

- If hubs hold what would hurt for decades, rotate `hub.kem` through the circle
  the way ADR-0043 rotates the secret.
- If cooperatives run dozens of circles, serve many rosters from one process.
