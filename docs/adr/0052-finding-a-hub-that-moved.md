# ADR-0052: A hub that changed its address is found again, with no typing

Status: proposed 2026-12-23 and built. Amends ADR-0021 and ADR-0023 (how a
device reaches the hub). Changes no spec and no circle format. Closes G-087.

## The problem

The link line holds one address. A router hands the keeper's laptop a new one,
or everyone moves to a phone's hotspot, and every phone stops syncing until
somebody copies a new line from the hub to each of them. The people this is for
will not do that. Records stay on one cheap phone, which is the one place they
must not stay. It costs nothing to the person when it works, and weeks of
unsent records when it does not.

## Options we weighed

| Option | For | Against |
|--------|-----|---------|
| mDNS (Bonjour, NSD) | Standard, the router need do nothing | Announces a service name to everyone on the network, so anyone learns a Kibiina hub is here. Android does not resolve `.local` for a static program (G-123). A large protocol to own or a large library to carry |
| A hub that broadcasts itself every few seconds | Simple | Speaks to strangers all day, costs battery, and marks the network |
| A rendezvous server or a public relay | Finds hubs across networks | A third party that sees who talks to whom. The app plan forbids it |
| **A device asks, only a hub with the secret answers** | Silent until needed, carries no name, two small packets, our own code on `std` and one tiny crate | Only works inside one network. Some Wi-Fi blocks devices from each other |

## Decision

1. **The device asks. The hub never announces.** When no address it has works,
   a device on the secure road sends a 32 byte question by UDP to the broadcast
   address of each of its networks and to the all-nodes IPv6 group of each
   link, on the hub's port number. It asks three times in a second and a half,
   because Wi-Fi drops broadcast.
2. **Nothing in a packet names anything.** The question is 16 random bytes and
   a 16 byte HMAC-SHA-256 over them. The answer is a 16 byte HMAC over those
   random bytes and the hub's TCP port, then the port. The key is
   `HMAC(link secret, "kibiina-find/1" || hub public key)`. Only a holder of the
   link secret can ask or answer. Two questions from one device look unrelated.
   This is symmetric cryptography from the crate we already use, so a quantum
   computer changes nothing here (hard rule 1: no new construction).
3. **An answer is a hint, never a proof.** The device connects to the answer's
   source address and runs the Noise hello of ADR-0023 with the pinned hub key.
   A false or spoofed address fails there and reveals nothing: the device's own
   key is encrypted to the hub's key. So spoofing can delay, and no more. A
   machine that took the hub's old address now costs one try and no longer ends
   the connection attempt.
4. **The device remembers where the hub answered** (`hub.seen`, eight
   addresses, mode 0600), and only after the hello worked, so the list holds
   nothing a stranger chose. It tries the last one first. It is not part of the
   circle and is in no bundle or export. A new link line clears it.
5. **The hub answers little.** Only asks from a near address (private,
   link-local, carrier NAT, unique local), never the internet. Never the same
   question twice. At most 20 answers a second. The answer is smaller than the
   question, so it cannot be used to flood anyone. `kibiina hub --hidden`
   answers nothing. A hub on one machine only (loopback) or with only the old
   shared-token road does not answer at all.
6. **A line may hold several addresses**, `@host:port,host:port`, up to four.
   `kibiina hub --address NAME` adds a public name or a VPN address. The hub
   prints one address unless asked, because a list of every interface would be
   mostly noise (containers, virtual machines).
7. **IPv6.** A hub opened with `--lan` also listens on IPv6 on the same port,
   for the secure road only, and takes near neighbours only there. The internet
   does not get a new door just because a router passes IPv6 in.
8. **Which address the hub prints.** The system's way out if it is a home or
   office network, else another private one. A phone that shares its mobile data
   as a hotspot prints the hotspot address, not the mobile data one.
9. **`if-addrs`** (MIT or BSD-3, over `libc` and `windows-sys`, both already in
   the tree) lists the machine's networks. `std` cannot, and without it a
   question reaches only the default network, which misses the hotspot case and
   all of IPv6. `rustix`, already used, makes an IPv6-only socket. Both are in
   `kibiina-net` only. `kibiina-core` gains nothing.

## What it does not do

- It does not cross networks. A device away from home still needs a public hub,
  a VPN or a carried file.
- A network that keeps devices apart (guest Wi-Fi, some routers) answers
  nothing, and there the old line or `--address` is the way (G-529).
- The browser app cannot send UDP, so it does not look (G-530).
- A captured question, sent again to a hub that has restarted, is answered. It
  shows that the same hub is there, to someone who already recorded it (G-531).
- A removed device holds an old secret and can learn where the hub is until
  eight secret changes have passed. The hub's list still refuses it.
- An observer on a network sees that a device sometimes sends 32 random bytes to
  port 8787 when its hub is not there.

## Consequences

- A record keeper's phone follows the hub through router restarts and hotspots
  with nothing to type and nothing to know.
- A failed round on a network with no hub takes about 1.5 s longer, once in
  ten seconds at most, and a few hundred bytes on the local network. No mobile
  data is used: mobile data interfaces are not asked.
- The shells have two things to do (G-528): on Android a keeper must hold a
  multicast lock while it serves, or the Wi-Fi may drop questions with the screen
  off, and on macOS and iOS the system asks the person before an app may reach
  the local network.
- Checked here: unit and integration tests on loopback, and
  `scripts/lan-find-test.sh`, which changes real addresses between two network
  namespaces and runs real broadcast (and IPv6 where the kernel has it, as CI's
  does). Not checked: a real router, a real phone, a real hotspot (G-532).

## Revisit

- If real Wi-Fi drops the questions often, also send to each remembered address
  and the last few subnets directly.
- If the lab shows a phone hotspot that hides clients from its host, find
  another road for that one case.
- If a public hub becomes usual (G-087 was for the home network), let the hub's
  admin put its public name in the circle, so no line has to carry it.
