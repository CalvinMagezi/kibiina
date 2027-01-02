# The device lab

How to test with the devices we already own, and find what the design missed.
Buy nothing (ADR-0007). This is the human half of `docs/TEST_PLAN.md`. A build
session reads the results. The person with the devices produces them.

The lab has two stages:

- **Lab 0 runs today.** It needs none of our protocol code. It measures the things the design depends on: what the devices can do, how they behave when left alone, and how data travels between them.
- **Lab 1 runs once the CLI works (M3 onward).** It tests the protocol itself across the same devices.

## Inventory

Fill in one row per device. Use labels, not names of people. Add as many rows
as you have. Spare phones and the oldest laptops are the most useful, because
they are the closest to what staff will hold.

| Label | Hardware, OS and version | Free storage | RAM | Powered how | Always on | Place |
|-------|--------------------------|--------------|-----|-------------|-----------|-------|
| main laptop | | | | battery | no | home |
| old laptop at home | older Intel laptop | | | mains | yes | home |
| spare laptop | | | | | no | |
| android phone 1 | | | | | no | home |
| android phone 2 | | | | | no | home |
| spare phone (oldest) | | | | | no | home |
| farm iPad | | | | | no | farm |
| server we already run | | | | mains | yes | offsite |
| usb disk | | | | none | no | |

Place labels matter. Health counts two copies in one place as one place.

### Roles by what a device can do

| Role | Good candidates | Needs |
|------|-----------------|-------|
| Hub (always on, a store, serves the local network) | old laptop at home | mains power, sleep off, lid closed is fine |
| Keeper (admin with recovery) | main laptop | the recovery card kept away from it |
| Station (writer in the field) | the cheapest phone, the farm iPad | nothing to decide, no words |
| Helper (relative, sends old records) | a relative's own phone | a browser |
| Offsite store | a server we already run, a folder in the Drive already in use | disk space only |
| Sneakernet road | a usb disk | a person walking |

## Lab 0: starts today

### L0-1 Device facts (30 minutes)

Fill in the inventory. For each phone note whether it is Android Go, how much
storage is really free, and the battery state. These numbers set the budgets.

Then install the command on the device (`docs/INSTALL.md`) and run
`kibiina-device-check`. Paste its report block into the results log beside the
row for that device. It measures the numbers G-036 and G-027 wait for, on the
hardware that matters.

### L0-2 The hosting probe on every device (day 0, then days 1, 3, 7, 14)

1. Deploy `apps/hosting-probe` to two hosts (`docs/HOSTING.md`).
2. Open it on every device above and read the report.
3. On the iPad and phones, add it to the home screen and open it from the icon. Tap "Ask for persistent storage" and note the answer.
4. Copy each report into the results log.

The 14 day canary tells us whether the browser keeps its data. That is the one
fact we cannot find out any faster.

### L0-3 Wi-Fi with no internet (an hour)

This tests the idea that a hub and phones can work with no internet at all.

1. Turn on a phone's hotspot, or use the house router with its internet cable unplugged. Join the laptop and two other phones.
2. On the laptop run `python3 -m http.server 8000` in a folder holding a 50 MB test file (`dd if=/dev/urandom of=test.bin bs=1m count=50` on a Mac).
3. From each phone open `http://<laptop address>:8000/test.bin`. Note the time and whether the phone can reach the laptop at all.
4. Try phone to phone too. Some routers and hotspots block devices from seeing each other.

Record: reached or blocked, seconds for 50 MB, which hotspot or router.

Note: this plain address is not a secure context, so the probe will not run
from it. That is expected, and it is why a page on a local address cannot be
the farm app. It is one reason the estate probably wants a Kotlin shell
(`docs/ESTATE.md`).

### L0-4 The always-on candidate (14 days)

Q19 asks how reliable the old laptop at home is. Find out now.

1. Set it to never sleep on mains power. Close the lid if it allows.
2. Run `sh scripts/lab/heartbeat.sh` on it. It writes a line a minute to a file.
3. After 14 days run `sh scripts/lab/heartbeat-report.sh heartbeat.log`. It lists every gap and the uptime.
4. Note power cuts and Wi-Fi drops from memory too, in the results log.

Pass: under 2 percent downtime, and every gap explained.

### L0-5 A phone that stays awake (7 days, two phones)

