# ADR-0053: Pairing by a scanned code

Status: proposed 2026-12-23 and built in the engine, the command and the
Android app, whose camera has not been tried on a real phone (G-545). Changes
no spec and no circle format: what is written to the log is the same `member.add` as before.

## The problem

To let a device in, its request has to reach an admin and the invite has to come
back. Both are thousands of letters (G-072), so today they travel as files,
by hand, by someone who knows what a file is. That is the step where a relative
or a farm worker gives up, and without it there is no second copy of anything.

With this: the admin's screen shows one code, the new phone points its camera
at it, both people read the same number and say yes. The new phone has the
records and knows its keeper. Nothing is typed.

## Decision

1. **The code holds a way to meet, not the request.** A one time secret (32
   bytes), a key made for this code only, and up to four addresses of the
   inviting device on the network in the room. No name, no circle. About 145
   letters, a version 5 QR code (37 modules), which a cheap camera reads. The
   longer messages then go over the network.
2. **The talk is the hub road's Noise handshake** (`IKpsk0`, ADR-0023) with its
   own prologue. The new device checks the inviter's key from the screen. The
   inviter answers only a caller that knows the secret. The new device uses, as
   its handshake key, the X25519 key inside its join request, and the inviter
   refuses a request whose key is not the caller's.
3. **Two people's yes.** Both screens show the 16 digit check number of the
   request (spec 02). Nothing is written to the log until the admin approves
   *and* the new device says its number matches.
4. **The answer** is the invite, the keeper's link line when there is one, and
   the records as a `.circle` bundle (at most 24 MiB). So a new device is
   useful at once, with or without a keeper.
5. **A code is short lived.** Ten minutes, one device at a time, gone after a
   "no", after numbers that differ, or after ten callers without the secret.
6. **Weak Wi-Fi is normal.** A new device that loses the connection connects
   again with the same key and is not asked about twice. If it was let in and
   never got the answer, a new code gives it the keys again and writes nothing.
7. **The command has it too**, `kibiina pair`, for a keeper with no screen app.

## Attack notes

| Who | Tries | What stops it |
|-----|-------|---------------|
| On the same Wi-Fi, never saw the code | Listen, join, or pose as either side | Every byte is inside Noise with a 256 bit secret that never crossed a network. Ten wrong callers burn the code (they can force a new code: a nuisance, not a way in) |
| Photographed the code over a shoulder | Join first with their own device | The admin sees a number the person beside them does not have, and says no. The real device is told another is being asked about |
| Photographed the code | Pose as the inviter to the new device | Needs the inviter's private key, which is not in the code |
| Stands between, with two codes of their own | Pass the new device's request on to the real admin | The handshake key must be the key inside the request, and they do not hold its secret half. With their own request the numbers differ |
| Shows a stranger a code | Pull a blank device into their circle | Nothing stops a person from accepting an invitation. The device must be blank, so none of its records go anywhere, and the circle's name is shown. Said in the app before writing matters |
| Records the Wi-Fi, gets a quantum computer later | Read the talk | Needs the secret too (from a photograph). Even then: the circle keys inside are sealed with X25519 and ML-KEM-768 (ADR-0019), and the records are sealed with those keys. They would learn the keeper's link secret, which does not put them on the keeper's list |
| Sends garbage | Crash or stall | Sizes are bounded before anything is read, four callers at once, ten seconds to speak. The readers are fuzzed (`ticket_text`, `ticket_body`, `pair_msg`, `qr`) |
| From the internet | Reach the listener | It answers only private and link-local addresses, and only while a code is shown |

The check number is over the whole request. Making a second request with the
same number takes about 2^53 tries, which is out of reach while a code lives.

## The camera side: our own reader or ZXing

Writing the code is small and ours (`kibiina-qr`, no dependencies), checked
module for module against another encoder for all 40 versions. Reading a tilted,
dim, soft picture is a different size of work. Measured on 300 pictures of
pairing codes made bad on purpose (tilt, blur, low contrast, noise), one try
each:

| Reader | Read | Note |
|--------|------|------|
| ZXing core 3.5.3 | 286 | 80 classes, 113 KB packed, for the QR part. No network, Apache-2.0 |
| OpenCV | 288 | Megabytes, not an option on a phone |
| zbar | 257 | C library |

**Android uses ZXing core** (`DEPENDENCIES.md`). A camera reads many pictures a
second, so one miss in twenty is not felt. A reader of our own would be worse for
months. We ship the library as published: it adds about 230 KB to the download.
Cutting it down to the 113 KB of its QR part needs the code shrinker, which we do
not run yet.

The camera screen uses the platform's camera and no other library. It reads the
grey levels of a 1280 by 720 frame on its own thread, keeps no picture, says
when it is dark or the code is not one of ours, and takes a keeper's line too.

## Consequences

- Pairing needs a network the two share: home Wi-Fi or one phone's hotspot.
  Without one, the file road stays (G-541).
- The inviting device listens on a port while the code is shown, and only then.
- Desktop computers show a code. They join by pasting one.
- A new engine event, `pair.ended`. No protocol version change.

## What would make us revisit

A real phone that cannot read a version 5 code off a cheap screen, or a way in
with no network becoming worth building (two codes shown in turns, G-541).
