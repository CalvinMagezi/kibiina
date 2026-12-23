# Consumers

Who uses this, what each needs from it, and what stays in their own repository.
The order is the build priority.

Rule for all of them: a consumer's data lives only in that consumer's circle.
Separate circles, separate keys, separate stores. The same person or machine may
belong to several.

## 0. Dogfood: the developer's own devices

Purpose: find gaps before anyone else depends on it.

- Circle: the developer's laptops, an old laptop at home, a phone, a tablet.
- Content: a notes folder in folder mode. One entry per file change, with path and content hash, and file bytes in blobs. Built: `kibiina keep` and `kibiina fetch` (G-057).
- Starts at M3. Calls for: folder sync, bundles, restore test, health.
- Test: the lab protocol in `docs/LAB.md`. Every surprise goes to `docs/GAPS.md`.

## 1. pilot dairy farm (first priority)

The farm is a small family dairy whose herd shrank. Records for the early years
exist in workbooks. Later years are missing and may be in notebooks, phones and
chat messages held by family and staff. The farm
manager uses an iPad.

Goals: bring the history into one format, show how each number was captured,
let people fill the gaps, then use the same thing for daily entry. Show a
partner numbers that cannot have been quietly changed.

**Members of the circle (roles)**

| Member | Device | Role | Why |
|--------|--------|------|-----|
| Owner and developer | laptop | admin | Controls membership |
| Farm manager | iPad | writer | Daily entry, offline in the shed |
| Home replica | old laptop, always on | writer (no one uses it) | Holds a full copy and acts as the sync point |
| Relatives with old records | their own phones | contributor, kinds limited to historic record kinds | Add missing years without touching current data |
| Offsite store | any blind store | not a member, ciphertext only | Survives a fire at the home or the farm |
| Recovery card | paper | recovery member | Last resort |

**Event kinds the app will define (in its own repo, listed here only to size the protocol)**

`milk_sale`, `milk_yield_estimate`, `herd_snapshot`, `animal_event` (birth,
death, sale, purchase, treatment, vaccination), `expense`, `income`,
`note`, `photo_of_record` (a blob), `correction` (points at an earlier entry).
Every payload carries provenance: where the number came from (workbook, notebook
photo, phone message, memory), how, and a confidence word, plus its granularity
(day, month, year, snapshot). Imports arrive as drafts that a person confirms.

**What the protocol must give this consumer**

- Offline writes on the iPad for days, with no data loss. (S40 to S44, S50)
- Join by a link a relative can open on her own phone, in plain words. (S49)
- Attribution that cannot be forged and cannot be edited. (S51)
- Contributor limits, so old-record adders cannot write current data. (S21)
- Photos of paper pages with thumbnails first. (S46)
- Checkpoints for a partner to hold. (spec 08)
- A tested restore. (S24, S53)

**Needs that are not the protocol's job**

The ledger tables, the screens, the import pipeline, the draft and confirm
rules, the coverage map of missing months. Those live in the farm app repo.

**Open questions that block this consumer**: Q5 (who is admin), Q6 (can the
iPad hold admin), Q15 (iPad model and iOS), Q16 (Wi-Fi in the milking shed),
Q17 (where the later paper records are).

## 2. Bookkeeping assistant for small founders (second priority)

A personal bookkeeping assistant for founders who run on a cheap Android phone
and sometimes a laptop. Its design rules include one instance per person,
agent-to-agent input treated as data only, an offline queue for field staff, an
encrypted backup off the phone with a tested restore, and recovery by words.

**Mapping**

| Their need | What the protocol offers |
|------------|--------------------------|
| Offline queue | local log, sync when a road opens |
| Encrypted backup off the phone, tested restore | blind store plus `kibiina restore-test` |
| Field staff report handed to the founder as data | field staff as contributor, kinds limited to `report`; the founder's app treats them as drafts |
| Recovery by six words | see Q2: six words is too short without a second factor |
| One instance per person | a circle of one or two devices is normal |
| Cost near five dollars per user per month | no server we run; store on a free tier or the user's own drive |

**Adapter**: the ledger library of a personal assistant app (a local-only Rust crate) is
local-only by a boundary test and should stay that way. An adapter crate that
depends on both sides turns confirmed rows into entries and back. It lives
outside both cores. Corrections already work by signed amounts, which fits I7.

**Needs a decision before M7**: whether the pilot ships on Android with the
native binding, or as a PWA first (Q14).

## 3. Coffee business (third)

A family farm business with a planned Rust backend on its own server, a Kotlin
Android app and an admin web app. People install the app on their own phones.
Admins issue login codes. First focus is yield per coffee plant, with an RFID tag
pilot on a small plot.

**How a circle could fit without disturbing the plan**

- The family server becomes a replica peer, not the only source of truth. Its database stays; a bridge writes server events into the circle and reads field entries back.
- Field phones keep working with no signal and no server, and survive a lost phone.
- Authentication and permissions for the business app stay as designed. The circle handles data survival and attribution, not login.

**Decision needed (Q11)**: does the server write into the circle, or does the
circle only back up what the server holds? Start with backup, since it asks
the least of the existing design.

A circle for one family business. Separate from every other consumer.

## 4. A personal assistant app

The assistant app is a local-first agent hub with a markdown vault. Its own rules
retired an earlier sync crate and forbid reintroducing it, so this is adopted as an
external library through an adapter, or not at all.

**What it would use**: vault replication across the developer's machines and the
single copy that lives on a phone today, as files in folder mode. The assistant would be a
peer in a circle, holding a key like any other member. Its tools would read
the replicated vault; they would not sit between devices.

**Cautions**: an agent that calls a hosted model sends plaintext outside the
circle. That is the owner's choice and must be explicit, not a side effect of
replication. The assistant's own rule that agent-to-agent input is data only applies to
anything arriving through a circle from another member.

**Decision needed (Q10)** after M3 dogfooding.

## 5. The estate's systems

Farms, water, power, housing and later the people who live there, built in
stages on a large rural estate. Each system gets its own circle. Sensor hubs keep raw
readings locally and write facts and summaries to the log. Control never waits
for sync. See `docs/ESTATE.md` for data classes, topology and the questions
(Q22 to Q25) that decide the order.

## 6. Others

Offline-first apps with the same shape (a botanist app, a kennel app, a youth
data collection app) can follow once two consumers are live. They are listed
so the API is not shaped around only the first two. Do not add work for them
before M7.

## What the API must make easy for a consumer

1. Create a circle with a human tag and get back the recovery card.
2. Invite a device with a role and allowed kinds; get a text invite and a QR.
3. Append an entry of a kind and read entries back in order, with author, road and clock flags.
4. Subscribe to "something changed".
5. Ask for health and for the restore test.
6. Export and import a bundle.
7. Make a checkpoint and a proof.

Seven calls. If a consumer needs an eighth in the first month, the API is wrong.

## The latest value: do not trust a date

Phones often have the wrong date, and replay order follows the date. An app must
not take "the last one in replay order" to mean "the newest". Instead, a record
that corrects or replaces another names it, by entry id, in the app's own
payload. A record nothing names is current. If two are current, show both, or
pick the last in replay order and say so. Saving a correction names every
current one, so "save it again" always works. `kibiina keep` does this
(ADR-0042). The protocol never reads payloads (ADR-0004), so this is the app's
job.