Many cheap Android phones kill background apps. We need to know what ours do.

1. Install Termux from F-Droid (the Play Store build is out of date). Check free storage first. `ANDROID.md` has the full phone setup (battery settings, wake lock).
2. Run `termux-wake-lock`, then `sh heartbeat.sh` inside Termux. No extra packages are needed. Copy the two scripts over by usb or by sending them as documents.
3. Leave one phone on a charger with the screen off for 7 days. Leave the second on battery.
4. Read the report as in L0-4.

Pass: the phone keeps running for 7 days on a charger. If it dies, record when
and how. This decides whether a phone can ever be a hub, or only a Station.

### L0-6 Roads: does a file arrive unchanged (an hour)

Our protocol sends sealed files by any road. Which roads keep the bytes intact?

1. On the laptop make `road.bin` (1 MB of random bytes) and run `shasum -a 256 road.bin`.
2. Send it as a document, not a photo, to a phone by each road you use: WhatsApp, Telegram, email, Bluetooth, a usb cable.
3. Send it back to the laptop and run the same hash.

Record per road: identical or not, any renaming, any size limit, any warning.
If WhatsApp changes the file, we need a wrapper. If it keeps it, a chat group
is a free road.

### L0-7 The database on the cheapest phone (a small page, to be added to the probe)

Measure SQLite built for the browser: its download size, how long it takes to
insert 100,000 rows, and how long it takes to rebuild a table from a replayed
list. Run it on the oldest phone and the iPad. This feeds ADR-0008.

### L0-8 The spike candidates

Run the spike in ADR-0003 on the main laptop. It now includes Evolu, the
closest existing option. Do it in a folder outside the repo and delete its
build output afterwards. Run `scripts/disk-check.sh` first.

### L0-9 iroh with no internet (two laptops, an hour)

iroh reached 1.0 in June 2026 (`docs/PRIOR_ART.md`). Test its direct mode on
the hotspot from L0-3 with the internet cable out.

1. Run `scripts/disk-check.sh` first. Build the transfer example from the `iroh-blobs` repository on both laptops, outside this repo, and delete the build output after.
2. With no internet, send a 50 MB file from one laptop to the other by key. Note whether the two find each other with no relay, and the speed.
3. Repeat with the internet on, and note whether it uses a relay or a direct path.

Record: found without relay or not, speed, anything that needed the internet.
This decides whether the farm hub can serve the local network with no outside help.

## Lab 1: needs the CLI (M3 onward)

The first run on real devices has its own page with exact commands and a results
file: `docs/LAB-RUN-1.md`.

### Smoke test first (a minute, any device)

`sh scripts/lab/dogfood-smoke.sh` runs two devices, a shared folder, a kept
folder with a 300 KB file, the write-out on the second device and two rounds of
the hub loop, all in a temporary folder. Run it on each device before the
dogfood week. If it fails there, the surprise goes in `docs/GAPS.md` before
anything else.

### Courier journey (a few minutes, one Linux machine)

`sh scripts/lab/courier-smoke.sh <kibiina>` sends a summary and a large file by
a carried folder with no network, then tries the things that go wrong: a half
copy, a cut piece, a duplicate, a stranger, a power cut at many moments, a
removed device, a restore of the files as well as the records, and a hub loop
that must send what another command wrote. `KIBIINA_REFUSE_LINKS=1` runs it
with hard links refused, as on Android. Both need `strace` for the full set.
Open gaps it found: G-861, G-862.

### The hub today

An always-on device runs `kibiina hub --lan --every 60`. It serves its sealed
files to the other devices over Wi-Fi, keeps its own copy of the circle fresh,
and prints one line to paste into `kibiina link` on each device (`docs/HUB.md`). The road is encrypted and each device has its own key: link the owner's device first, then run `kibiina invite` for each new device on an admin device, which tells the hub to let it in.
A failed round is said and the loop goes on. No shared folder is needed. Run it
in a terminal or under the system's own service manager. Without `--lan` it
answers only the device it runs on, which is how a single-device trial goes.

A shared folder still works, and a device may use both (`kibiina sync` does
both). The first real run of the hub on a phone and on a home Wi-Fi, with a
cut link on purpose (switch Wi-Fi off in the middle of a sync, then on), is
experiment L1-1 below. Record the bytes `kibiina sync` says it used, and how
the phone behaves when its screen is off (G-081).

