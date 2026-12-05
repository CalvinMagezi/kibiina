# The hub

A hub is one always-on device (an old laptop, a spare phone on a charger) that
keeps the sealed files of a circle and hands them to the other devices over
the network. It is a blind store (ADR-0010) with a front door. It never holds a
key and cannot read what it keeps.

Before this, two devices needed a folder they both reached: a sync tool, a
mounted share, a usb disk. Most phones have none of those. With a hub, the
phone needs one line.

Status: built and tested on one machine (G-058). Not yet run on a phone or over
a real poor link (G-081). Other open gaps: G-080 to G-087. Decision record: `docs/adr/0020-the-hub.md`.

## Use it

On the always-on device:

```sh
kibiina hub --lan
```

It makes a key the first time and prints one line to paste on every other device:

```text
kibiina link http://<key>@192.168.1.5:8787
```

On each other device, once, then as often as you like:

```sh
kibiina link http://<key>@192.168.1.5:8787
kibiina sync
```

A new device can use the line before it has joined: `kibiina join <invite code>`
after `kibiina link ...`, and the invite travels through the hub like the rest.
A blank device restores with `kibiina restore --hub <line>` and the eight words.

To keep the hub's own copy of the circle fresh as well, run it as a member:
`kibiina hub --lan --every 60`. That is the hub loop of `docs/LAB.md`, and it
gives the circle one more full copy for `kibiina status` to count.

A device can have a hub and a shared folder at once. `kibiina sync` uses both,
which is two copies instead of one. If one cannot be reached it says so and
carries on with the other.

## Safe by default

| Risk | What stops it |
|------|---------------|
| A port nobody meant to open | `kibiina hub` listens on this device only. `--lan` is the act of opening it, and it says so |
| A stranger on the Wi-Fi | Every request must carry a proof made with the key. No key, no answer. There is no open mode |
| The key read off the Wi-Fi | The key never travels. Each request carries an HMAC of its own method, name, size and digest (`src/auth.rs`). A watcher cannot make a new request or change one |
| Guessing the key | 192 random bits, kept in a file only its owner can read. A wrong proof ten times shuts that address out for a minute |
| A web page in a browser reaching the hub | A request with an `Origin` is refused, and on loopback the `Host` must name this machine |
| Filling the disk | A limit on bytes held (`--max-bytes`, default 1 GiB, answer 507), a cap of 16 MiB on one object, a cap on connections, and half-sent uploads are dropped after an hour |
| A slow client holding the hub | Time limits on the head and on every read |
| A path out of the folder | Names are checked against the same rule as every store (`a-z 0-9 . _ -`, no leading dot), links are never followed |
| A corrupted write that nobody can ever repair | A name is written once, so every write carries its SHA-256 and a bad one is refused before the name exists |
| Reading a circle | The hub keeps ciphertext under names derived from keys. A thief of the hub sees sizes, times and tags |

What it does not do yet: encrypt the road itself (the contents are already
ciphertext, but names, sizes and times are visible to someone on the same
Wi-Fi), give each device its own key (G-082), or answer a browser (G-083).
Across the internet, put it behind a tunnel or a VPN you already trust.

## For a poor road

The client assumes the link will drop.

- One connection serves a whole sync, so there is one handshake and not one per file.
- A listing that has not changed costs a 304 and a few hundred bytes. A sync with nothing new is about 3 KB over the wire in the tests.
- A download that breaks carries on from the byte it reached (`Range`).
- An upload larger than 256 KiB goes in pieces. After a break the client asks how much arrived and sends the rest. A cut costs at most the piece in flight.
- Every object has its SHA-256 on the way in and on the way out.
- Waits double (1 s up to 20 s) and the client gives up only after six tries in a row that moved nothing. A failed round loses nothing: the device keeps its records and tries again.
- `kibiina sync` prints how many bytes it used, for a person on paid data.

## The wire, for anyone writing another client

All calls need `Authorization: Kibiina-Proof <hex>` (or, on loopback and with
`--allow-bearer`, `Bearer <key>`). The proof is
`HMAC-SHA-256(HMAC-SHA-256("kibiina-hub/v1", key), text)` where `text` is
`KIB1\n<METHOD>\n<target>\n<content-length>\n<sha256>\n<total>\n<offset>` and a
missing header is `-`. The exact rules are at the top of
`crates/kibiina-net/src/auth.rs`.

| Call | Meaning |
|------|---------|
| `GET /?list=<prefix>` | JSON array of names that start with the prefix. Has an `ETag`. `If-None-Match` gets a 304 |
| `GET /?status` | `{"hub":"kibiina","version":..,"used":..,"max":..}` |
| `GET /<name>` | the bytes with `X-Kibiina-Sha256`. `Range: bytes=N-` gets a 206 |
| `PUT /<name>` | with `If-None-Match: *` and `X-Kibiina-Sha256`. 201 written, 412 taken, 422 digest wrong, 507 full |
| `PUT /<name>` in pieces | add `X-Kibiina-Total` and `X-Kibiina-Offset`. 202 with `X-Kibiina-Have` until the last piece, 409 with `X-Kibiina-Have` when the offset is not where the hub is. A zero length piece asks where the hub is |

There is no delete and no overwrite. Replay of a request can only repeat
something idempotent (G-084).

## Running it on a phone or an old laptop

- Linux, Mac, Termux: `kibiina hub --lan --every 60` in a terminal, or under the system's service manager. The key can come from `KIBIINA_HUB_TOKEN` so no file is needed.
- `--dir` chooses where the sealed files live (default `<home>/hub-store`). `--max-bytes` sets the limit, 0 for none.
- To change the key, delete `<home>/hub.token`, restart, and link every device again. This is the only way to cut a device off today (G-082).
- Battery saving on Android can stop a phone hub. That is exactly what Lab 0 L0-5 measures (G-081).

## What this is the base for

Hosting an app's files and delivering a release to a device are both "a named
sealed file, fetched by a device that holds the key". The hub already stores
and serves those. What is not here, and is not approved: signed releases
served to browsers (secure context, G-083), automatic update, and anything
that is not write-once (BRIEF-04 phases C to F).
