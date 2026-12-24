# ADR-0069: Photos on records from the app

Status: accepted 2026-12-24. Builds the photo part of ADR-0050 (G-501). Follows ADR-0016.

## Context

The farm and estate apps need pictures: a page of an old record book, a sick animal, a receipt. The browser build could keep them (ADR-0016). The app, which is what a phone runs, could not.

## Decision

1. **The app makes two pictures.** A copy with the longest side 1600 pixels, turned upright and written afresh so the camera's notes (where and when) go no further, and a tiny copy of at most 48 KiB. The engine decodes no pictures and takes no picture library.
2. **The engine seals and writes.** It takes a JPEG, PNG or WebP of at most 8 MiB, seals it as a blob (spec 07), keeps the pieces on the device and only then writes the record. The pieces go with the next sync, like the pieces of kept files.
3. **The record.** The words a person reads, then the mark of ADR-0058, then `{"photo":{...}}` with the epoch, size, content hash, piece names, media type and the tiny copy. An older build shows the words and nothing else. The engine also reads the browser library's layout.
4. **Reading.** A list gives the tiny copy at once. The whole picture comes when asked for: from the device, then a free place, then a paid one.
5. **A sweep leaves named pieces** (G-849). The same bytes make the same pieces, so any piece named in hex by any record or app release stays. The sweep reads for names and does not learn any app's layout (ADR-0004).

## Consequences

- A record with a picture is about 10 to 20 KB more in the log than a plain one, so a slow link shows the list before any picture arrives.
- A `.circle` file takes the pictures on records that are on the device, sealed, under the names a store would give them. An import keeps only the pieces a record names and whose bytes match the name. An older build passes them by.
- The computer app shows pictures in the computer's own viewer and does not add them.
- Old records naming pieces keep those pieces in a keeper for good. Removing a picture is not built.
- Search reads a record's words, not the data after them.
