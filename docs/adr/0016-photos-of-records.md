# ADR-0016: Photos of records: sealed on the device first, sent in the background

Status: accepted 2026-12-02. Settles spec 07 for the browser build.

## Context

The farm's missing years live in notebooks and on phones. The plan for getting
them back is relatives photographing pages of the old record books. That is a
person on a cheap phone with a poor connection holding a 4 MB camera file, and
it is where a data layer is most likely to feel slow or to lose someone's hour
of work. The pictures must be small, must not be lost if the signal drops or the
app closes, must not be sent twice, and the people who see the list must not
wait for the pictures to see that a page was added.

## Decision

1. **The picture is made small on the device.** Longest side 1600 pixels, JPEG at 0.6, so handwriting stays legible and a page costs a hundred to three hundred kilobytes, not four megabytes. A 160-pixel thumbnail of a few kilobytes is made too.
2. **Sealed and kept first, written second.** The picture is cut into 64 KiB chunks and sealed under a key made from the epoch key and the picture's own hash, with a nonce made from that key and the chunk's place. Sealed chunks go into the device's database first. Only then is the record written, with the reference and the thumbnail inside it. The record is therefore never ahead of its chunks on this device, and the person sees "saved" at once.
3. **Chunks go later.** A sync sends the log first and then the unsent chunks, three at a time, each with put-if-absent, marking each done as it goes. A bad link stops the run and the rest goes next time. Nothing is held in memory across a closed app.
4. **A record can be ahead of its chunks in the shared place.** Another device shows the thumbnail at once and, if it taps for the full picture before the chunks arrive, is told in plain words to try later. This is the right way round for a slow link: a list that appears beats a list that waits for megabytes.
5. **The key depends on the epoch key.** The same photo twice in one circle seals to the same chunks, so it is stored once. Another circle's chunks differ, so a store cannot tell that two circles hold one file, or that a circle holds a known public file.
6. **The reference lives in the app's payload.** The protocol still never parses payloads. The blob layer only seals, opens and checks.
7. **Checked everywhere.** A chunk fetched from the shared place is hashed against its name before it is kept, opened with its place bound into the authentication, and the whole picture is checked against its content hash.
8. **A budget per device**, set by the app, so one phone cannot fill the store by accident. A circle-wide budget set by an admin is later (G-045).

## Consequences

- Fifty photos over a link that fails one request in three all arrived once each, after 25 syncs (24 sends failed). The store held exactly one file per distinct chunk, named in hex.
- A device that goes away before its chunks are sent holds the only copy of them. The record says so ("full picture not sent yet") and health does not yet count unsent pictures as a risk (G-044).
- Deleting a picture is not built. Chunks are never removed (spec 07).
- The store learns how many pictures a circle holds and their sizes.
- Camera files from an iPad (HEIC, large canvases) were not tried. Chromium decoded the test images.

## Revisit

If 1600 pixels at 0.6 is not legible for a real record book, raise it, with the
bytes it costs written here. If a page needs several pictures, add a group
reference above the single picture.
