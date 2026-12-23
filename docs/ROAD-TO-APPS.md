# The road to apps: from lab devices to a stranger's own phone

> **Superseded in part, 2026-12-23.** The maintainer chose to build our own app
> for Android, Windows and macOS (ADR-0050, [`app/PLAN.md`](app/PLAN.md)). The
> advice below against a desktop app and for a web page first no longer holds.
> The measurements, the road problem (section 4) and the iPad advice still do:
> the app does not reach iOS, so the browser build stays.

Written 2026-12-06 against `main` at commit 4cf02ce. Nothing here was run on a
real device. Facts from outside the repository carry the date they were read
and where, in "Sources" at the end. Phone and store rules move, so check them
again before you build on them. Where this page disagrees with an accepted ADR,
the ADR wins until a new ADR says otherwise.

The question that started it: people will join circles from their own laptops
and phones, and we cannot plug a development machine into each one. Do we need
our own PC, Mac and mobile application?

## Short answer

1. **Not three apps. One engine, and the thinnest possible way to put it on a
   device.** The thing a person installs is the farm ledger or the gate book,
   never "Kibiina". So what we owe the apps is a recipe and a road, not a
   branded client for each operating system.
2. **The first road is a web page from a link** (a PWA). It needs no machine of
   ours at the person's end, it costs about one megabyte of data, and it is the
   only road that reaches an iPad, an Android phone and a Windows laptop with
   one build. The browser build passes eighteen scenarios in desktop Chromium
   today. It has run on no phone.
3. **The real blocker is not the app format, it is the road between devices.**
   A browser cannot reach the hub (G-083, G-146) and a page served over https
   cannot call a plain http address on the Wi-Fi. Today two browsers cannot
   converge unless we run a store that is reachable over https. That is the
   first thing to fix (G-260).
4. **A native Android shell may be worth building, but only if one of four named
   triggers fires** (section 5). The best reason is a collection point with a
   Wi-Fi router and an old laptop but no internet: only a native app can speak
   the encrypted hub road there. Do not build it before the A32 run and a
   pilot site visit say so.
5. **Do not build a desktop app or an iOS app for end users.** A laptop has a
   browser. The one desktop job a browser cannot do is the always-on keeper
   (the hub), and that is a command today. Make it easier for a shopkeeper
   later, if the pilot shows it is the problem (G-269).
6. **Nobody has run any of this on a real device yet.** Lab run 1 (M4 Mac, Intel
   Mac, Galaxy A32) is the first time. Until it is done, every row in section 1
   marked "not run" is a guess with good tests behind it.

## The two questions

**What problem does this solve for a person with little money and a poor
connection?** Today the only people who can join a circle are people who can
open a terminal, or who sit next to the one maintainer whose laptop is plugged
in. A record keeper at a milk collection point, a farm manager with an iPad or a
relative with a cheap Android phone cannot. The layer is useless to them until
they can get on, alone, in a few minutes, over a link, with little data.

**How much value, at what scale?** Be honest about the ladder. The pilot farm is
perhaps five to ten devices. One collection point is one keeper and a few
phones, and a 900-member cooperative (the Emata pilot in `PILOT-UGANDA.md`) is
still one to five phones that write, because most members hold feature phones
(G-211). The value of a way to join is zero until there is an app to join *for*:
the gate book has no owner yet (Q34). The scale case is real over years (every
estate app, every group that wants records it owns), but it is paid for one
pilot at a time. So the plan below buys the smallest thing that lets the pilot
happen, and writes down what would make us build more.

## 1. Where we stand

"CI" means the cloud build: Linux x86_64 and desktop Chromium, which is the only
place anything has run. A row marked "not run" has no measurement from a real
phone, Mac or Windows machine.

