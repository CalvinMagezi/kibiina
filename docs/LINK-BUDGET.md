# Link budget: what a sync costs on weak and costly links

Measured on the code, in virtual time, with one command. Written 2026-12-05.
Gaps G-150 and up in `GAPS.md` come from this page.

## Why this page exists

The people we build for pay for every megabyte and lose the connection in the
middle of a transfer. If a sync costs too much, takes too long or cannot finish
after a cut, the farm app is a toy, however good the cryptography is. This page
puts numbers on that so we fix the biggest problem first and not the most
interesting one.

The short version, before the detail:

1. **Money is not the main problem. Finishing is.** At about UGX 5,000 a
   gigabyte (below), a writer's phone spends under UGX 100 a month on sync at a
   history of 500 notes. What hurts is a catch-up or a photograph that never
   completes on a link that drops every few tens of kilobytes (G-150, G-153), and
   a catch-up of 500 notes that takes 4 minutes on 2G because it makes 507
   requests (G-152).
2. **An idle sync costs more the longer a farm has been using Kibiina** (G-151).
   At 500 notes in 500 files an idle sync reads a 36 KB listing, and a device
   that writes reads it twice. At 5,000 notes that is ten times more, every sync,
   to learn that nothing changed.
3. **The payload is small. The overhead is large.** A 100-byte note costs about
   236 bytes in the store and one request of about 500 bytes of headers on top.
   Joining records into fewer, larger files (G-152) cut a 500 note catch-up from
   4.4 minutes to 19.5 seconds on EDGE, with no change to the wire format.

## How to reproduce

```sh
cargo test -p kibiina-node --test link_budget                      # the guards, quick
cargo test -p kibiina-node --test link_budget report -- --ignored --nocapture   # the table below
```

Real devices (SQLite, real keys, real sealing) sync through one shared blind
store. Two small wrappers sit between them (`crates/kibiina-sync`):

- `MeteredStore` counts store calls and payload bytes. It costs nothing when
  unused, and an app can read it to show "data used" (G-157). The `kibiina`
  command keeps its own running total and shows it in `status`.
- `SimLink` pretends to be a bad link on a virtual clock: rate, round trip,
  packet loss, a cut part way through a transfer, a link that is up for 20 seconds
  and down for 40. Same seed, same numbers, on any machine, with no root and no
  real waiting. Linux `tc netem` needs root and does not run on a laptop or on
  every CI, so it is not the base. It is still worth running once on a lab
  device against the hub (G-156).

The links, all in `LinkProfile`:

| Name | Rate (down/up) | Round trip | Packet loss | Cuts |
|------|----------------|-----------:|------------:|------|
| 3G | 1.5 Mbit/s, 0.5 Mbit/s | 120 ms | 1% | none |
| 2G (EDGE) | 50 kbit/s both | 300 ms | 5% | none |
| 2G, cut about every 100 KB | as EDGE | 300 ms | 5% | mean 100 KB per connection |
| 2G, cut about every 30 KB | as EDGE | 300 ms | 5% | mean 30 KB per connection |
| 3G, up 20 s then down 40 s | as 3G | 120 ms | 1% | link gone 2 of every 3 minutes |

What each request adds: 300 bytes of request headers and 200 of reply headers,
and a new connection costs 3 round trips and 3.7 KB (a TLS handshake with a
certificate chain). These are estimates for a plain HTTPS road, not measured on
the hub, and they matter: **On the wire** below includes them, **Payload** does
not.

A cut that lands while a request is still going up leaves the store untouched. A
cut that lands while the reply comes down leaves the write done and the caller
unsure. Both must end with equal devices, and `link_budget.rs` checks that.

## What the model leaves out

TCP slow start (large transfers come out a little faster than real), other apps
sharing the link, radio sleep and tower changes, and any real phone. Treat time as
a floor and bytes as a close guide. Nothing here has run on a real phone or over
the real hub (G-156).

## Results

Each row is one job. **Payload** is what Kibiina asked of the store (names and
bodies). **On the wire** adds headers, handshakes and resent packets, and counts
what was wasted on tries that failed. **Tries** is how many times the sync was
started (with 1 s, 2 s, 4 s back-off up to a minute), and gives up at 40.

