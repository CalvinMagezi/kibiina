# The estate

What this layer is for, and what it must not be used for. Written from what is
known today. Everything marked **assumed** is a guess to be corrected.

## What we know

- The estate is a large rural property where the maintainers will build and run a set of connected systems over many years.
- The team builds the apps. Nobody outside the team uses this layer directly.
- Connectivity will be uneven. Staff will not all be technical.
- The first real consumer is the pilot dairy farm, because it exists today, is small, and has records to rescue (`docs/CONSUMERS.md`).
- The bookkeeping app, a coffee business and a personal assistant app follow.

## What we assume (correct these)

- **Assumed:** the estate is built in stages, so the first systems are small and the data layer grows with them. Nothing here should need the whole estate to exist.
- **Assumed:** each system (a farm, water, power, housing, a clinic, a school) is a separate app with its own circle. A person on staff may belong to several circles on one phone.
- **Assumed:** a few buildings or areas will have an always-on hub (an ordinary small computer on mains power) that other devices sync with over the local network.
- **Assumed:** residents arrive later. Resident data raises legal duties (Q8) and needs local advice before it goes in. Staff and farm records come first.
- **Not known:** whether the pilot farm sits on the estate. It stays first either way, because it is real. Say if the estate changes that order.

## Data classes

Each class has one home. Putting data in the wrong place is the most likely way
to make this layer slow or fragile.

| Class | Examples | Rate | Where it lives |
|-------|----------|------|----------------|
| Records | milk yield, herd events, ledger lines, work orders, who did what | a few to thousands a day | the circle log |
| Facts from machines | a pump started, a tank low alarm, a meter reading each hour | up to about 5,000 a day per hub | the circle log |
| Raw telemetry | per-minute or faster sensor readings, power quality, camera motion | high | a hub-local store with a retention window. Only summaries enter the log (ADR-0008) |
| Photos and scans | animal photos, receipts, the old record books | bursts | the blob store, with a byte budget per device (spec 07) |
| Documents and maps | surveys, titles, drawings, GIS layers | few, large, mostly fixed | the blob store, with a manifest entry in the log |
| Secrets | keys, recovery words | tiny | never in a circle as plain data. Spec 01 and 06 |

## One hard rule: control never waits for sync

Anything that moves a valve, starts a pump, opens a gate or switches power
runs on the local hub or device, decides locally and fails safe when the
network is gone. The circle records what happened. It is never in the path of
the action. A sync problem must never be able to stop water or leave a gate
open.

## Shape on the ground

```
site cluster A                      site cluster B
  hub (always on) -- Wi-Fi/LAN        hub (always on)
  staff phones                        staff phones
        \                                  /
         \--- ciphertext copies of each other's circles ---/
                         |
              a store on a server we already run
              and a disk kept somewhere else
```

- Within a cluster, devices sync with the hub over the local network with no internet.
- Between clusters, and to the offsite store, whenever a road exists: internet, a USB disk carried by hand, a file sent through a chat.
- Each hub is a blind store for other clusters (ADR-0010). The estate backs itself up.
- Circles stay separate. The farm circle holds farm records. A cross-system view is an app reading two circles on a device that belongs to both. It is not a shared database.

## What this means for the build

1. The farm pilot stays the first test. If it works there with a farm manager on an iPad, the rest is mostly more of the same.
2. The hub role (an always-on device that keeps a copy and keeps a shared folder fresh) is `kibiina sync --every <seconds>` today, so the old laptop can play it (`docs/LAB.md`). A hub that serves other devices over the network by itself is not built (G-058).
3. A Kotlin shell with LAN sync, background sync and file sharing is likely for the estate, since a web page cannot easily reach a plain local network address. The PWA stays for the lowest friction first contact. Decide after the Lab 0 results.
4. A named internal security review happens before the first resident record goes in.

## Facts we need from the estate (Q22 to Q25)

| # | Question | Default if unanswered |
|---|----------|-----------------------|
| Q22 | Which system on the estate is built first after the pilot farm, and when | none; plan only for the pilot farm, the bookkeeping app, coffee and the assistant app |
| Q23 | Where will the first always-on hub be (a building with mains power and Wi-Fi) | the old laptop at home stands in |
| Q24 | Roughly how many sensors, and how often does each report, in the first two systems | one reading an hour per sensor in the log, raw kept at the hub |
| Q25 | How many staff devices in the first year, and are they personal or shared phones | personal phones, a few shared tablets |
