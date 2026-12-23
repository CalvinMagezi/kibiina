# The hub

A hub is one always-on device (an old laptop, a spare phone on a charger) that
keeps the sealed files of a circle and hands them to the other devices over
the network. It is a blind store (ADR-0010) with a front door. It never holds a
key and cannot read what it keeps.

Before this, two devices needed a folder they both reached: a sync tool, a
mounted share, a usb disk. Most phones have none of those. With a hub, the
phone needs one line.

Status: built and tested on one machine (G-058). Not yet run on a phone or over
a real poor link (G-081), or on a public address (G-600). Other open gaps:
G-083 to G-086, G-141 to G-149, G-528 to G-532 and G-598 to G-601.
Decision records: `docs/adr/0021-the-hub.md` (the hub),
`docs/adr/0023-hub-secure-road.md` (the encrypted road and a key for each device),
`docs/adr/0052-finding-a-hub-that-moved.md` (a new address is found by itself) and
`docs/adr/0043-hub-secret-after-removal-before-a-lattice-kem.md` (the secret changes after a removal) and
`docs/adr/0056-a-hub-on-the-open-internet.md` (the post-quantum hello and public hubs).

## Use it

On the always-on device:

```sh
kibiina hub --lan
```

It makes its keys the first time and prints one line to paste on every other device:

```text
kibiina link khub://<hub key>:<secret>@192.168.1.5:8787
```

On each other device, once, then as often as you like:

```sh
kibiina link khub://<hub key>:<secret>@192.168.1.5:8787
kibiina sync
```

**Who may use the hub.** The road is encrypted, and the hub talks only to
devices the circle lists. The first device to link becomes the hub's owner, so
say which device that is. Run `kibiina status` on it, read the line "Number of
this device, for a new hub", and start the hub with it:

```sh
kibiina hub --lan --expect 1a2b-3c4d-5e6f-7081
```

Nobody else who was sent the line can take the hub first. (`--owner <key>`
does the same with all 64 hex digits.) With neither, link your own device
before you send the line to anyone. From then on
an admin device tells the hub who the circle has: every `kibiina sync`,
`kibiina invite` and `kibiina remove` on an admin device sends the list when it
changed. A new device can use the hub as soon as its admin has run `invite`. A
device you remove from the circle is off the hub's list at the next admin sync.