| What | Link | Store calls | Payload up | Payload down | On the wire | Time | Tries | Wasted |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| Idle sync, reader, 0 notes in 0 files | 3G | 4 | 287 B | 573 B | 6.6 KB | 0.9 s | 1 | 0 B |
| Idle sync, reader, 0 notes in 0 files | 2G (EDGE) | 3 | 216 B | 288 B | 6.2 KB | 3.4 s | 1 | 0 B |
| Idle sync, writer, 0 notes in 0 files | 2G (EDGE) | 3 | 216 B | 360 B | 6.3 KB | 3.4 s | 1 | 0 B |
| Idle sync, reader, 10 notes in 10 files | 3G | 4 | 287 B | 1221 B | 7.2 KB | 0.9 s | 1 | 0 B |
| Idle sync, reader, 10 notes in 10 files | 2G (EDGE) | 3 | 216 B | 936 B | 6.8 KB | 3.5 s | 1 | 0 B |
| Idle sync, writer, 10 notes in 10 files | 2G (EDGE) | 3 | 216 B | 1656 B | 7.6 KB | 3.6 s | 1 | 0 B |
| Idle sync, reader, 100 notes in 100 files | 3G | 4 | 287 B | 7701 B | 13.9 KB | 0.9 s | 1 | 0 B |
| Idle sync, reader, 100 notes in 100 files | 2G (EDGE) | 3 | 216 B | 7416 B | 14.9 KB | 5.4 s | 1 | 0 B |
| Idle sync, writer, 100 notes in 100 files | 2G (EDGE) | 3 | 216 B | 14.6 KB | 24.6 KB | 7.5 s | 1 | 0 B |
| Idle sync, reader, 500 notes in 500 files | 3G | 4 | 287 B | 36.5 KB | 43.5 KB | 1.1 s | 1 | 0 B |
| Idle sync, reader, 500 notes in 500 files | 2G (EDGE) | 3 | 216 B | 36.2 KB | 47.8 KB | 11.8 s | 1 | 0 B |
| Idle sync, writer, 500 notes in 500 files | 2G (EDGE) | 3 | 216 B | 72.2 KB | 86.2 KB | 18.6 s | 1 | 0 B |
| Add one note and sync (100 notes before) | 3G | 4 | 629 B | 14.6 KB | 23.0 KB | 1.5 s | 1 | 0 B |
| Other device fetches that one note | 3G | 5 | 358 B | 8115 B | 14.9 KB | 1.1 s | 1 | 0 B |
| Add one note and sync (100 notes before) | 2G (EDGE) | 4 | 629 B | 14.6 KB | 23.2 KB | 7.6 s | 1 | 0 B |
| Other device fetches that one note | 2G (EDGE) | 5 | 358 B | 8115 B | 14.9 KB | 4.8 s | 1 | 0 B |
| New device catches up, 100 notes, one file each | 3G | 107 | 7885 B | 43.3 KB | 109.1 KB | 14.5 s | 1 | 0 B |
| New device catches up, 100 notes, one file each | 2G (EDGE) | 107 | 7885 B | 43.3 KB | 111.3 KB | 54.4 s | 1 | 0 B |
| New device catches up, 100 notes, one file each | 2G, cut about every 100 KB | 108 | 7902 B | 50.7 KB | 124.4 KB | 59.6 s | 2 | 899 B |
| New device catches up, 100 notes, one file each | 2G, cut about every 30 KB | 111 | 7953 B | 73.0 KB | 162.6 KB | 86.0 s | 5 | 2252 B |
| New device catches up, 500 notes, one file each | 3G | 507 | 36.3 KB | 209.3 KB | 505.6 KB | 66.9 s | 1 | 0 B |
| New device catches up, 500 notes, one file each | 2G (EDGE) | 507 | 36.3 KB | 209.3 KB | 523.3 KB | 4.4 min | 1 | 0 B |
| New device catches up, 500 notes, one file each | 2G, cut about every 100 KB | 516 | 36.4 KB | 535.2 KB | 925.1 KB | 9.9 min | 10 | 3968 B |
| New device catches up, 500 notes, one file each | 2G, cut about every 30 KB | 19 | 971 B | 258.1 KB | 1292.9 KB | did not finish in 38.8 min | 40 | 989.9 KB |
| New device catches up, 500 notes, one file | 3G | 9 | 927 B | 85.3 KB | 94.4 KB | 2.0 s | 1 | 0 B |
| New device catches up, 500 notes, one file | 2G (EDGE) | 9 | 927 B | 85.3 KB | 95.8 KB | 19.5 s | 1 | 0 B |
| New device catches up, 500 notes, one file | 2G, cut about every 100 KB | 12 | 978 B | 86.4 KB | 322.2 KB | 71.5 s | 4 | 210.8 KB |
| New device catches up, 500 notes, one file | 2G, cut about every 30 KB | 41 | 751 B | 15.0 KB | 1233.4 KB | did not finish in 38.7 min | 40 | 1044.7 KB |
| Restore from the words, 100 notes | 2G (EDGE) | 113 | 8588 B | 50.3 KB | 122.6 KB | 59.2 s | 1 | 0 B |
| Send one 60 KB photograph | 3G | 6 | 60.9 KB | 360 B | 69.4 KB | 2.4 s | 1 | 0 B |
| Send one 60 KB photograph | 2G (EDGE) | 6 | 60.9 KB | 360 B | 70.8 KB | 15.2 s | 1 | 0 B |
| Send one 60 KB photograph | 2G, cut about every 100 KB | 6 | 60.9 KB | 360 B | 70.8 KB | 15.2 s | 1 | 0 B |
| Send one 60 KB photograph | 2G, cut about every 30 KB | 162 | 10.2 KB | 20.5 KB | 1207.2 KB | did not finish in 39.6 min | 40 | 932.2 KB |
| Send one 300 KB photograph | 3G | 10 | 301.6 KB | 360 B | 315.0 KB | 7.5 s | 1 | 0 B |
| Send one 300 KB photograph | 2G (EDGE) | 10 | 301.6 KB | 360 B | 328.9 KB | 64.3 s | 1 | 0 B |
| Send one 300 KB photograph | 2G, cut about every 100 KB | 27 | 302.6 KB | 3948 B | 457.1 KB | 1.9 min | 5 | 100.3 KB |
| Send one 300 KB photograph | 2G, cut about every 30 KB | 162 | 10.5 KB | 20.8 KB | 1256.7 KB | did not finish in 39.8 min | 40 | 981.5 KB |
| Add one note and sync | 3G, up 20 s then down 40 s | 4 | 616 B | 14.6 KB | 21.3 KB | 1.0 s | 1 | 0 B |
| A day, writer's phone (500 notes before) | 3G | 40 | 105.2 KB | 440.8 KB | 605.9 KB | 12.7 s | 6 | 0 B |
| A day, reader's phone (500 notes before) | 3G | 36 | 4572 B | 225.4 KB | 280.8 KB | 9.1 s | 6 | 0 B |
| A day, writer's phone (500 notes before) | 2G (EDGE) | 40 | 105.2 KB | 440.8 KB | 633.4 KB | 2.2 min | 6 | 0 B |
| A day, reader's phone (500 notes before) | 2G (EDGE) | 36 | 4572 B | 225.4 KB | 297.1 KB | 73.9 s | 6 | 0 B |