| Layer | Piece | State | Evidence | What is missing |
|-------|-------|-------|----------|-----------------|
| Engine | Log, seven ingest checks, membership by seq, replay, state hash | Built, tested | CI, conformance vectors and a second reader in Python, 26 fuzz targets, red-team fixes merged (G-134 and others) | Nothing known. Not run on ARM hardware |
| Engine | Crypto: suite 2 (X-Wing hybrid wrap), ML-DSA-65 checkpoints | Built, tested | CI, ADR-0019 | A person has not read the libcrux audit reports (G-070). ML-DSA is native only (G-073) |
| Recovery | Eight words, Argon2id 64 MiB, restore test | Built, tested | 0.11 s on the build machine | Not timed on any phone (G-036). Words are English only (G-210) |
| Storage | SQLite (native), IndexedDB (browser), trusted snapshot | Built, tested | 20,000 records open in 1.13 s native, 0.14 s with the note, 2.3 s in Chromium, 8.1 s with the CPU slowed 4x | No real phone. 100,000 entries would pass the one-minute stop number on a slow phone (G-037) |
| Road | Shared folder, `.circle` file, reference HTTP store | Built, tested | CI | The reference store is a Node script we would have to host (`docs/HOSTING.md`) |
| Road | The hub, with the encrypted road and a key per device | Built, tested on one machine | ADR-0021, ADR-0023, `kibiina-net` | Not run on a phone or for 14 days (G-081). Browsers cannot use it (G-083, G-146) |
| Road | A store a farm can actually use from a browser | **Missing** | Q3 is still open. No bucket, Drive or WebDAV adapter exists | G-260 |
| Client | The `kibiina` command (hub, link, keep, app) | Built | Four release targets in `release.yml`; x86_64 Linux runs in CI | No tag exists, so no release file. Never run on a Mac, an ARM Linux box or Android. Windows: no build (G-261). Source build on a phone untimed (G-122) |
| Client | The browser build: WebAssembly, TypeScript library, ledger testbed | Built, 18 scenarios pass | `./scripts/web-test.sh`, required check in CI | Safari, iPad, Chrome on Android, Samsung Internet, storage eviction (G-005, G-043, G-125). The testbed has no screen for `.circle` files (G-264) |
| Client | Keys on the device | Command: files with mode 0600. Browser: IndexedDB, locked with a key that cannot be exported (ADR-0046) | `packages/kibiina-web/src/vault.ts` says what that is worth | Any script on the page's origin can still use them (G-262) |
| Delivery | Signed releases for the command | Built, waiting | ADR-0025 proposed. `install.sh` refuses unsigned files | The key ceremony and Calvin's yes. Until then a tag is refused, on purpose |
| Delivery | The browser bundle's own update check | Built, warns only | ADR-0015, G-038 | Cannot veto a bad update. No release key (G-069). No host chosen |
| Delivery | Signed apps in a circle (`kibiina app`) | Built, tested on one machine | ADR-0033 to 0035 accepted as direction, 17 tests, a Chromium check | Not run on a phone (G-237, G-242). Needs the command, so Termux (G-232) |
| Pilot | An app to join | **Missing** | Q34: nobody owns the gate book | Not an infrastructure gap, but it caps the value of everything above |

**What this adds up to.** The protocol and the engine are far ahead of the
devices. The honest distance from a stranger's phone is: no real-device run,
no browser-reachable store, no hosted bundle, no release tag, and no app. All
five are decisions or runs, not research.

## 2. What joining on your own device needs

Five jobs. Any client option has to do all of them.