A new device can use the line before it has joined: `kibiina link ...`, then
`kibiina join <invite code>`. A blank device restores with
`kibiina restore --hub <line>` and the eight words (the words are the recovery
member's key, which the hub always lists as an admin, ADR-0038). When it has
read the circle, the restore tells the hub about its own new key, so `kibiina
sync` and `kibiina fetch` work on that device at once, even when every other
device is lost. A hub whose list was made before ADR-0038 cannot take that
(G-298): the restore says so, and the way out is for an admin device to run
`kibiina sync` once (update the hub first, then the admin device), or, with
every other device lost, for the person who runs the hub to move its
`hub.roster` file aside and start it again with `--expect` and the number of the
restored device (`kibiina status` shows it), then run `kibiina sync` on it. A
device the hub does not list gets no answer after a short wait, and shuts
nobody out. The hub's log names the key once a minute.

A restore that stops part way can be run again on the same device. If it says
another device is restoring and you know that one was switched off, add
`--take-over`, from 2 minutes after it started. A device that was in fact still
working finds it was overtaken and sends nothing (ADR-0041).

To keep the hub's own copy of the circle fresh as well, run it as a member:
`kibiina hub --lan --every 60`. That is the hub loop of `docs/LAB.md`. It gives
the circle one more full copy for `kibiina status` to count, and the hub then
sets its own list of devices from its own copy of the circle, so removing a
device cuts it off at the next round and no list has to travel.

The two week run that settles whether a hub stays up on real devices is in `docs/HUB-SOAK.md`.

**The secret changes after a removal.** A removed device keeps the link line.
So the first admin sync after a removal draws a new secret and writes it into
the circle, sealed with the new key that the removed device never gets. Your
other devices read it in their ordinary sync and move to it. Nobody types
anything. A hub run as a member reads it too. A plain hub is given it by the
admin device, sealed with X-Wing, so update the hub before the devices. That
costs about 2.5 KB once for each removal.

The hub keeps answering to the eight secrets before the newest, so a device that
was switched off gets in once and catches up. A device that missed more than
eight changes, or a restore from the words with a line that old, needs a new
line: the hub prints it, and `kibiina link` takes it. A new device needs the
newest line too.

**If the line leaks** and nobody was removed, run this on the hub:

```sh
kibiina hub --lan --every 60 --new-secret    # a hub that is an admin of the circle
kibiina hub --lan --new-secret               # a plain hub
```

The first writes a new secret into the circle and everyone follows. The second
throws the old secrets away, so link every device again with the new line, the
admin device first. Use the flag once. Do not put it in a service file, or every
restart changes the line.

A device can have a hub and a shared folder at once. `kibiina sync` uses both,
which is two copies instead of one. If one cannot be reached it says so and
carries on with the other.

**The old road.** `kibiina hub --plain` (and a hub that listens on this machine
only) also serves the shared-token road of ADR-0021, which a browser on the same
machine can use. It is not encrypted. `--lan` without `--plain` never serves it.

## A hub on the internet

Phones on mobile data cannot reach each other. One small machine with a public
address solves that for a circle. The hub holds only sealed files.

On a small Linux machine with the command installed:

```sh
sudo sh kibiina-hub-service install --address hub.example --expect 1a2b-3c4d-5e6f-7081
```

(`scripts/hub-service.sh` in a clone.) `--expect` is the number `kibiina status`
shows on your own device. It prints the line to link with. Open TCP port 8787
there and at your provider. `... line` shows the line again, `... uninstall`
stops it and keeps the files, `--name` and `--port` run a second hub for another
circle on the same machine.

Without systemd, run it yourself:

```sh
kibiina hub --public --address hub.example --expect 1a2b-3c4d-5e6f-7081
```

A public hub differs from a home hub:

- It speaks only the post-quantum road and sends not one byte to anyone else, so
  a scanner sees an open port and nothing more.
- A line printed before this release does not work with it. Link again.
- It does not search or announce on the local network.
- Run it without `--every`. A member hub holds the circle's keys, and a rented
  machine should not.

## When the address changes

Nothing to do. A router gives the hub a new address, or everyone moves to a
phone's hotspot, and the next `kibiina sync` on the same network asks for the
hub, finds it and says `found the hub at a new address`. It remembers the
place. A new device may even be given an old line.

This works on one network. Some Wi-Fi (guest networks, some routers) keeps
devices apart, and there you need the new line, which the hub prints when it
starts. A device away from the hub's network still needs a public hub, a VPN or
a carried file.

A hub that can be reached in another way (a name, a VPN address) can put it in
the line: `kibiina hub --lan --address hub.example`. The line then lists every
way in, and a device tries each. A hub opened with `--lan` also answers IPv6
neighbours.

The hub never announces itself. A device asks with 32 random-looking bytes that
only a holder of the line's secret can make, and only a hub that holds it
answers. An answer only says where to try: the secure road still has to work
there. `kibiina hub --hidden` answers nobody.

## A share for each device

One disk serves everybody, so the hub keeps one device from taking all of it
(ADR-0045). Records are small and cannot be taken again. Pictures are large.
They are counted apart.

* **The last 128 MiB of the limit takes only records** (an eighth of the limit
  when that is smaller). Pictures and kept files are turned away before it, for
  every device.
* **A device that is not an admin may store 200 MiB of pictures and kept files,
  and 16 MiB of records, in any 30 days.** 200 MiB is about a thousand record
  book pages. Admin devices have no share, so a new hub can be filled and a
  restore works.

A device that is turned away loses nothing. Its pictures stay on it, `kibiina
sync` says why in plain words and still sends and fetches the records,
`kibiina status` counts the pictures as waiting, and they go in a later round.
The hub's log names the device once a minute. A `--every` loop waits an hour
before it offers the hub that kind of file again, so it does not spend data on
the same no.

| Setting | Meaning |
|---------|---------|
| `--share-pictures <bytes>` | A device's share of pictures and kept files. 0 is no limit |
| `--share-records <bytes>` | A device's share of records. 0 is no limit |
| `--no-share <number>` | This device has no share, for a backup job. The number is what `kibiina status` shows on it. May be given more than once |
| `--records-room <bytes>` | What only records may use at the end of `--max-bytes`. 0 keeps nothing |

The count is `<home>/hub.shares`, by the hub's own clock and by whole days.
Delete it to give every device a fresh share.

The share is a brake, not a wall. It limits how fast a bad device fills the
hub, not what it has already stored: nothing is ever deleted. A shared folder
or a memory card has no share, and neither does the old road, which cannot
tell devices apart (G-473). Removing a device from the circle is still the cure.

## Safe by default

| Risk | What stops it |
|------|---------------|
| A port nobody meant to open | `kibiina hub` listens on this device only. `--lan` is the act of opening it, and it says so |
| A stranger on the Wi-Fi | The road is an encrypted channel, and the hub answers only a device whose key is on its list. A device that is not on it gets no reply at all. There is no open mode |
| Someone watching the Wi-Fi | Sees that a device talks to the hub and how many bytes. Names, sizes and times are inside the channel. A recorded road stays closed to a future quantum computer unless it also breaks X-Wing (ADR-0056). With a line from before that, the link secret alone guards it (ADR-0043) |
| A lost phone | Remove it from the circle. The hub's list drops it, an open connection is cut and a new one gets silence |
| A stranger who gets the link line | The line alone is not enough: the device must also have a key on the hub's list. On a hub with no owner yet, `--expect` keeps them from claiming it |
| A removed device that records the Wi-Fi, with a quantum computer one day | The secret it knows is replaced after the removal, and the new one never reaches it (ADR-0043) |
| A crowd of silent or lying callers | They only fill the waiting rooms, and make way for newcomers. A real device whose hello was good cannot be pushed out (ADR-0056) |
| A recording kept until quantum computers exist | X-Wing is in the key of the channel (ADR-0056) |
| Guessing | 256 random bits for the secret and for the hub's key, kept in `hub.channel`, which only its owner can read. A wrong try is held for 2 seconds before it is turned away, and it keeps its connection slot while it waits. A public hub turns a wrong try away at once. No address is ever shut out, so a stranger on a shared address cannot close the door on the circle (ADR-0047) |
| The old road's key read off the Wi-Fi | On the old road the key never travels. Each request carries an HMAC of its own method, name, size and digest (`src/auth.rs`). A watcher cannot make a new request or change one |
| A web page in a browser reaching the hub | A request with an `Origin` is refused, and on loopback the `Host` must name this machine |
| Filling the disk | A limit on bytes held (`--max-bytes`, default 1 GiB, answer 507) with its end kept for records, a share for each member device (a file counts at least 1 KiB), a cap of 16 MiB on one object, a cap on connections, and half-sent uploads are dropped after an hour |
| A member blocking a name everyone needs | A file named like a directory (`blobs`, or a 16 digit tag) is refused, since nothing is ever overwritten (G-475) |
| A slow client holding the hub | Time limits on the head and on every read. 64 places for proved connections and 64 waiting. One address may hold 16 waiting, one device 8 proved, and the newest wins (G-224, G-595). A hub that listens on loopback only has no limit for one address, since every connection is from this machine or its tunnel |
| A path out of the folder | Names are checked against the same rule as every store (`a-z 0-9 . _ -`, no leading dot), links are never followed |
| A corrupted write that nobody can ever repair | A name is written once, so every write carries its SHA-256 and a bad one is refused before the name exists |
| Reading a circle | The hub keeps ciphertext under names derived from keys. A thief of the hub sees sizes, times and tags |

What it does not do yet: answer a browser off this machine (G-083, G-146) or
put the whole link in the invite code (G-144). On the internet use `--public`;
do not open a `--lan` hub to the world.

## Finding a hub, on the wire

UDP, on the hub's port number. The question is 16 random bytes and the first 16
bytes of `HMAC-SHA-256(k, "ask" || random)`. The answer is the first 16 bytes of
`HMAC-SHA-256(k, "here" || random || port)` and the port as two bytes, big
endian, sent back to the asker. `k = HMAC-SHA-256(secret, "kibiina-find/1" ||
hub key)`, with the secret and the hub key of the link line. It goes to the
broadcast address of each network and to `ff02::1` on each link.

## For a poor road

The client assumes the link will drop.

- One connection serves a whole sync, so there is one handshake and not one per file. On the secure road the hello is one round trip and 150 bytes, and no proof header is sent with each request.
- A sync with nothing new is one question, "what is newest in each directory", and about 600 bytes with the hello, however long the history is. It was three calls and 3 to 12 KB (G-155).
- A long listing comes in pages of 200 names, each with its own tries, so a link that drops costs one page and not the whole list (G-158). An unchanged page is a 304.
- A hub from before pages still works: the client takes its whole listing.
- A download that breaks carries on from the byte it reached (`Range`).
- An upload larger than 256 KiB goes in pieces. After a break the client asks how much arrived and sends the rest. A cut costs at most the piece in flight.
- Every object has its SHA-256 on the way in and on the way out.
- Waits double (1 s up to 20 s). The client gives up after six tries in a row that moved nothing, or when about 45 seconds pass with nothing getting through (always at least two tries). A transfer that keeps moving is never cut off. A failed round loses nothing: the device keeps its records, and a `--every` loop tries again next round (G-309).
- `kibiina sync` and `kibiina fetch` print how many bytes they used, for a person on paid data (`fetch` also says when it used none), and `kibiina status` shows the running total with a hub (G-157).
- `kibiina fetch` reads each piece from this device, then the shared folder, then the hub (G-312). Before it reads the hub it says about how much that is. At a screen, above 5 MB, it asks first; `--yes` skips the question, and a script is never asked (G-310).
- Nothing waits in silence: each wait before a new try says what failed and which try is next, and a call that runs past four seconds says what it is doing every ten seconds, `still working` with the data used while bytes move and `still waiting` while they do not (G-283, G-321).
- `kibiina doctor --hub` asks the hub once whether it answers and lets this device in. Plain `doctor` uses no network (G-305).

## The wire, for anyone writing another client

**The post-quantum hello** (ADR-0056), when the line is
`khub://<hub key>.<fingerprint>:<secret>@...`. The fingerprint is the first 16
bytes of `SHA-256("kibiina-hub-kem/1" || K)`, where `K` is the hub's X-Wing
public key (1,217 bytes, the suite byte first).

1. Ask for `K` once: send `KBNK`, 16 random bytes `n` and the first 16 bytes of
   `HMAC-SHA-256(secret, "kibiina-hub-kem-ask/1" || n)`. The answer is a two
   byte length and `K`. Check it against the fingerprint.
2. Encapsulate to `K`, giving `ct` (1,120 bytes) and `ss`. Send `KBN2`, a two
   byte length, `ct` and the first Noise message below, with the pre-shared key
   `HKDF-SHA-256(salt = secret, ikm = ss, info = "kibiina-hub-pq/1" || SHA-256(ct))`.
3. Inside that channel, `GET /?resume` returns 32 bytes `R`. Later connections
   send `KBN1` with the pre-shared key
   `HKDF-SHA-256(salt = secret, ikm = R, info = "kibiina-hub-pq-resume/1")`.

**The secure road.** Open a TCP connection and send `KBN1`, a two byte big
endian length, and the first message of `Noise_IKpsk0_25519_ChaChaPoly_SHA256`.
The prologue is `kibiina-hub-channel/1`. The pre-shared key is the secret from
the link line. The responder's static key is the hub key from the link line, and
yours is the X25519 key inside your agreement key (`crates/kibiina-crypto/src/hubkey.rs`). The hub answers with a two byte length and the
second message, or closes the connection. After that each frame is a two byte
length and a Noise transport message with the next counter, up to 65,535 bytes.
Inside the frames is the HTTP below, with no `Authorization` header.

**The old road.** All calls need `Authorization: Kibiina-Proof <hex>` (or, on loopback and with
`--allow-bearer`, `Bearer <key>`). The proof is
`HMAC-SHA-256(HMAC-SHA-256("kibiina-hub/v1", key), text)` where `text` is
`KIB1\n<METHOD>\n<target>\n<content-length>\n<sha256>\n<total>\n<offset>` and a
missing header is `-`. The exact rules are at the top of
`crates/kibiina-net/src/auth.rs`.

| Call | Meaning |
|------|---------|
| `GET /?list=<prefix>` | JSON array of names that start with the prefix, sorted. Has an `ETag`. `If-None-Match` gets a 304 |
| `..&after=<name>` | Only names that sort after this one |
| `..&limit=<n>` | One page of at most `n` names (1000 is the most). `x-kibiina-more: 1` when names are left: ask again with `after` set to the last name. Without `limit` the answer is whole |
| `..&heads=1` | Only the last name of each directory under the prefix, so one call says who has written something new |
| `GET /?resume` | 32 bytes for the next hello, only inside a channel whose key has X-Wing in it, else 403 |
| `GET /?status` | `{"hub":"kibiina","version":..,"used":..,"max":..}`. A device with a share also gets `"pictures_left"` and `"records_left"` |
| `GET /<name>` | the bytes with `X-Kibiina-Sha256`. `Range: bytes=N-` gets a 206 |
| `PUT /<name>` | with `If-None-Match: *` and `X-Kibiina-Sha256`. 201 written, 412 taken, 422 digest wrong, 507 full |
| `PUT /<name>` in pieces | add `X-Kibiina-Total` and `X-Kibiina-Offset`. 202 with `X-Kibiina-Have` until the last piece, 409 with `X-Kibiina-Have` when the offset is not where the hub is. A zero length piece asks where the hub is |
| a 507 | `X-Kibiina-Why: share` when the device's share is used up, `records-only` when the room left is kept for records, and no header when the hub is full. A piece is judged on the size of the whole object, so a large file is refused at its first piece |

Four more calls, on the secure road only, for an admin device:

| Call | Meaning |
|------|---------|
| `GET /?roster` | the roster as text: `kibiina-roster 1`, `version N`, then one `<64 hex> admin` or `<64 hex> member` line for each device |
| `PUT /?roster=<version>` | replace it. The body is the device lines. 200 taken, 409 with `X-Kibiina-Roster-Version` when the hub holds this version or a newer one, 403 when the caller is not an admin or the roster has no admin |
| `GET /?secret-key` | the hub's X-Wing public key, 1,217 bytes, to seal a new link secret to |
| `PUT /?secret` | the body is a suite 2 sealed box (spec 01) of the lines `kibiina-hub-secret/1`, the number of removed devices it was drawn after, and the secret in hex. 200 taken or already held, 409 when the hub holds one drawn after more removals |

The hub tries a hello against each secret it holds, newest first. The record in
the circle is a data entry of kind `kibiina.hub.secret`: the lines
`hub-secret/1`, `secret <64 hex>` and one `removed <64 hex device id>` for each
removed device. Only one written by an admin who is still an admin counts, and of
those the one that names the most removed devices, then the newest.

There is no delete and no overwrite of a sealed file. Replay of a request on
the old road can only repeat something idempotent (G-084). On the secure road a
frame cannot be replayed at all.

## Running it on a phone or an old laptop

- Linux, Mac, Termux: `kibiina hub --lan --every 60` in a terminal, or under the system's service manager. The key can come from `KIBIINA_HUB_TOKEN` so no file is needed.
- `--dir` chooses where the sealed files live (default `<home>/hub-store`). `--max-bytes` sets the limit, 0 for none.
- A link line leaked: `--new-secret` (above). A lost device does not need it: remove it from the circle. Deleting `<home>/hub.channel` also changes the hub's own key, so every device links again.
- `<home>/hub.secrets` holds the secrets the hub answers to and `<home>/hub.box` the key new ones are sealed to. Both are readable only by their owner.
- The hub's list of devices is `<home>/hub.roster`. Delete it and start with `--expect <number>` (or `--owner <key>`) to reset who owns the hub (G-141). The old road's key is `<home>/hub.token`.
- Battery saving on Android can stop a phone hub. That is exactly what Lab 0 L0-5 measures (G-081).

## What this is the base for

Hosting an app's files and delivering a release to a device are both "a named
sealed file, fetched by a device that holds the key". The hub already stores
and serves those. What is not here, and is not approved: signed releases
served to browsers (secure context, G-083), automatic update, and anything
that is not write-once (BRIEF-04 phases C to F).