Reading the table:

- **Idle sync grows with history.** Reader: 0.6 KB of payload at 0 notes, 7.4 KB
  at 100, 36 KB at 500. Writer: double that, because pull and push each list the
  circle. The one new note that a sync is for costs 629 bytes up.
- **Catch-up is one request per file.** 500 notes written one per sync make 500
  files and 507 requests. The same notes in one file make 9 requests.
- **A cut ends the old catch-up for good.** Before G-150 was fixed, a catch-up
  that was cut kept nothing, so any history larger than one run of the link never
  arrived. That is why the first run of the 60-note test could not finish in 200
  tries. It is fixed here: progress is kept on every try.
- **Rows that did not finish** are not a model quirk. On a link that drops every
  30 KB, a 36 KB listing, an 85 KB file or a 64 KB photograph piece cannot be
  transferred whole, and nothing in the store calls can be resumed part way (G-153).

## The cost in shillings

Prices, from Uganda press and operator pages read in 2026: a 1 GB to 1.5 GB
no-expiry bundle is UGX 5,000, and a monthly 10 GB bundle is UGX 20,000 to 26,000
(about UGX 2,000 a gigabyte at the big end). Small top-ups cost more per
megabyte and many people buy them a few hundred shillings at a time. This page
uses **UGX 5 per megabyte** and shows the range UGX 2 to UGX 10 in the last
column. Prices move; check them before quoting. Sources: Kampala Edge Times
(May 2026), MTN Uganda monthly bundle notice.