| Job | Who does it today |
|-----|-------------------|
| 1. Put the engine on the device | The command (a release file or a source build) or the browser (the page's own WebAssembly, about 235 KB gzipped at the last measurement) |
| 2. Keep the device's secrets | Files for the command, IndexedDB for the browser |
| 3. Put the app on the device | By hand today. `kibiina app` for the command, a static host for the browser |
| 4. Reach the other devices | Folder, hub or reference store. Only the command reaches the hub |
| 5. Update the engine and the app safely | Command: `kibiina app` and the installer. Browser: a worker cache and a warning |

Jobs 1 and 3 are what a "native app" would fix. Job 4 is what actually stops a
stranger today, and no app format fixes it by itself.

## 3. The options for end-user clients

### 3.1 Comparison

Costs and rules read 2026-12-06 unless marked "from memory". Sizes marked
"estimate" were not built or measured here.

| | PWA from a link | Desktop shell (Tauri or similar) | Android package (APK or Play) | iOS | Command only |
|--|-----------------|----------------------------------|-------------------------------|-----|--------------|
| **Install friction** | Open a link, tap Install or Add to Home Screen. No store, no account, no cable | Download an installer, get past the operating system's warning about an unknown developer, install | Sideload: allow unknown sources, then install (many relatives will not). Play: search and tap, but a developer account and a review stand behind it | App Store: search and tap, behind a yearly developer fee and a review. No sideload. A browser page is the alternative | Open a terminal, install, paste commands. Never for a farm family |
| **First download** | About 0.7 to 0.9 MB, so about UGX 5 of data at UGX 5 a megabyte (arithmetic, not measured on a phone) | Shell and engine, estimate 5 to 15 MB | Estimate 5 to 15 MB with the native engine inside. A thin web shell is smaller | Same as Android, plus the iOS shell | 4.4 MB command (measured, x86_64), plus Termux on Android |
| **Offline** | Works after the first load, through a worker. Eviction on a nearly full phone or on iOS is unmeasured (G-005, G-121) | Full. Own storage, not subject to browser eviction | Full | Full as an app. As a page, best effort storage unless the page asks to persist | Full |
| **Reach a LAN hub with no internet** | **No.** https pages cannot call http addresses on the Wi-Fi, and fetch has no Noise (G-083) | Yes. The shell embeds the Rust node, so it speaks the encrypted road | Yes, same | Possible, with a native shell. Unbuilt | Yes |
| **Store policy and cost** | None. Hosting is the only cost (G-069, `HOSTING.md`) | None on Linux. macOS: users hit Gatekeeper unless we pay for an Apple developer account (from memory: 99 dollars a year) and notarize. Windows: SmartScreen warns unless we pay for a signing certificate | Play: 25 dollars once (read on the developer console page). Sideload: see the verification rule below | Apple developer account, from memory 99 dollars a year. Review rules for apps that load downloaded web apps (G-266) | None |
| **Update path** | A new bundle on the host. The page checks a signed manifest but **cannot veto** (G-038) | Shell updated by an updater, apps by `kibiina app` (signed, both signatures, rollback). Needs the shell built once | Play updates itself. Sideload needs a person to fetch the file again. Apps inside by `kibiina app` | Store updates. Same split | `kibiina app` and the installer. Works today |
| **Key storage** | IndexedDB, locked with a non-extractable key (ADR-0046). Real gain against a look at the storage, none against a script on the origin (G-262) | Operating system key store can wrap the secret file. Real gain against a copied disk, little against malware | Android Keystore can wrap the secret file. Real gain against a copied disk, little against a rooted phone | Keychain can wrap it. Same | File with mode 0600 |
| **Post-quantum** | The wrap (ML-KEM-768 inside X-Wing) runs: +106 KB of WebAssembly, 1,217 byte public key. **ML-DSA is not in the browser build** (G-073): a web user checks Ed25519 only on checkpoints and releases | Full suite. ML-DSA signs in about 3 ms and verifies in about 1 ms on a server core (not a phone) | Full suite | Full suite | Full suite |

### 3.2 Reading the table, critically

**The PWA wins on friction and reach and loses on three things that matter to
us.** It cannot reach the hub off a loopback address, it holds secrets in the
clear on an origin that must be ours alone, and it cannot give the
post-quantum half of the update check. Each one has a cheaper fix than a shell
(section 4), except the update veto.

**The update veto is the argument for a shell, and it is a real one.** The whole
delivery layer (ADR-0033 to 0035: two signatures, a pinned publisher, no going
back, rollback) can run only where our code runs the check. A browser can
still activate a waiting worker that a hostile host served (G-038). If the app
that holds a farm's records must be protected from a bad update, only a shell
can say no. For one pilot farm on a host we control, that risk is small. For
many farms and many apps it is the reason to build one.

**A shell is a player, an app is a cartridge.** If we build one, build it once,
small, with no app inside it. It holds the engine, the keys, the hub road and
`kibiina app`, and shows a signed web bundle through a local address it
serves itself (no port that Android can kill, which removes G-242). The
shell changes rarely and is signed by the operating system's rules. The apps
change often and are signed by our publisher key. This is the only design in
which the delivery layer reaches a phone that is not running Termux.

**Termux is a lab road, not a user road.** It is where the command runs on
Android, and the A32 run needs it (`ANDROID.md`). It cannot be what a relative
installs. It also carries a policy risk in 2027 (next).

**Android's developer verification will touch any APK we hand out.** Google's
rule, as read on 2026-12-06: from 30 September 2026, apps on certified Android
phones must come from a registered developer, starting in Indonesia,
Singapore and Thailand, with Google saying it will go global in 2027. Uganda is
not named. A free limited account allows up to 50 devices with no ID, a full
account is 25 dollars, adb installs stay allowed, and an "advanced flow"
lets a power user install from an unverified developer. Termux was not
mentioned. Meaning for us: a signed APK sent by chat will need a registered
developer by 2027, the free account covers a pilot but not a scale, and a
PWA is not affected. This favours the PWA first (G-265).

**iOS decides nothing on scale and decides the pilot farm.** Android is about
93 percent of mobiles in Uganda and iOS about 7 percent (StatCounter, September
2026). But the pilot farm's first device is an iPad (`NEXT.md`, G-043). So a
page that works in Safari is required whatever else we do, and an iOS app is
not. On Safari the page should be added to the Home Screen and ask to keep its
storage: WebKit's own post says storage is best effort and evictable by
default, a Home Screen web app has the same quota as the browser, and a request
to persist is granted by heuristics that include being a Home Screen web app.
That is the S41 test on the farm iPad (G-005), and it comes first.

**Windows PCs have no road at all but the browser.** `INSTALL.md` says WSL2 or a
source build and "not tested" (G-261). That is fine for a record keeper whose
laptop has Chrome. It is not fine for a keeper who has to run the hub on the
shop's old Windows machine. See G-269.

## 4. The road problem

An app that joins and cannot reach anyone is a notebook. This is the section
that matters most, and it is not an app question.

**Why a browser cannot reach what we built.**

1. The hub refuses any request with an `Origin` and does not answer CORS
   (G-083).
2. The hub's encrypted road is a Noise channel on a raw connection. A browser has
   no raw sockets and `fetch` has no Noise (G-146).
3. An https page cannot call `http://192.168.x.x`. That is mixed content. Only
   `localhost` and `127.0.0.1` are exempt. (From the rules of current browsers,
   not tried here. Check on the A32 before relying on it.)
4. A page served by the hub on the Wi-Fi is not a secure context, so it gets no
   worker, no Web Locks and no crypto (G-120).

So a browser needs a store with a name, a certificate and CORS. Options:

| Option | What it is | Good | Bad | Needs |
|--------|-----------|------|-----|-------|
| **A. A bucket adapter** (an object store that speaks the three calls: list, get, put if absent) | A small adapter in `kibiina-web` for an S3-compatible bucket. The bucket sees only ciphertext | Always on, no home laptop to keep alive (Q19), small cost, replaceable by a folder. Phones sync whenever they have a bundle | A rented service in the path. A stolen phone holds a write token (the bucket can be filled or deleted from, not read). Put-if-absent must be checked for each provider, because Drive failed it (G-011) | Q3 decided. A provider check. Object versioning on |
| **B. The hub behind a tunnel with https** | `kibiina hub` plus a tunnel that gives it a name and certificate (ADR-0023 "Revisit") | Reuses the hub. The keeper's laptop is the store | Needs internet at the hub and a rented tunnel. The laptop must stay on. A browser still cannot speak Noise, so the plain road is back, with a token | A tunnel choice. CORS on the hub. G-083 closed |
| **C. A native shell talks Noise to the LAN hub** | The Android shell (or a desktop shell) embeds the node | The only road with no internet at all: a router, an old laptop, phones | We build and sign a shell. Store policy applies | A trigger from section 5 |
| **D. A certificate trick for LAN names** | A name like `192-168-1-5.<id>.example.com` resolving to the LAN address, with a real certificate (the idea behind some media servers) | Browsers treat it as https on the Wi-Fi, no shell | Needs a public domain and a certificate broker someone runs. Many home routers block DNS answers that point to private addresses. Renewal needs internet now and then. Speculative | A spike before any decision |
| **E. A file in a chat** | Export the `.circle` file, send it in WhatsApp, import it | Needs nothing at all. It is how files already move | Manual. A year of history is about 4.7 MB. No live sync | A screen for it in the testbed (G-264). The library already has `exportBundle` and `importBundle` |

**Recommendation.** For the browser: **E now** (it proves the road with no
server, and it is also the recovery path for a place with no signal), **A for
the pilot** (it is the one option that works for a keeper whose phone has a
data bundle and whose shop has no always-on machine), **B as the optional
mirror** for a keeper who has a laptop. **C only on a trigger**, and **D is a
one-week spike at most**, not a plan. This is the Q3 decision with the browser
in mind, and it should be written as an ADR once Calvin chooses (ADR-0036 is
reserved for it and is not written).

One more test for each option: does it still work when the phone has no data
bundle for a week? Option A and B wait politely and send later. That is what
the library already does (a failed send is kept and retried).

## 5. A recommended sequence

Each step has an exit test. A step is done when its test passes on a real
device. Steps 1 to 3 need no new protocol work.

### Step 0: finish Lab run 1 (this week, Calvin)

`LAB-RUN-1.md` as written. It is the first time any of this runs on a Mac or an
A32. It settles whether the command runs on those machines, the Argon2 cost,
the open time, and the heat and battery of a phone doing it (G-036, G-037,
G-068). Its results change this page: if the A32 cannot even open 20,000
records in a minute, shells are not the problem.

### Step 1 (the smallest step): "Run 2, link only"

The aim: a person joins a circle from a phone and a Mac with **nothing plugged
in and nothing installed but the browser**. It uses what exists.

What Calvin does (and what must be decided first, because hand deploys are his
(`CLAUDE.md` rule 10)):

1. Pick a host for the browser bundle. Give it **its own origin**, not a shared
   one (G-262: pages for different repositories under one user name on a
   shared host share an origin, so a script from one could read the other's
   IndexedDB). Vercel's free plan is for personal and non-commercial use
   (`HOSTING.md`), which is fine for a lab and wrong for the farm. For the lab
   only: a throwaway circle with throwaway words.
2. On the Mac, open the link in Chrome and Safari. Create a circle, write down
   the words.
3. On the A32, open the same link in Chrome, **then** Install. Write down: bytes
   downloaded, seconds to first screen, seconds for the recovery key, whether
   `navigator.storage.persisted()` is true, whether it opens in airplane mode
   after the first load.
4. Join: the A32 makes the request, sends the text to the Mac by chat; the Mac
   invites; the invite goes back. In suite 2 the request is about 2,400
   characters, so it must travel as a pasted message or file, never typed
   (G-072).
5. Sync, two ways:
   - **E:** export a `.circle` file from the Mac, send it by chat, import it on
     the A32, write a record on the A32, send the file back. Needs the small
     screen in the testbed (G-264).
   - **Reference store:** run `tools/blind-server.mjs` on the Mac behind a
     tunnel with a token (`HOSTING.md`). It needs the Mac awake and internet.
     Same exit test.

The kit for this step is built and written up in `LAB-RUN-2.md`: one laptop
command (`scripts/lab/web-host.sh`), a tunnel, the copy and send buttons, the
file screen (G-264) and a filmable script. It closes G-273 and G-274 in code.
Nothing in it has run on the A32 yet (G-278).

Exit test: a record written on the A32 with the radio off reaches the Mac; the
Mac is closed; the A32 still opens and shows the record; the Mac restores from
the eight words in a fresh browser profile and the state hashes are equal
(`restore-test`). Record the bytes sent, the minutes taken, and every place a
person had to stop and ask.

This also gives Safari's first run, on the Mac, which is not the iPad but is
better than none (G-043). The iPad follows.

Cost: half a day of Calvin's time plus half a day to add the bundle screen. No
store account. No protocol change.

### Step 2: the iPad and the browser-reachable store (before the farm)

1. The iPad run of `apps/hosting-probe` and the ledger scenarios, with camera
   photos (G-005, G-043, G-046). This was already first on `NEXT.md`.
2. Decide Q3 with the browser in mind. Build the adapter for the choice
   (option A of section 4 by default), with the put-if-absent check at the
   start (G-012). Write ADR-0036.
3. Dedicated origin for the app, release key for the bundle (G-069).

Exit test: the pilot farm's iPad and a relative's phone converge through the
chosen store for 14 days, with the canary of `HOSTING.md`.

### Step 3: shell triggers (decide at the end of the first pilot month, not before)

Build an Android shell only if **one** of these is true, written down with
evidence:

| Trigger | Evidence that fires it |
|---------|------------------------|
| T1. The pilot site has a router and a hub machine but no usable internet | A visit, Q15 to Q17 answered. Data too costly or no signal in the shed |
| T2. The page loses data | A phone or the iPad evicts storage within the 14 days, or `persist()` is refused (G-005, G-121) |
| T3. Updates must be vetoed | A second farm or second app exists, so one bad bundle from a host would hit more than one place (G-038, G-239) |
| T4. The keeper needs the phone to sync with the app closed | A real complaint that records wait too long. Browsers cannot promise background sync |

If none fires by pilot week four, **never build the shell**. If T1 fires alone,
the shell can be tiny: the Rust node, the hub road, a WebView, nothing else.

When it is built: one Android shell first. Try the web-view-plus-Rust-node
pattern (Tauri 2 lists Android and iOS targets, from a search listing, not
read in depth) against a plain Kotlin shell with the node as a library
(`kibiina-kotlin` is already in the plan, Q14) and pick by APK size and
battery on the A32. Distribution: a signed file by chat, with a free limited
developer account if Google's rule reaches Uganda (G-265); Play after the pilot.
iOS and desktop shells are not on this path.

### Where the signed app delivery layer fits

| World | What carries the app | What guards it |
|-------|----------------------|----------------|
| The pilot as planned: a page from a host we control | The static host. ADR-0035 already says this is enough for one pilot farm | A signed manifest checked in the page, warn only |
| Lab and Termux | `kibiina app` | Everything in ADR-0033 |
| A shell, if triggered | `kibiina app` inside the shell, served by the shell, no loopback port | Everything in ADR-0033, with a veto |

So **the delivery layer is the right answer for the world after the pilot and
unused in the world of the pilot**. Do not spend more on G-230 to G-249 until a
trigger fires, except the two that block the first use: who holds the publisher
key (decided: Calvin, offline, with a copy) and the pin by a road that is not
the release (G-230). The project's goal of a new, decentralised way to host,
version and ship apps is real and already has its first brick. What it lacks is
a place to land, and that place is the shell or the Termux user. It is honest to
say the second one is not a market.

### What could be killed

| Cut | Why | Cost of cutting |
|-----|-----|-----------------|
| Termux as a road for ordinary users | A lab tool. It sits in a 2027 policy risk and needs a terminal | Keep the guide, call it a lab road |
| `kibiina app serve` on a loopback port as a user feature | Needs a process Android may stop (G-242). A shell serves it better | Keep it for the lab |
| Any desktop app for end users | A laptop has a browser. The keeper is the one exception and has a command | None now |
| An iOS app | About 7 percent of mobiles in Uganda, a yearly fee, review rules, and the PWA must work in Safari anyway | None now |
| A Windows installer | WSL2 or the browser covers a record keeper. Revisit at G-269 | None now |
| The hub's `--plain` road as a product | It exists for the browser on loopback and for tests | Keep, never advertise |
| BRIEF-04 phases C, E and F (code app, factory, hardware) | No consumer pulls them. They do not move a stranger onto a phone | They were never approved. Keep them parked |
| More delivery-layer polish (G-241 to G-249) | No landing place yet | Wait for T3 |

## 6. Product manager view

**Who the user is.** Three kinds, and the plan serves them in this order.

1. **The maintainers and the pilot farm's owner and manager.** Laptops, an iPad,
   good phones. They can follow a guide. They decide whether the layer
   survives. Served by the PWA and the command today.
2. **The record keeper.** One person at a milk collection point, a savings
   group's secretary, a farm's records clerk. A cheap Android phone in the
   A32 class or lower, a prepaid bundle (UGX 5,000 for 1 to 1.5 GB without
   expiry, May 2026), an unreliable charger. The whole value of the layer is
   in this person's hands, and about one person in a group is trained (the
   savings-group pilot found training stopped at two per group).