### Dogfood: a notes folder in a circle

What works today (M4). Sync, bundles, join, recovery by words, `status`, `remove`,
and `keep` and `fetch` for a folder of files.

1. On the main laptop: `kibiina init notes --folder <a folder that a sync tool shares> --card card.html`. Print the card, delete `card.html`, and keep the printout somewhere that is not the laptop.
2. On the old laptop: `kibiina request --label "old laptop"`. Paste the code to the main laptop and run `kibiina invite <code> --role writer`. Paste the invite back and run `kibiina join <invite> --folder <the same shared folder>` there.
3. Keep a folder: `kibiina keep <folder>` on one device, `kibiina sync` on both, then `kibiina fetch <other folder>` on the second. Run `keep` before `fetch` on a folder you also edit by hand: `fetch` leaves any file alone that holds changes you did not keep, and says so. `keep --prune` also records files you deleted from that folder. To keep several folders apart in one circle, give each a name: `kibiina keep <folder> --name photos`, then `kibiina fetch <folder> --name photos`. `kibiina versions <path>` lists the older versions and `kibiina bring-back <path> <version> <new file>` writes one out. Hidden names such as `.git` are never kept.
   On both: `kibiina add notes.note "text"` and `kibiina sync`. Edit on each while offline, then sync. `kibiina list` shows the same on both.
4. Carry a file: `kibiina export week1.circle` on one, send it by chat, `kibiina import week1.circle` on the other. It should add nothing new once synced.
5. Note every pause, odd message and surprise in `docs/GAPS.md`. Watch the folder: only hex names, no readable words.
6. Name the places: `kibiina place me home`, `kibiina place <start of the other id> farm`.
7. Once a week: `kibiina status`, `kibiina check-copy` (it reads the shared place back and says whether that place alone can rebuild what this device keeps), and `kibiina restore-test` (type the eight words). Run the weekly checks below for four weeks.

### S53: the recovery card on a cold start (run by someone who was not at setup)

What works today needs a terminal, so the first run is with a person who is
comfortable in one but did not set the circle up. The run with a relative on a
phone waits for the app (M5), and is the one that really counts.

Setup, by the maintainer, a day before:

1. On a spare laptop: `kibiina init farm --folder <shared folder> --card card.html --store-hint "<where the folder is, in words>"`. Print `card.html`, then delete the file. Put 50 records in with `kibiina add`, then `kibiina sync`.
2. Give the person: the printed card, a second laptop with Kibiina installed and no circle, and access to the shared folder. Nothing else. Do not give them this page.

The run:

1. Say only: "That laptop was stolen. Here is the card. Get the farm records onto this one." Start a stopwatch.
2. Do not help. Write down every pause, every question they ask and every wrong turn, with the minute.
3. They pass if `kibiina list` shows the 50 records within 30 minutes, with no help.
4. Afterwards: fix the card, not the person. Every question they asked is a line the card was missing. Record the minutes and the questions in `docs/GAPS.md`.

### Experiments

| # | Experiment | Pass |
|---|------------|------|
| L1-1 | Two devices on Wi-Fi with no internet, one hub (`kibiina hub --lan`, then `kibiina link` on the others). Cut the Wi-Fi mid-sync once | entries cross in under 15 minutes, nothing lost, the cut sync finishes by itself, and the data each `sync` says it used is noted |
| L1-2 | A phone offline for a week, writes, comes back | catches up, no loss, no duplicates |
| L1-3 | Kill test: force-stop or pull the battery during a write, 50 times | no corrupt segment, the next start recovers |
| L1-4 | Remove a device as if it were stolen | it cannot read anything written after removal |
| L1-5 | Cold restore on a wiped laptop with words and a store | equal state hash, done by someone other than the builder in 30 minutes |
| L1-6 | Let a store go stale for 15 days | health turns amber, not green |
| L1-7 | A segment carried by usb disk and by chat | merges the same as the network road |
| L1-8 | Load ceiling: generate entries at rising rates, then replay | find entries per second, replay time and file size on the oldest phone. Sets the telemetry rule in ADR-0008 |
| L1-9 | Switch the hub off for a week mid-test | everything still syncs through the stores |
| L1-10 | Format drill (M8): read segments with a second reader written from the spec | same entries as the main code |