A day for a writer's phone and a reader's phone on a farm with 500 notes already:
six syncs each, six notes written by each side, one 100 KB photograph from the
writer. The "A day" rows above, at 3G:

| | On the wire a day | UGX a day at 5/MB | UGX a month | Range a month (2 to 10 UGX/MB) |
|---|---:|---:|---:|---:|
| Writer's phone | 606 KB | 3.0 | 91 | 36 to 182 |
| Reader's phone | 281 KB | 1.4 | 42 | 17 to 84 |

Other one-off costs at UGX 5 per MB, on 3G or EDGE (the bytes are the same):

| Job | On the wire | UGX |
|---|---:|---:|
| One 60 KB photograph | 71 KB | 0.4 |
| One 300 KB photograph | 329 KB | 1.6 |
| New phone catches up on 500 notes, one file each | 523 KB | 2.6 |
| The same 500 notes in one file | 96 KB | 0.5 |
| Restore from the words, 100 notes | 123 KB | 0.6 |
| Idle sync at 500 notes (writer), before G-151 | 86 KB | 0.4 |
| Idle sync at 0 notes | 6.3 KB | 0.03 |

How it grows: the daily cost has two parts. The part that grows is listing. At
500 notes the writer's day is about 440 KB of listing, so a farm with 5,000 notes
in as many files would spend about 4.4 MB a day (UGX 22, about UGX 660 a month)
until G-151 is fixed. That is still small money. It is a lot of **time** on 2G: 86
KB of idle listing is 18.6 seconds per sync, and the phone keeps its radio
awake all that time.

What this says about priorities: UGX 100 a month is cheap next to what a dairy
sale is worth, so do not spend a month saving bytes that cost UGX 5. Spend it on
making sure a sync always finishes, on keeping the number of requests low
because round trips and headers are most of the time on EDGE, and on never
sending a photograph twice.

## Findings, in order of what to fix

| # | Finding | Evidence | Gap | State |
|---|---------|----------|-----|-------|
| 1 | A cut pull kept nothing it had fetched, so a catch-up bigger than one run of the link never finished | 60 notes, EDGE cut about 30 KB: failed 200 tries. After: finishes | G-150 | fixed in this change |
| 2 | Idle sync lists the whole circle, twice for a writer | 36 KB reader, 72 KB writer at 500 notes | G-151 | fixed for the folder road and the reference store (below) |
| 3 | One request per file, and one file per sync that had news | 507 requests for 500 notes, 4.4 min on EDGE, against 9 requests and 19.5 s for one file | G-152 | fixed: joined once a day, readers skip what a wider file covers |
| 4 | A file or a photograph piece larger than one run of the link cannot be sent or fetched | 85 KB segment and 64 KB piece never finish at a cut about every 30 KB. At 100 KB they finish with 210 KB wasted | G-153 | fixed for segments and photographs up to 2 MB. A listing and a file past 32 KB still cannot resume (G-158) |
| 5 | Browsers ask the store for permission before every call from another site, and the reference store lets them remember it for 5 seconds | not measured here, see the gap | G-154 | reference store fixed, browser effect not measured |
| 6 | An empty idle sync costs 6.3 KB for 0.5 KB of payload: the handshake and three sets of headers. The refused pointer added 1.1 KB | table | G-155 | fixed for the hub: one call (below) |
| 8 | A listing of a long directory cannot resume or be paged | joined catch-up of 500 notes does not finish at a cut about every 30 KB | G-158 | fixed: paged (below) |
| 7 | The model is unproven against a real link | none yet | G-156 | open |

## After listing deltas (G-151)

Same harness, same links, after the second change. A device that has dealt with
at least 64 segments and has listed the whole directory within the last day asks
each author's directory only for names after what it holds (`pull_delta`), and
asks its own directory only for names after what it knows it has sent
(`push_after`). It also stops fetching back the segments it just uploaded. A whole
listing still happens once a day, because only that finds a segment the store lost
or one that starts before what we hold. Below 64 segments a whole listing is
cheaper than one request per author, so nothing changes for a young circle.

