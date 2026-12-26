# 07. Blobs

Status: built in M5 (ADR-0016). Needed early for the pilot farm, where the missing
years may exist only as photographs of paper record books.

## Why separate

Photos are large and the links are slow. Putting them inside entries would make
every sync heavy and every segment huge. A blob is stored apart and referred to
by an ordinary small entry.

## Shape

1. The app downsizes the image before adding it (that is the app's job, not the protocol's). The browser library offers `prepareImage`: longest side 1600 pixels, JPEG at quality 0.6, so a page of handwriting stays legible in about a hundred to three hundred kilobytes, plus a 160-pixel thumbnail of a few kilobytes.
2. The blob is split into chunks of 64 KiB, the last one shorter. At most 32 MiB in all.
3. `content = H("circle/v0/blob-key", "content", bytes)`. `key = H("circle/v0/blob-key", "key", epoch_key, content)`. The nonce of chunk `i` is the first 24 bytes of `H("circle/v0/blob-key", "nonce", key, i)`. Chunk `i` is `AEAD(key, nonce, aad = content || i || count, plain chunk)`. The key is unique to the content, so a nonce is never used for two different plaintexts, and the same photo sealed twice gives the same bytes.
4. A chunk is named by `H("circle/v0/blob-chunk", sealed bytes)` in hex and stored under `blobs/<dir>/<name>`, where `<dir>` is 16 hex characters of `H("circle/v0/blob-key", "dir", epoch_key, circle_id)`. One directory per epoch key.
5. The app keeps a reference in **its own entry's payload**: epoch, size, content hash and the chunk names in order, plus whatever it likes (a caption, the thumbnail as a data URL). The protocol never parses it (ADR-0004). The blob layer takes a reference and the sealed chunks and gives back the bytes, or an error.
6. Apps refer to the blob by that entry, so attribution and ordering come for free.

The Kibiina app's own layout for a picture on a record is in ADR-0069. A store's owner that removes old pieces (ADR-0037) must leave every piece that some record still names.

## Files bigger than a blob

A blob is at most 32 MiB. A folder keeper that must hold a bigger file (a backup)
cuts it into parts of 32 MiB, seals each as a blob and stores a list of the parts
in one more blob, the manifest. The entry carries the manifest's reference and a
hash over every part's content hash. This is the app's layer, not the protocol's
(ADR-0004, ADR-0036). The cap there is 16 GiB. Copies of a database use the same
manifest with smaller parts (ADR-0071). Nothing in this spec changes.

## Behaviour

- **Offline first.** The chunks are sealed and kept on the device before the entry is written, and the entry is written at once. The entry and its thumbnail travel with the log. The chunks go to the store in the background, when there is a connection. Another device sees the thumbnail first and gets "the full picture has not reached the shared place yet" until the chunks arrive (S46).
- **Thumbnails first.** The entry carries the thumbnail, so a list of pages shows at once on a slow link. Full chunks are fetched on demand and cached.
- **Resumable.** Unsent chunks stay on the device until the store has them. Chunks are uploaded with put-if-absent, so a cut upload restarts and nothing is stored twice.
- **Deduplicating.** The same photo added twice stores its chunks once.
- **Verifiable.** A fetched chunk is hashed against its name, then opened, and the whole is checked against the content hash. A damaged chunk is refused and never cached or shown.
- **Bounded.** v0 has a budget per device, a setting of the app (default 256 MB of what that device added). A budget set by an admin in the circle is not built (G-045). A hub gives each member device a share of its own, outside the protocol (ADR-0045).

## Limits and gaps to watch

- The store sees how many pictures a circle holds and how big they are (the directory is called `blobs`, and each chunk's size is visible), but not what is in them. A store cannot tell whether a circle holds a known public file, because the chunk key depends on the epoch key. This closes the earlier gap about chunk hashes.
- Blob garbage collection is not specified. v0 never deletes blobs.