3. **Everyone else** (a farmer, a group member). Mostly a feature phone: 56
   percent of devices on Ugandan networks are feature phones and 34 percent
   smart (UCC, Q3 2025, via PC Tech Magazine), and 17 percent of rural adults
   have internet access (FinScope 2023). They will not run Kibiina. They get a
   slip, a sheet or an SMS from the keeper's app (Q38, G-211). Nothing in this
   page changes that, and any claim that "everyone" is on the circle is false.

**The problem.** A person with a cheap phone cannot join without help, and we
cannot give that help to each one. A joining route that needs a maintainer is a
pilot, not infrastructure.

**The value, plainly.** Per device, the layer replaces a hosted per-user app
that the bookkeeping pilot priced at about five dollars a user a month
(`PRODUCT.md`). At five devices, that is the saving, plus records that survive a
lost phone and a restore from eight words. That is a small number in money and a
large one in trust: the Ensibuuko pilot found groups liked that "no-one can
manipulate the records" and a lost phone is not lost records. The saving only
exists if the app does too (Q34).

**What the constraints mean for the choice of client.**

| Constraint | What it forces |
|------------|----------------|
| Data cost: a megabyte is about UGX 5 | First load under a megabyte (the page, with its 640 KB WebAssembly, is close to that). An update that moves 27 bytes, not 153 KB, when one file changes (ADR-0034). A native shell of 5 to 15 MB is a real price for a keeper on a bundle, paid once and again at each shell update, so shell updates must be rare |
| Phones with 1 to 2 GB of memory, Android Go, or 32-bit userland (G-122) | The floor of the A32 may be too high. The recovery key takes 64 MiB, the page's WebAssembly more. Test on one phone below the A32 (G-267) |
| Phones nearly full, storage cleared by the system | Ask the browser to keep storage, and say in plain words when a record has not yet left the phone (the library already counts unsent items, ADR-0022) |
| Samsung Internet is the default browser of many Samsung phones | Test it (G-125). If it fails, the "open this in Chrome" step is a support cost |
| One keeper, one phone | The eight words are the whole backup. English only today (G-210). Luganda or a picture card first, before any shell |
| No app, no pilot | A client with nothing to join installs nothing. Q34 is the real critical path |

