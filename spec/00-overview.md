# 00. Overview

## Words

| Word | Meaning |
|------|---------|
| device | One installed copy of an app on one piece of hardware, with its own signing key |
| circle | A group of devices that share one history and one set of keys. One app's data lives in one circle |
| member | A device that the circle's control log says belongs to it |
| entry | One signed, sealed record written by one device |
| log | The gap-free chain of one device's entries inside one circle |
| control log | The entries that change membership and keys, merged from all admins |
| epoch | A numbered generation of the circle's encryption key. Changes when a member is removed |
| replica | Any place that holds a full copy: a device, a laptop, a folder |
| blind store | A place that keeps named bytes and cannot read them |
| segment | An immutable run of one device's entries, stored under a name |
| bundle | A file holding segments, for sending by chat, email or cable |
| checkpoint | A signed summary of the heads of every log at a moment |
| recovery words | A phrase that can rebuild access to a circle on a blank device |

## Goals

1. A group of devices keeps one history that survives the loss of any one device.
2. Nobody outside the circle can read it, including whoever hosts the app or stores the backups.
3. Every device works fully offline and catches up whenever any road opens.
4. No server is required, and none is trusted. Servers are optional conveniences.
5. A person who is not technical can join, contribute and see it working.
6. It is small enough for one person to understand and for an outsider to review.

## Non-goals

- Not a blockchain. No tokens, no mining, no global ordering, no consensus.
- Not a database. Apps build their own tables from the log.
- Not a product. No accounts, no billing, no hosted service run by us.
- Not anonymity software. A network observer can still see that two devices talk.
- Not protection against a member who already holds the key and copies data out.
- Not a way to delete data from devices that never sync again.

## Invariants

A replica that breaks one of these has a bug.

1. **I1** Entries are immutable. One entry is signed by exactly one device.
2. **I2** Each device's log in a circle is a gap-free chain starting at seq 1. Each entry names the id of the one before it.
3. **I3** Merging is set union. Two replicas holding the same entries hold the same state, whatever order they arrived in.
4. **I4** A replica never stores an entry it could not verify: signature, id, chain, membership at the time, and circle binding.
5. **I5** Payloads are readable only with a key held by members. What a store or relay can see is limited to the list in `docs/THREAT_MODEL.md`.
6. **I6** No operation needs a particular server to be online.
7. **I7** Corrections are new entries. Nothing is edited or removed in place.

## How the pieces fit

```
app (static code)  ->  kibiina-core (rules)  ->  store (local copy)
                                |
                          sync (any road)  ->  blind stores, peers, files
                                |
                         recovery (words, restore test, health)
```

The app is replaceable and holds no data. The core is the same code on a
laptop, in a browser and in a phone. The roads are plugins.
