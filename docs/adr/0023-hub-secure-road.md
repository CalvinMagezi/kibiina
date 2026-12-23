# ADR-0023: The hub's secure road: an encrypted channel, and a key for each device that follows the circle

Status: proposed 2026-12-05. Amends ADR-0021 points 2, 4 and 7. Amended by ADR-0038 (the recovery member is an admin on the roster, and an unlisted device no longer counts as a failed try) and by ADR-0047 (no lock-out by address, `--expect`, a level may rise at the same version) and by ADR-0043 (point 7: the secret changes after a removal, and phase 2 waits for a trigger). Changes no file format and no spec. The plain road of ADR-0021 stays, for a browser on the same machine and for anyone who turns it on. The maintainer can reject this and nothing else moves.

## Context

ADR-0021 built the hub with no TLS stack and one shared key, and wrote down
the two costs (G-080, G-082, Q33):

1. The road is not encrypted. The contents are sealed, but a person on the same
   Wi-Fi sees names, sizes and times, and the browser's plain `Bearer` form puts
   the key on the road.
2. One key serves every device. A device removed from the circle keeps its
   access to the hub until someone changes the key and links everybody again.

Both cost real people. A farm's Wi-Fi is shared with guests, neighbours and
staff who come and go. A hub that cannot cut off a lost phone is a hub people
stop trusting. And a lost phone is the most common accident on our list.

The constraints are the ones that shaped ADR-0021. The command is one small
static file that builds on a phone. The road is poor and paid for by the byte,
so round trips and bytes matter. The people who run it are not engineers, so a
step that adds something to remember has to earn its place.

## Options we weighed

| Option | For | Against |
|--------|-----|---------|
| TLS 1.3 with a pinned self-signed key (rustls and a crypto backend) | The standard, reviewed, and browsers speak it | Per-device identity means client certificates and X.509 parsing, which is a large attack surface for a closed group of known keys. A C or assembly backend to build on every phone. Post-quantum needs a hybrid group on top. Pinning a self-signed key is not something a browser accepts quietly (G-083) |
| Our own handshake on SHA-256, X25519 and ChaCha20-Poly1305 | Smallest | Hard rule 1. A new protocol is where the mistakes are, even from good parts |
| A tunnel or VPN only | Nothing to build | Asks a farmer's relative to run a second system. No per-device cut-off at the hub |
| **Noise `IKpsk0` through `snow`** | One round trip. Every device has a static key, so per-device identity comes with the handshake. A secret mixed in from the first byte gives a post-quantum floor today. Pure Rust, small, one crate. Had a security review by Trail of Bits in 2024 | Browsers cannot speak it (G-083, G-146). A second copy of some RustCrypto crates in the binary (G-148) |

## Decision

1. **The channel is `Noise_IKpsk0_25519_ChaChaPoly_SHA256`,** run by the `snow` crate, behind a cargo feature (`channel`) of `kibiina-crypto`, which stays the only crate with crypto dependencies (ADR-0006). We write no cipher, hash or key exchange. `crates/kibiina-crypto/src/channel.rs` only fixes the choices.
   * **The hello.** A device opens with the four bytes `KBN1`, a two byte length and the first Noise message (96 bytes). The hub answers with a two byte length and one message of 48 bytes. That is one round trip and 150 bytes on the wire. A plain HTTP request never starts with `KBN1`, so one port serves both roads.
   * **Frames.** After the hello every frame is a two byte length and a sealed body of up to 65,535 bytes. Each side counts its frames, so a frame cannot be replayed, dropped or reordered unseen. A head and its body are one `flush`, so a small request is one frame.
   * **The HTTP above it does not change.** The same requests, `ETag`, `Range`, pieces and digests run inside the channel, so a cut upload still resumes from the byte it reached. A cut costs one new hello, not a new design.
   * **No proof header on this road.** The handshake already says who is calling, so the client leaves out the 90 byte `Authorization` line of ADR-0021 point 4. An idle listing costs about 410 bytes, and a first connection that stores one small file and lists twice costs about 1,450 bytes in all.
