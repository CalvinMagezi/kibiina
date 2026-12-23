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

One call is optional: `list_after(prefix, after)`, the names that start with the prefix and sort after `after`. A store that cannot answer it cheaply is asked to list and the caller filters, so the contract below is unchanged. A device that holds many segments uses it to ask each author's directory for names after what it holds, and lists whole directories about once a day (the whole listing is what finds a segment the store lost, or one that starts before what the device holds).

Two more are optional, for a store reached over a network. `heads(prefix)` is the last name in sort order of every directory under the prefix, so one question says which authors have written something new. A device then lists only those directories. Without it a device asks each directory. A listing MAY come in pages, each a request of its own that can be tried again, so that a long listing survives a link that drops (the hub's form of it is in `docs/HUB.md`, ADR-0040). A store MAY also send a file from a given byte.

A device keeps its notes (what a place already holds, when it was last listed whole, what was last sent there) for each place apart. Two places are two copies, and what is true of one says nothing about the other.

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

- `circle_tag` and `author_tag` are 16 lowercase hex characters: the first 8 bytes of `H("circle/v0/segment-tag", "circle", epoch_key, circle_id)` and of `H("circle/v0/segment-tag", "author", epoch_key, author_id)`. A store cannot link them to a circle or a person. After a key rotation new segments use new tags, and old directories stay readable: a reader lists the directory of every epoch key it holds. An epoch can have more than one key (02, ADR-0030): a writer seals under the smallest it holds, and a reader lists the directory of each.
- `first_seq` and `last_seq` are 16 lowercase hex digits, so names sort in log order. A name with capitals, a sign or another length is not a segment name and is ignored.
- A segment is immutable. To compact many small segments, write one large segment with a wider range. Readers prefer the widest range and ignore ranges it covers: a reader fetches in log order, and does not fetch a segment whose range a wider one it holds already covers. A wider segment that does not open covers nothing, so the narrow ones are read. Old small segments MAY be removed later, never during a sync. A writer joins runs of at least eight small neighbours about once a day (`kibiina_sync::compact`).
- A writer cuts a run at about 32 KB (`TARGET_SEGMENT_BYTES`), or 500 entries, or an epoch change, whichever comes first. A segment is one request to send and one to fetch, and neither can resume part way, so on a link that drops every few tens of kilobytes it must be short enough to finish between two drops. A reader accepts any size up to its limit. Nothing in the format changes.
- Inside a segment the circle id and author appear once. Each entry drops `seq` and `prev`: both follow from order and the name, and are checked again when the entry is ingested, because the id, and so the signature, depends on them. Only the first entry carries its `prev`. A `control_head` equal to the previous entry's is written as the integer 0. The genesis, whose header carries zeros for its circle, is restored from the entry's kind and seq. Measured: about 136 bytes added per entry with a 100-byte payload (budget 140, `docs/measurements.md`).

## Keys left for a member

```
<tag>/<name>.ptr
```

- `tag` is 32 hex characters: the first 16 bytes of `H("circle/v0/key-drop", circle_id, member_agreement_public)`, the public key with its suite byte.
- `name` is 16 hex characters: the first 8 bytes of `H("circle/v0/key-drop", check...)` over the checks of the keys inside, sorted. The same keys find the name taken.
- The body is the box of the recovery pointer (06): the circle id and the keys, sealed to the member.

A member lists its directory only when it has reason to: entries it fetched wait for ones before them, or it misses a key. It reads at most 64 files of at most 64 KiB and takes at most 128 keys. Files that do not open or name another circle are skipped. Anyone who can write to the store can leave a file there, so the keys are hints (02, rule 11). An admin offers a file again once a day, in case the store lost it. A bundle carries the files too.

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
3. A failed upload leaves nothing visible: the folder store writes through a temporary file and then gives it its name in one step that fails if the name exists: a hard link, or on a file system that refuses links a claim file made with exclusive create followed by a rename. Other stores MUST offer an equivalent.

## Bundles (`.circle` files)

A bundle is a store in one file, so it can travel by chat, email or cable. It is
the 16 bytes `KIBIINA-BUNDLE\0\1` and then a CBOR array of `[name, bytes]`
pairs, the sealed segments exactly as a store would hold them. Import puts them
in a memory store and pulls from it, so every entry passes the checks in 03. The
reader refuses more than 100,000 files, a name over 200 bytes or a file over 8
MiB, so a hostile file cannot make it allocate without limit. Export carries every
author's entries, the keys left for members, the recovery pointer and any
tombstone (06), so the file and the eight words are enough to restore
(ADR-0065).

## Pull and push

Pull lists the directory of each epoch key we hold and fetches names we have not
finished with. It opens each segment, ingests the entries (control first) and
remembers a name only when all its entries are stored or refused for good. A
segment with entries still waiting for earlier ones is fetched again later, so a
lost segment (S34) costs nothing once it is replaced. A pull that loses the link keeps every segment that had arrived: they are ingested before the error is returned, so a catch-up bigger than one run of the link still finishes. Push uploads only the
device's own log, in runs of at most 500 entries and about 32 KB (a reader refuses a segment over 8 MiB, so a single entry near that size travels alone), and fills any hole left by a
lost segment. If put-if-absent says the name is taken, the device compares the
entries inside: the same entries are fine, different ones are fork evidence (S35).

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