### Weekly checks

| Check | Pass |
|-------|------|
| `kibiina status` on every device | all green or a known reason |
| Write on A, read on B, note minutes | under 15 minutes on Wi-Fi |
| Airplane mode on one device, write, return | catches up with nothing lost |
| `kibiina restore-test` | equal state hash |
| Disk used by the circle on each device | recorded, not growing without cause |
| Hub uptime and reachability | recorded for Q19 |

### Failure drills (monthly)

| Drill | Do | Expect |
|-------|----|--------|
| Lost device | Switch one device off for a week, remove it, join a new one | history intact (S52) |
| Cloned key | Copy a device's app data to another machine and run both | fork reported (S27) |
| Store gone | Delete the store, re-upload from devices | recovers (S34) |
| Wrong word | Restore with one word wrong | fails cleanly (S25) |
| Cold restore | Someone else restores with only the card | done in 30 minutes (S53) |
| Clock | Set one device a year ahead for an hour | flagged, not poisoning (S37) |

### Human scenarios (script)

Use these words, nothing more. Do not help unless they ask, and then write down
what they asked.

1. **Joining.** "Your cousin sent you this link. Open it and follow what it says. I will time it." (S49)
2. **Adding old records.** "Here is an old record book. Add what you can from the first five pages." (S51)
3. **A day offline.** "Use the app as usual until evening. The Wi-Fi is off." Then turn it on and time how long the owner takes to see it. (S50)
4. **Restoring.** "Your phone is lost. Here is the card. Get the farm records onto this new phone." (S53)

Record: time, where they paused, what they asked, what they misread, what made
them smile. The smile is data.

### Browser scenarios on the iPad and the phones (M5)

The browser testbed is `examples/ledger-pwa`. Build it with `./scripts/build-web.sh`
and put `examples/ledger-pwa/dist` on the host you chose. Open it as `<host>/?store=<the store's address>`.
Every scenario below passed in desktop Chromium (`./scripts/web-test.sh`, see the first block of the
results log). **None has been run on Safari or an iPad.** That is G-043 and the M5 gate. Run each by hand:

| Scenario | Do | Pass | Chromium (cloud) | iPad Safari | Android Chrome |
|----------|----|------|------------------|-------------|----------------|
| S40 Killed mid-write | Add three records, swipe the app away in the middle of adding a fourth, open it again | the first three are there, no half record, the next record saves | pass | not run | not run |
| S41 Storage eviction | Install the app and add records. Leave it unopened for 8 days. Do the same without installing | the app notices a loss and says so, and a sync gets it back. Write down which case loses data | needs days | not run | not run |
| S42 Storage nearly full | Fill the device storage, then add a record | a plain message, nothing half saved | pass (simulated) | not run | not run |
| S43 Two windows | Open the app in two windows | only one can save, the other says so, and takes over when the first closes | pass | not run | not run |
| S44 Offline from the first launch | Install, switch on airplane mode, close and open the app | it opens, records save, they send when the signal is back | pass | not run | not run |
| S46 Fifty photos over a flaky link | In the ledger, add fifty pictures of a book with the link failing now and then, then look on another device | the small pictures show at once, the full ones arrive whole, none twice | pass (50 photos, 24 failed sends) | not run | not run |
| S48 Replay time | `kibiina` circle of 20,000 records, open the app | opens in under a minute | 4.2 s, 16.8 s at 4x slower | not run | not run |
| S52 Lost iPad | In the app: People and safety, Take it out. Then sync on the lost device | it reads nothing written after | pass | not run | not run |

## Results log

Newest first. One block per run.

```
Date: 2026-12-02
Who ran it: a cloud build session (no person)
Experiment ids: S40, S42, S43, S44, S48, S52, restore, checkpoint, release signature
Devices and versions: headless Chromium (Playwright build 1243), two browser contexts as two devices, a blind store over HTTP on the same machine
Result: all pass
Time taken: about 70 seconds for the ten scenarios
Surprises (copy to docs/GAPS.md): G-037 (opening 20,000 records takes 4.2 s here, 17 s slowed), G-043 (no Safari)
```

```
Date:
Who ran it:
Experiment ids:
Devices and versions:
Result:
Time taken:
Surprises (copy to docs/GAPS.md):
```
