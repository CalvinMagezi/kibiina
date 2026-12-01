# 07. Blobs

Status: proposed. Needed early for the pilot farm, where the missing years may exist
only as photographs of paper record books.

## Why separate

Photos are large and the links are slow. Putting them inside entries would make
every sync heavy and every segment huge. A blob is stored apart and referred to
by an ordinary small entry.

## Shape

1. The app downsizes the image before adding it (that is the app's job, not the protocol's). Target for record pages: legible text in a few hundred kilobytes.
2. The blob is split into chunks of 64 KiB.
3. Each chunk is sealed with a key derived from the epoch key and the blob's content hash (label `circle/v0/blob-key`), and stored in a blind store under `blobs/<tag>/<chunk hash>`.
4. A `blob.add` data entry lists the chunk hashes in order, the total size, a media type, an optional caption and a small thumbnail (a few kilobytes, sealed inside the entry itself).
5. Apps refer to the blob by the id of that entry, so attribution and ordering come for free.

## Behaviour

- **Thumbnails first.** The entry carries the thumbnail, so a list of pages shows at once on a slow link. Full chunks are fetched on demand and cached.
- **Resumable.** Chunks are content-addressed and uploaded with put-if-absent. A cut upload restarts and skips what exists (S46).
- **Deduplicating.** The same photo added twice stores its chunks once.
- **Verifiable.** A fetched chunk is hashed and checked before use.
- **Bounded.** The circle has a blob budget set by an admin. Over budget, adds fail loudly.

## Limits and gaps to watch

- Chunk hashes of known public files could let a store guess that a circle holds that file. Per-circle blinding of the hash is the fix and is tracked as a gap to evaluate in M5.
- Blob garbage collection is not specified. v0 never deletes blobs.