**Pushback, so it is on the record.**

- "Our own PC, Mac and mobile application" is three builds, three signing
  accounts and three update roads for an audience that is, this quarter, about a
  dozen people. That does not meet the bar in `CLAUDE.md`. The same effort spent
  on one app that has an owner would move the pilot further.
- The word "app" hides the actual gap. Ask who the person is and what is in their
  hand: a link, a card with eight words, a phone. We build that.
- The PQ work is ahead of the devices. That is the right order for the
  protocol, because format changes after launch are expensive, but it means the
  first stranger will meet ML-KEM only as 106 KB more to download and a
  longer request code. Make the join steps shorter before making the crypto
  stronger. A 2,400 character request code on a cheap phone is a bigger risk
  to the pilot than a quantum computer.
- The strongest security feature of this layer (a veto on a bad update) works
  only outside the browser, and the strongest convenience (no install) works
  only inside it. Both are true. The plan above takes convenience first and
  writes down when to take the veto.

## 7. Decisions for Calvin

| # | Decision | Recommended |
|---|----------|-------------|
| 1 | Where the browser bundle is hosted, on its own origin | Any static host that lets us set headers, one origin per app. A lab origin first (Step 1) |
| 2 | Q3, the first store, with the browser in mind | A bucket adapter (option A), after a put-if-absent check on the provider |
| 3 | The key ceremony for ADR-0025, so a tag can exist | Yes, then Road B of `LAB-RUN-1.md` can be tried |
| 4 | Whether to write ADR-0036 now | No. Write it when 1 and 2 are answered |
| 5 | The four shell triggers | Accept them as the rule, and review at the end of pilot month one |
| 6 | Parking BRIEF-04 phases C, E and F and the delivery polish (section 5, "What could be killed") | Park |

## Gaps found writing this page

Added to `docs/GAPS.md` as G-260 to G-269.

## Sources

Read 2026-12-06. Check before quoting.

- Android developer verification: Google's page "Understanding Android developer verification" (support.google.com, answer 16561738). Dates, countries, the free limited account, the 25 dollar account, adb and the advanced flow are from it. Uganda and Termux are not mentioned there.
- WebKit, "Updates to Storage Policy" (webkit.org): best effort storage, the same quota for a Home Screen web app, persist() granted by heuristics.
- StatCounter, mobile operating system share in Uganda, September 2026: Android 93.09 percent, iOS 6.86 percent.
- `docs/PILOT-UGANDA.md` section 2 for FinScope 2023, the UCC figures, data prices and the Emata and Ensibuuko findings.
- Tauri 2 mobile targets: a search listing only. Not read in depth.
- From memory, not checked: the Apple developer fee, Google Play's testing rules for new personal accounts, notarization and SmartScreen behaviour.
