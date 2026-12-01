# 05. Segments and blind stores

Status: proposed. The naming code and the folder store already exist in
`kibiina-sync` and are tested. The rest follows.

## What a blind store is

Anything that can keep named byte strings and answer three questions:

| Call | Meaning |
|------|---------|
| `put_if_absent(name, bytes)` | Write unless the name is taken. Reports whether it wrote. Never overwrites |
| `get(name)` | Return the bytes or nothing |
| `list(prefix)` | Names that start with the prefix, sorted |

That is the whole contract. It is small enough that a folder, a WebDAV share, a
Drive folder or an object bucket can all meet it. Nothing may be edited after
writing, and nothing in the contract needs the store to understand a circle.

Name rules (`validate_name`): `/`-separated segments of `a-z 0-9 . _ -`, no
empty segment, none starting with a dot, at most 200 bytes.

## Segments

A segment holds one author's entries from `first_seq` to `last_seq`, inclusive.

```
<circle_tag>/<author_tag>/<first_seq>-<last_seq>.seg
```

- `circle_tag` and `author_tag` are 16 lowercase hex characters derived from the epoch key with the label `circle/v0/segment-tag`. A store cannot link them to a circle or a person. After a key rotation new segments use new tags, and old directories stay readable.
- `first_seq` and `last_seq` are 16-digit hex, so names sort in log order.
- A segment is immutable. To compact many small segments, write one large segment with a wider range. Readers prefer the widest range and ignore ranges it covers. Old small segments MAY be removed later, never during a sync.
- Inside a segment the circle id and author appear once, `prev` is omitted and rechecked on read (03, size budget).

## Segment envelope

A header names its author, kind, clock and chain. Those are authenticated but
not secret from members, and they must be secret from a store. So a segment is
sealed as a whole:

```
segment bytes = nonce (24) || AEAD(epoch_key, nonce, aad = segment name, plaintext)
plaintext     = canonical CBOR: circle id, author, list of (header minus repeated fields, ciphertext, signature)
```

The envelope is opened first, then every entry goes through the ingest checks in
03. The outer layer hides headers from the store. The inner layer is what
members verify and what a fork proof is made of. Cost: 40 bytes per segment.
Direct peer connections run inside an authenticated, encrypted channel, so they
need no envelope.

## Uploading

1. Seal entries as normal. Write the segment locally first.
2. `put_if_absent` it. If it reports "already there", fetch and compare. Identical bytes: fine. Different bytes under the same name: this is fork evidence (S35). Keep both, report, do not overwrite.
3. A failed upload leaves nothing visible: the folder store writes through a temporary file and a hard link, and other stores MUST offer an equivalent.

## What the store sees

Names, sizes, upload times and the network address of whoever connects. It
sees how active a circle is and roughly when. It does not see the circle, the
authors, the kinds or the contents. `docs/THREAT_MODEL.md` lists this as the
contract and scenario S55 checks it.

## Credentials

Write access to a store is circle data. It is sealed in a `store.config`
control entry (02), so a new member receives it when they join and a removed
member loses it at the next rotation, when the admin also changes it at the
store. Credentials never appear in the repository, in the app bundle or in a
URL. A leaked credential lets someone fill the store with junk; it does not let
them read or alter anything. Junk is rejected by ingest checks and costs only
space. Restricting writes by prefix at the store is a hardening step.

## Candidate stores

None is chosen yet. See `docs/HOSTING.md` and Q3 in `docs/OPEN_QUESTIONS.md`.
Evaluate on: free tier and its terms, whether a browser can talk to it
directly (cross-origin rules), whether put-if-absent is atomic, how credentials
are scoped, and how it behaves on the farm's connection.