| Job | Before | After |
|-----|-------:|------:|
| Idle sync, reader, 500 notes in 500 files, payload down | 36.2 KB | 0 B |
| Idle sync, writer, same, on the wire | 86.2 KB, 18.6 s on EDGE | 6.5 KB, 3.7 s |
| Idle sync at 100 notes, on the wire | 14.9 KB reader, 24.6 KB writer | 6.5 KB both |
| Add one note and sync, 100 notes before, on the wire | 23.2 KB | 7.4 KB |
| A day, writer's phone, 500 notes before (wire) | 606 KB, 2.2 min on EDGE | 152 KB, 49 s |
| A day, reader's phone (wire) | 281 KB, 74 s on EDGE | 51 KB, 30 s |

The idle sync is now flat: 6.5 KB at 100 notes and at 500, and `an_idle_sync_does_not_grow_with_history`
holds it there. What is left of the 6.5 KB is the connection (3.7 KB of handshake)
and four sets of headers, which is G-155. At UGX 5 per MB the writer's month
falls from about UGX 91 to about UGX 23, and the reader's from 42 to 8. In
shillings that is small. In time it is the difference between a sync you wait for
and one you do not notice.

Not done, and said plainly: the Rust hub client (PR 20) and the TypeScript
`HttpStore` still list whole directories, because they use the default
`list_after`. The reference store (`tools/blind-server.mjs`) now answers
`?list=<prefix>&after=<name>`, so wiring them is a small change once PR 20 is
merged. The browser engine lists in JavaScript before it runs the sync, so it
needs its own change.

## After bigger files that fit between cuts (G-152, G-153, G-155)

Third change, same harness. Four things:

1. **Segments are cut at about 32 KB** (`TARGET_SEGMENT_BYTES`), as well as at 500
   entries or a key change. A segment is one request that cannot resume, so it
   must be able to finish between two cuts. The format does not change.
2. **Small segments are joined** about once a day (`compact`, run with the whole
   listing). Eight or more small neighbours become segments of about 32 KB. The
   small ones stay, since nothing may be removed during a sync, and readers fetch
   in log order and skip a file that a wider one already covers.
3. **Photographs up to 2 MB are sealed in 16 KB pieces**, not 64 KB (`chunk_size`).
   Readers follow the record, which lists the pieces, so any size opens.
4. **The recovery pointer is sent only when it is new**, and on the daily whole
   listing. It is a body of 1.1 KB since the hybrid wrap landed (PR 21), and the
   store refused it on every sync.

| Job | Before | After |
|-----|-------:|------:|
| New phone, 500 notes in 500 files, EDGE | 507 requests, 4.4 min | 11 requests, 29 s (after a joining pass) |
| 500 notes in one file, cuts about every 100 KB | 71.5 s, 210 KB wasted | 29.8 s, 17 KB wasted |
| 500 notes in one file, cuts about every 30 KB | did not finish | finishes, 6.3 min |
| 100 notes in 100 files, cuts about every 30 KB | 86 s | 4.6 min (more tries, it finishes) |
| 60 KB photograph, cuts about every 30 KB | did not finish | finishes, 56 s |
| 300 KB photograph, cuts about every 100 KB | 1.9 min, 100 KB wasted | 1.8 min, 12 KB wasted |
| 300 KB photograph, cuts about every 30 KB | did not finish | finishes, 34 min on a link that is cut about 11 times |
| 300 KB photograph, steady EDGE | 10 requests, 64 s | 24 requests, 70 s |
| Idle sync on the wire, any history | 6.5 KB, 1.3 KB of it a refused pointer | 6.5 KB with 1.5 KB payload, nothing written |

The price of the smaller pieces is on a steady link: 14 more requests for a 300 KB
photograph, about 6 seconds on EDGE. That is the right trade for people whose links
drop, and a small cost for those whose links do not.

