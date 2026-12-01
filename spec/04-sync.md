# 04. Sync

Status: proposed. Sync is deliberately boring. Logs have one writer, so
"what do you have that I lack" is answered by comparing one number per author.

## Heads

A replica's heads are a map from author to `(seq, entry id)` of the newest
entry it holds. The control log's authors are included. Two replicas compare
heads and compute what to ask for (`Heads::wants_from` in `kibiina-core`).

## Order of work

1. Exchange heads.
2. Fetch the **control log first**. Without it, data entries cannot be judged.
3. Fetch missing data ranges, oldest first, in chunks of at most 500 entries.
4. Ingest each entry through the checks in 03. Failures are reported and skipped, never fatal to the rest.
5. Re-compare heads. Done when no wants remain or the peer has stopped answering.

Every step is idempotent. A conversation cut at any point can restart from
step 1 and lose nothing but time.

## The conversation (framed messages)

Messages are length-prefixed CBOR frames, the same over any road.

| Message | Carries |
|---------|---------|
| `hello` | protocol version, circle tag, heads, optional checkpoint |
| `want` | list of `(author, first_seq, last_seq)` |
| `have` | entries or a segment for a want |
| `done` | final heads |

A peer MUST NOT reveal anything but ciphertext, tags and heads to a peer it has
not yet verified as a member. v0 transports open with a membership proof: the
other side signs a challenge with its device key, and the circle tag is derived
from the epoch key so non-members cannot even name the circle.

## Roads

| Road | Needs | Notes |
|------|-------|-------|
| Folder | a shared or synced folder | The reference road. Used by the CLI and the first browser build |
| Blind store pull | a store that supports put-if-absent, get, list | The default for browsers. Poll on open, on a timer while visible, on a manual "sync now" |
| File bundle | any way to move a file | `.circle` files over WhatsApp, email, a cable. Import verifies everything |
| Direct peer | a transport that dials by device id | Later. iroh is the candidate. Browsers are relay-only, so do not depend on it for the iPad |
| Local network | multicast or a known address | Later |

A road is a plugin behind the `BlindStore` trait or a peer transport trait. The
core never learns which road delivered an entry.

## Rollback and withholding

A store or peer can lie by omission: serve an old listing, hide recent
segments. It cannot forge entries. Defences:

1. A replica never lowers its own heads because a source reports lower ones. A lower report is "stale", not an error (S32).
2. Replicas exchange heads through more than one road when they can. A head seen on any road is a head.
3. Checkpoints (08) let a human compare a remembered head against what a source claims.
4. Health shows "last time this replica saw each other member's head". A member whose head has not moved in a long time is shown as quiet, which is the cue to ask whether data is being withheld or the person simply stopped.

## Rate and size

Polling a blind store lists only the author's directory for authors whose
heads are known to move. Full listings happen on open and on manual sync.
Segments are the unit of transfer; a typical day of farm entries is one segment
of a few kilobytes.
