# Product thinking

Written before the code so the code can be judged against it. Read ADR-0007
first: this is an internal tool. We are its only customer.

## The problem

The estate's systems, and the farms and businesses around it, keep their
records on one phone, one notebook or one person's memory. When the phone
breaks, the manager leaves or the notebook is lost, the history goes with it.
A small dairy farm shows the cost: years of milk, herd and money records, then
a gap of many years, and nobody can say why the herd shrank.

The usual fix is a hosted app with a server and a monthly bill. That puts the
data on someone else's machine, depends on one company staying alive and
online, and costs money we would rather spend on the land. A shared
spreadsheet has no history, no author for each change, no offline mode and no
safe way to give a relative or a worker only part of the job.

## What we are building

A small library and a few tools that let a group of our own devices keep one
encrypted history together. Any device can write offline. Any device can be
lost without losing the history. Nobody who hosts a page or stores a backup can
read it. A person who is not technical can join and add records.

It is infrastructure for our apps, not an app. It is also not a product. The
farm app, the bookkeeping app and the estate's systems sit on top of it and are
separate projects (`docs/ESTATE.md`).

## Who it serves, in order

| Order | Consumer | What it needs |
|-------|----------|---------------|
| 1 | pilot dairy farm: the manager, the family who own it, relatives who hold old records | Record the day offline on an iPad. Let family add missing years from their own phones. Never lose the history. Show a partner the numbers and prove they were not rewritten |
| 2 | A bookkeeping assistant for small founders | Capture cash and instalments offline on a cheap phone, hand a worker's report to the founder as data, restore everything on a new phone |
| 3 | The family coffee business | Field data that survives bad connectivity and a lost phone, with an always-on copy on our own server |
| 4 | A personal assistant app and the maintainers' own devices | Prove it across our own devices, and find the gaps early |
| 5 | The estate's systems as they are built | Records and machine facts per system, hubs that serve the local network, estate-wide backup with no outside party |

The bookkeeping app's users are users of that app. They never meet this layer.

## Scale of value

Value here is records saved, time to recover and money not spent on rented
servers. It is not revenue.

- Pilot farm: a missing seven years is the evidence. If the next seven are safe, the farm can prove its numbers to a partner, and a revival has a baseline to improve on.
- Bookkeeping app: the pilot is five startups for two months, with a cost target of about five dollars per user per month. A layer that costs nothing to host removes most of that cost.
- The estate: every system built on the land, for as long as it runs. The layer is judged by whether a small team can keep it alive for decades and whether staff, who may have little money and a cheap phone, can use the apps on top of it without help.

The honest limit: this only matters if the people it is for can use it without
help. A layer nobody can join is a hobby. Human scenarios S49 to S53 are as
important as the cryptography.

## Principles

1. **Offline first.** Connectivity is a bonus.
2. **No server we must run.** Anything we host must be replaceable by a folder.
3. **No money in the loop.** No accounts, no billing, no tokens, no hosted service of ours.
4. **Plain words.** Instructions a farm worker's relative can follow. No jargon in anything a user sees.
5. **Boring crypto.** Audited primitives, standard constructions, small surface. A named internal review before resident data goes in.
6. **Honest limits.** The docs say what this does not protect against.
7. **Use what we own.** Spare phones and laptops before purchases (ADR-0010).
8. **Control never waits for sync.** Anything that moves a valve or opens a gate decides locally (`docs/ESTATE.md`).

## Non-goals

No consensus, no cryptocurrency, no shared database for strangers, no hosted
service, no promise of anonymity, no automatic deletion from devices that never
sync again, no support for outsiders, no marketing (ADR-0007).

## How we will know it works

| Measure | Target | When |
|---------|--------|------|
| A blank device restored from words and a store, state identical | 100 percent across all restore scenarios | M4 |
| A relative joins and adds a record without help | within 10 minutes, 4 of 5 people | M5 |
| The farm manager's day recorded offline appears for the owner | within 15 minutes of Wi-Fi | M5 |
| Entry overhead | at most 256 bytes alone, 140 in a segment | M1 |
| Copies in the live farm circle | at least 3, in at least 2 places, restore tested within 35 days | pilot |
| Real circles in use | at least 2 (farm and one more) before we call the API stable | by M7 |
| Team time to keep it alive once two apps use it | under a day a week | after M7 |

## When to stop or change course

- If the spike shows an existing library meets the log and sync needs, adopt it and shrink this project to the circle, recovery and tooling (ADR-0003).
- If the farm app is not on this layer 90 days after M5, stop generalising and fold what exists back into the farm app (ADR-0007).
- If the people it is for cannot complete the human scenarios, redesign the flow before adding features.
- If a Lab 0 or Lab 1 result shows a cheap phone cannot do a job we assumed it could (stay awake, hold the history, replay in a minute), change the design, not the lab.

## Product questions the build must keep asking

1. Does this change help a person recover or contribute, or is it protocol elegance?
2. What does it cost the user in minutes, bytes, and things to remember?
3. What happens on the worst day: lost device, flat battery, wrong word, no signal?
4. Would a farm worker or a relative, with a cheap phone and a bad connection, finish this alone?
5. Does an estate app need this in the next quarter? If not, write it down and wait.