What is still not fixed: a **listing** cannot resume, and a new device must list
a directory whole. 500 names are 36 KB, which a link that drops every 30 KB
cannot carry in one go, so even the joined catch-up does not finish at that cut
rate (G-158). Fix: a limit on a listing, so a device asks for 200 names at a time
and each answer fits between cuts. And a file larger than a run of the link still
cannot be fetched part way: HTTP `Range` on the fetch would let a retry carry on
(G-153, hub and browser road).

## After paged listings and one question for what is new (G-155, G-158, G-085)

Fourth change, ADR-0040. Measured over a real hub on loopback with real
devices (`crates/kibiina-net/tests/listing.rs`), counting bytes on the socket
of the old road, with no TLS. The secure road differs by its hello and frame
overhead. Nothing has run on a phone.

| One `kibiina sync` with nothing new | Before | After |
|---|---:|---:|
| 2 records | 3 calls, 3.0 KB | 1 call, 581 B |
| 150 records | 3 calls, 12.5 KB | 1 call, 581 B |

- **A device asks for the newest name in each directory**, and lists only the
  directories that have something after what it holds.
- **A listing comes in pages of 200 names** (about 15 KB). A test cuts every
  connection after 20 KB: 1,000 names (74 KB) still arrive.
- **The browser** asks the reference store for pages too, keeps each page's
  `ETag` while the app is open, and carries a broken download on with `Range`.
  It does not use `after` yet, so a directory that changed is read again from
  its first changed page (G-414).

## What was fixed in the first change

- **G-150.** `pull` now ingests every segment that arrived before it returns a
  store error, and `sync` and restore save that progress. Ingest judges no roles
  (roles are judged by seq at replay, ADR-0012), so a part of the history is safe
  to ingest alone. Test: `a_cut_catch_up_keeps_what_it_fetched_and_the_retry_fetches_only_the_rest`.
- The harness itself: `MeteredStore`, `SimLink`, `LinkProfile`, a borrowed store
  that is a store (`&T`), and `crates/kibiina-node/tests/link_budget.rs` with
  three guards (cut catch-up converges, flapping link converges, a lost reply
  duplicates nothing).

## Proposals that need a decision (not done here)

None of these touch the wire formats owned by the suite id, hybrid and checkpoint
work (PRs 19, 21 and 24).

1. **Listing deltas (G-151). Built, see above.** `list_after(prefix, after)` on
   `BlindStore`, with a default that lists and filters so every store still works.
   No change to names or files. Still to do: the hub client and the browser path.
2. **Bigger, fewer files (G-152). Built, see above.** Spec 05 already said
   "readers prefer the widest range"; now the code does it. No change to the format.
3. **Resumable pieces (G-153). Built for segments (32 KB) and photographs up to
   2 MB (16 KB pieces), see above.** Still to do: ranged GET (HTTP `Range`, a new
   optional store call) for what is larger, and a limit on a listing (G-158).
4. **Browser permission cache (G-154).** Send `access-control-max-age` from the
   reference store and the hub so the browser asks once an hour and not every few
   seconds. When the page and the store share one origin there is no such request.
5. **Pointer and handshake (G-155).** The pointer is no longer sent on every sync
   (built, above). Still open: a cheaper "anything new?" probe would let an idle sync cost one small
   request: a single listing of just the newest name per author.
6. **Compression.** Measured on 200 sample sale records of about 99 bytes each:
   compressing each one alone saves 7%, because every entry is sealed on its own.
   Compressing 200 together saves 96%, but that needs the app to write them as one
   entry. So protocol-level compression is not worth building. An app that can
   write a day of records as one entry should. Photographs are already compressed.
7. **Show the data used (G-157).** Apps can read `MeteredStore` and show "this
   sync used 12 KB". People on prepaid bundles budget by the kilobyte, and a
   number they can see is a number they trust. Also offer "sync only on wifi" and a
   sync that stays quiet when the balance is zero. The command line now shows the
   total in `kibiina status` and says the size before a large fetch; wifi-only and
   the quiet mode are for an app, which can see the network.

## Still to measure

Real phone and real network (Samsung A32, Intel and Apple-chip Macs on a throttled
hotspot): run the hub with `tc netem` or a Network Link Conditioner profile and
compare with this model. Slow start for large files. Battery. HTTP/2 headers
(smaller than the 500 bytes assumed). The browser path through the HTTP store,
including preflight (G-154).
