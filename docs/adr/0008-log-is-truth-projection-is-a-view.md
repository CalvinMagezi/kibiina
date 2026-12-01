# ADR-0008: The log is the truth, the database is a view

Status: accepted 2026-12-01, subject to the spike measurements in ADR-0003.

## Context

A maintainer asked whether the estate needs a new database engine built for phones
and shared backup. The honest split of that wish into three jobs:

1. **Storing pages safely on a phone that loses power mid-write.** SQLite does this, on every phone we own, with decades of testing behind it. Writing our own would mean learning those lessons again on the cheapest hardware we will ever use.
2. **Keeping a signed, encrypted, replicated history and recovering it.** Nothing off the shelf does this the way the estate needs (ADR-0003). This is the part worth building.
3. **Answering questions about the records.** People and apps want SQL, filters and totals.

## Decision

- **The log is the only source of truth.** Segments and blobs are what we replicate, back up and restore.
- **The database is a projection.** Each device folds the log into a local SQLite file (`docs/ARCHITECTURE.md`). If the file is lost, damaged or the schema changes, we delete it and replay. Apps read and query the projection. They write by appending entries, never by writing to the projection.
- **The projection driver is pluggable behind a small trait,** with SQLite as the default and the only one we write now. If the spike shows SQLite is too big or slow for the cheapest phone in a browser, we swap the driver and nothing else moves.
- **We do not build a storage engine.** No pages, no B-trees, no write-ahead log of our own.
- **How it is described.** "A replicated log with SQL views." Not "a database engine".

## What goes in the log, and what does not

The log carries **facts and summaries**, not raw streams. At the 256 byte entry
budget:

| Example | Entries per day | Size per year |
|---------|-----------------|---------------|
| 200 sensors, one reading an hour | 4,800 | about 450 MB |
| 200 sensors, one reading a minute | 288,000 | about 27 GB |

The first is fine. The second would fill phones and make replay slow. So a
sensor hub keeps raw readings in its own local store with a retention window
and writes to the log only: state changes, alarms, and aggregates (hourly or
daily). Photos and documents go through the blob store with a byte budget
(spec 07). `docs/ESTATE.md` lists the data classes. Lab experiment L1-8 finds
the real ceiling on our own devices.

## Consequences

- A corrupted app database is an annoyance, not a loss.
- Schema changes are a replay. Each consumer ships a reducer (what an entry means) and a projection (what tables it makes) and owns both.
- Backup means copying segments, which are immutable. That is easy to verify and easy to copy by any road, including a USB stick.
- Replay time on a cheap phone becomes a number we measure and a budget we keep. Checkpoints (spec 08) let a new device start from a signed snapshot instead of replaying everything.

## Revisit

If replay of a realistic farm history takes more than a minute on the cheapest
phone in the lab, or the SQLite build is too large for the browser, change the
driver or add a snapshot step. If a time series store is needed for the estate,
it sits beside this as a hub-local store and feeds summaries in.