2. **The link line carries what a device must pin.** `kibiina link khub://<hub key>:<secret>@host:port`. The hub key is the hub's public X25519 key (64 hex digits). The device pins it, so a device that is led to the wrong machine gets nothing it trusts. The secret (64 hex digits) is the Noise pre-shared key. It is moved out of the address into a file only the owner can read, as the token was, and the stored address keeps only the public hub key.
3. **A device's key is the X25519 key inside the agreement key the circle already records for it.** Every member has an agreement key in the signed control log (`Member.agreement`). In suite 1 (`0x01 || pk_X`) the channel key is that key. In suite 2 (`0x02 || pk_M || pk_X`, ADR-0019) it is the X25519 half of the X-Wing key, whose secret X-Wing expands from the agreement secret. `crates/kibiina-crypto/src/hubkey.rs` does this and has a test for both suites. No new key, no new log entry, no spec change. The hub learns the caller's public key in the first message, before it answers. The same X25519 key serves sealed boxes (as the recipient) and the channel (as a static key), which the Noise transcript keeps apart (G-147).
4. **The roster says who may call.** A hub keeps a list of agreement public keys with a level, `admin` or `member`. It is in `hub.roster`, beside the hub's other secrets.
   * A device that is not on it gets no answer at all, not even an error. Until ADR-0038 the hub counted that as a failed try for the address (G-143). It now only logs it.
   * **Who writes the roster.** The hub is blind and cannot read the circle, so a device that can does it. `kibiina sync`, `invite` and `remove` on an admin device send the roster the circle's control log gives: every member not removed, admins marked, the recovery member listed as an admin (ADR-0038) so a blank device holding the eight words can still restore and then list itself. `kibiina hub --every` runs the hub as a member, and then the hub sets its own roster from its own log each round and nothing travels.
   * **Only a higher version replaces it.** The version is the number of control entries the sender holds. It only grows, so an old roster sent again is refused, with no clock, which a cheap phone may have wrong.
   * **Only an admin on the current roster may send one,** and a roster must keep at least one admin, so a slip cannot lock everyone out of managing the hub.
   * **An unclaimed hub** (empty roster) belongs to the first device that gets through the handshake, which has to hold the link line to get that far. `kibiina hub --owner <key>` names the owner instead.
5. **Revocation is the roster, checked on every request.** Remove a device from the circle, and the next time an admin device syncs, the hub's roster drops it. A connection it already holds is answered 403 on its next request and closed. A new one gets silence. What it already stored stays, as with any removal (spec 06), and it cannot read it. The window is the time until an admin device next syncs (G-141). A lost phone costs one command on a device that is on, and no relinking.
6. **Both roads can share a port, and the secure one is the default.** `--lan` serves the secure road only. The plain road runs on loopback (the browser testbed) or with `--plain`, and the command says it is not encrypted. The shared token and its proofs are unchanged.
7. **Post-quantum, stated plainly.**
   * *What this gives today.* The secret is mixed into the first key before any Diffie-Hellman result, so every later key depends on it. A recorder who stores the road today and owns a quantum computer later cannot read the traffic or the device's hidden identity without the secret, and cannot pose as the hub. This is the same pragmatic hybrid that WireGuard users add with a pre-shared key. The contents under it were already sealed with symmetric keys (ADR-0019), so what this protects is names, sizes, times and which devices talk.
   * *What it does not give.* If the link line leaks later (a removed member kept it), recorded traffic is exposed to a quantum attacker. Rotating the secret (delete `hub.channel`, restart, link everyone again) fixes it from then on. A secret in every link line is also one more thing to guard (G-144).
   * *Phase 2, not built.* Mix a lattice KEM into the pre-shared slot: the device encapsulates to a KEM key of the hub (X-Wing from ADR-0019 once suite 2 lands) and the pre-shared key becomes `HKDF(secret, kem_secret)`. That makes the channel safe even if the secret leaks, for about 1.2 KB more on each new connection. We wait for suite 2 and for the lab numbers on connection cost before spending those bytes (G-140).
8. **A poor road is the first test.** The hello is one round trip with no certificate to send. Keep-alive is unchanged, so a sync pays one hello. The tests cut a secure upload three times and hold the bytes sent to the object plus the pieces in flight plus a few hundred bytes a hello (`tests/secure.rs`). Resuming after a break needs no state on either side beyond what ADR-0021 already keeps. There is no session resumption and no 0-RTT, on purpose: 0-RTT data can be replayed, and our writes are write-once, which is a good reason not to depend on replay luck (G-145).

## Consequences

- `kibiina-crypto` gains one optional dependency, `snow` (feature `channel`), with `chacha20poly1305`, `sha2` and `curve25519-dalek` of the newer RustCrypto line beside the older ones we already use (G-148). The browser build does not enable the feature.
- `kibiina-net` gains `wire` (a socket that may be inside the channel), `roster`, and a second kind of address. The server and client changed only where they named `TcpStream`.
- `kibiina link` takes the new line. `kibiina hub` prints it, and the line is longer than before (G-144). The old `http://` line is printed only when the plain road is on.
- Shared devices behind one address (a tunnel, a NAT) share the lock-out (G-143).
- The roster is a second list that must agree with the circle. The circle stays the truth: nothing on the hub can add a member to the circle, and a rogue roster entry gives a device the right to store and fetch sealed files, never to read or to write entries the circle would accept.
- Threat model rows for the hub road changed (`docs/THREAT_MODEL.md`).

## Revisit

- If browsers must reach a hub off this machine without a native shell, add TLS with a certificate the browser trusts (a tunnel's, or one the owner brings), served by the same hub. Noise stays for the command.
- If the secret in the line proves hard to move (G-144), fold the hub's address, key and secret into the invite code, so a new device needs one thing.
- If the lab shows a hello is costly on a real link (G-145), add resumption tickets bound to the roster version, not 0-RTT.
- If any call stops being write-once, add a server nonce (G-084) before it ships.
- Phase 2 of point 7: ADR-0043 names what would make us build it.
