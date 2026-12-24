# The Kibiina app: build plan

Written 2026-12-23. ADR-0050 records the decision. This page is the work
split: threads, their done-when tests and the gap and ADR numbers they may use.
The screens are in [`SCREENS.md`](SCREENS.md). The engine contract is in
[`ENGINE_CONTRACT.md`](ENGINE_CONTRACT.md). Allowed dependencies are in
[`DEPENDENCIES.md`](DEPENDENCIES.md). Nothing here is built unless a page says
so.

## The decision

Build our own downloadable Kibiina app: Android, Windows, macOS on Apple chips
and on Intel, including old devices. Very light, simple to use, able to run in
the background. Own the infrastructure, use as little third party code as we
can, and let no third party see or carry our data. Size of effort is not a
reason to cut.

**The problem it solves:** today only someone who can use a terminal can join a
circle. **The value:** a record keeper or relative installs one thing, scans one
code, and their records survive a lost phone.

This replaces the advice in [`ROAD-TO-APPS.md`](../ROAD-TO-APPS.md) (web page
first, no desktop app). The browser build stays, because this route does **not**
cover the iPad or iPhone, and the pilot farm's first device is an iPad.

## Choices, each with a default so no thread waits

### 1. Engine: keep Rust

The engine exists (log, crypto, membership, sync, hub, recovery, conformance
vectors, fuzz targets, a second reader). We do not rewrite it in Kotlin. A
rewrite would redo the cryptography integration and would lose what the lab has
proven.

### 2. Android: Kotlin, with the engine as a child process

The Rust command ships inside the APK as `jniLibs/<abi>/libkibiina.so`
(`useLegacyPackaging = true`), and a `specialUse` foreground service starts
`libkibiina.so engine run`. A boot receiver starts the service again. The app
talks to the engine in versioned JSON lines on standard input and output.

- No JNI and no FFI, so `unsafe_code = "forbid"` stays.
- Floor: Android 8 (API 26). Build arm64 and 32-bit arm. Target SDK 35.
- A `dataSync` service is limited to 6 hours a day on Android 15, so do not use
  that type.
- Android 12 and later is known to kill child processes under pressure. This is
  not confirmed from official documents here. The service must notice a dead
  engine and start it again, and a device test must prove it over days.

### 3. Desktop: one small Rust app

| Option | Cost |
|--------|------|
| Kotlin Compose Desktop | Ships a Java runtime in every installer. Heavy in size and memory for a background tool |
| Kotlin/Native | `macosX64` (Intel Mac) is deprecated since Kotlin 2.3.20 |
| SwiftUI plus a Windows app | Small, but two more codebases |
| **Rust app linking the engine (chosen)** | One codebase for Windows and both Macs, one process, no inter-process talk |

The toolkit is picked by a one day spike (T7a): Slint (software renderer, check
its licence against MIT or Apache-2.0), egui, or a page the engine serves to the
system browser. Measure installer size, idle memory, idle CPU and whether it
opens on the oldest machine. Windows 10 and macOS 11 are the floors.

### 4. Background cost

Only the engine plus a tray or menu bar icon (desktop) or the foreground
service (Android) stay alive. The window opens on demand and frees its memory
when closed. Targets are in the table below. The loop must back off: a probe
sync is about 2.7 KB a round, which is about 4 MB a day at one a minute.

### 5. Third parties

No services at all: no Firebase, no push, no Play Services, no analytics, no
crash reporting, no public relays or discovery servers, no fonts from a CDN.
Libraries only from the written allow-list. We never write our own ciphers,
hashes or signatures. Outside our control and worth knowing: Google's developer
verification for sideloaded APKs, Apple notarisation and Windows code signing.
None of them sees data.

### 6. Reaching each other away from home

Kibiina syncs through a store, not a live link. So a `kibiina hub` on any
machine with a public address is enough: it holds only sealed files. No hole
punching and no new relay protocol in version one. The same Wi-Fi, a phone
hotspot and a carried `.circle` file work with no server at all. Phones behind a
mobile carrier's NAT cannot reach each other without that one machine; the app
says so plainly. A live direct road is a later decision, made on measured need.

### 7. One app, then circle apps

Version one manages circles: join, records, files, devices, recovery, keeper.
Signed apps delivered into a circle (ADR-0033 to 0035, `kibiina app`) are shown
inside the shell in a later wave, with the update veto a browser cannot give.

## Shape

```
Android app (Kotlin UI + service)          Desktop app (Rust: window + tray)
        | JSON lines on stdio                        | direct calls
        +------------- kibiina-engine --------------+---- kibiina (command)
                          |
     core, crypto, store, sync, net, node, backup (existing)
                          |
   LAN discovery, QR pairing, hub (at home or public), .circle file, folder
```

## Repository layout

| Path | What | Who builds it |
|------|------|---------------|
| `crates/kibiina-engine` | The contract, the fake engine, later the engine. Root workspace, so it is in the required check | T0, then T2 |
| `apps/android` | Gradle project (Kotlin). No Gradle wrapper jar committed (G-489) | T6, T9 |
| `apps/desktop` | Its own cargo workspace with its own `Cargo.lock`, excluded from the root | T7a, T7, T10 |
| `apps/strings` | All user text, `en.json` and `lg.json` (flat key to text, `{name}` placeholders) | T8 |
| `apps/design` | Neutral tokens and screen specs, icon sources as vectors | T8 |

One repository, so engine and shells change together.

## CI rule

App builds never hold up the `kibiina` command.

- Everything that builds an app lives in `.github/workflows/app.yml` (and the
  release workflow T12 adds). No job of it is a required check, and `check.yml`
  never waits for it.
- `check.yml` has no macOS runner, and never builds `apps/`.
  `scripts/lint-app.py` enforces both, inside `scripts/check.sh`.
- A queued macOS runner must never block shipping the command. In
  `release.yml` the Linux and macOS files are two roads that never wait for each
  other (G-488).

Job names, fixed so that rules and badges can point at them. Each system has its
own queue, so a wait for one kind of runner holds up no other. How to fetch a
build: [`DOWNLOADS.md`](DOWNLOADS.md).

| Job name | Runner | Built by |
|----------|--------|----------|
| `App: Android APK` | Linux | T1. T6 and T9 fill the app |
| `App: Android unit tests` | Linux | T6, with its first test |
| `App: Android emulator` | Linux | T6. Android 8.0: install, kill, restart |
| `App: Android lab signature` | Linux | T6, on `main` only (G-491) |
| `App: desktop tests` | Linux | T7, with its first test |
| `App: desktop dependency list` | Linux | T1 |
| `App: Windows x86_64` | Windows | T1. T7 adds the desktop app |
| `App: macOS universal` | macOS | T1. One runner makes the Apple chip, Intel and universal downloads. T7 adds the desktop app |

A pull request builds only the systems whose files it touches. A change to the
crates alone is built once it reaches `main`.

A Windows test of the core and the command (T3) belongs in `check.yml` as its
own job. T3 says in its pull request whether it is required.

## Targets

Unmeasured. Each is checked on a real device before it is claimed.

| What | Target |
|------|--------|
| Desktop installer | under 15 MB |
| Android APK, per ABI | under 15 MB |
| Idle memory (engine plus icon or service) | under 40 MB |
| Idle CPU | not measurable |
| Battery in the background | under 1 percent an hour |
| Data when nothing changes | under 200 KB a day |
| Oldest systems | Android 8 (API 26), Windows 10, macOS 11 |
| Processors | Android arm64 and armv7, macOS arm64 and x86_64, Windows x86_64 |
| Android page size | 16 KB aligned |

## Threads

Gap files are `docs/gaps/G-NNN.md`. Each thread fetches `main` first and uses
only its range. Gaps start at G-487.

**Wave 0, merges before anything else**

| Thread | Work | Done when | Numbers |
|--------|------|-----------|---------|
| T0 Ground rules and contracts | ADR-0050, `CLAUDE.md`, layout, dependency list, engine contract with fixtures and fake engine, targets, CI job names | `check.sh` is green and every later thread can start from the repository alone | G-487 to 489, ADR-0050 |

**Wave 1, parallel**

| Thread | Work and where to start | Done when | Numbers |
|--------|-------------------------|-----------|---------|
| T1 CI builds | Artifacts for Android (arm64, armv7), macOS (arm64, x86_64, universal), Windows x86_64. 16 KB page alignment on Android. No toolchains on the owner's laptop. `.github/workflows`, `scripts/package.sh`, G-488 | Every merge produces downloadable unsigned builds | G-490 to 499 |
| T2 Engine service | Move logic out of `kibiina-cli` (`main.rs`, `hub.rs`, `setup.rs`, `doctor.rs`, `friendly.rs`) into `kibiina-engine`: one owner of a home, loop with back off, events, `engine run` speaking JSON lines, cancel, progress | The command passes its tests on the new crate; the fixtures match the real engine | G-500 to 514, ADR-0051 |
| T3 Windows | G-261: private files (ACLs, not mode 0600), paths, long names, rename and lock behaviour, console, firewall prompt, `rustix` use. `kibiina-store`, `kibiina-sync/src/place.rs`, `kibiina-net` | The full test suite is green on Windows CI | G-515 to 524 |
| T4 Finding each other | LAN discovery without a third party (mDNS or signed UDP broadcast, carrying no names), address changes, several addresses, IPv6, hotspot, macOS local network prompt, Android multicast lock. Today's link line holds one fixed IP. `kibiina-net/src/url.rs`, `hub.rs` | A hub that changes address is found again with no typing | G-525 to 534, ADR-0052 |
| T8 Design and screen spec | Turn `SCREENS.md` into specs with every state, strings files, neutral tokens until the owner picks colours, icon draft | Each screen has layout, states, strings and engine calls | G-535 to 539 |
| T7a Desktop spike | The three toolkit options, measured, in `apps/desktop` | A table of measurements and a pick | in the T7 range |

**Wave 2**

| Thread | Work | Needs | Done when | Numbers |
|--------|------|-------|-----------|---------|
| T5 Pairing | QR with a short one time ticket, then the devices swap the long join codes themselves (a code is about 2,400 characters, too dense for a cheap camera, G-072). Check number on both screens. Expiry, attempt limit, admin approval. Own QR encoder; decoder our own or ZXing core (offline), decided by a measurement. Fallbacks: paste, file | T2, T4 | Two devices pair by camera with no typing; attack notes written and fuzzed | G-540 to 554, ADR-0053 |
| T6 Android shell | Service, engine child process and restart, boot, notification, battery exemption flow and vendor guides (Samsung, Tecno, Infinix, Xiaomi), Wi-Fi only and data limits, Keystore wrapped secret, storage access for chosen folders, share sheet, no Play Services | T1, T2 | Installs on an API 26 emulator and a real phone; the engine survives a reboot and 24 h with the screen off | G-555 to 574, ADR-0054 |
| T7 Desktop shell | Tray or menu bar, window on demand, start at login (launchd, Windows Run key or task), single instance, sleep and wake, keychain and DPAPI wrapping (platform calls that need `unsafe` in a dependency are listed) | T1, T2, T3, T7a | Runs a week unattended on a Mac | G-575 to 594, ADR-0055 |
| T11 Public hub | Make the hub safe to put on the internet: limits, abuse, quotas, no TLS needed (Noise), secret change, logs without addresses, one command install as a service on a small Linux machine, IPv6 | T2 | A red team pass on a public address with a throwaway circle | G-595 to 609, ADR-0056 |

**Wave 3**

| Thread | Work | Needs | Numbers |
|--------|------|-------|---------|
| T9 Android screens | All screens in Kotlin, against the fake engine, then the real one | T6, T8 | G-610 to 629 |
| T10 Desktop screens | The same set | T7, T8 | G-630 to 649 |
| T12 Packaging and updates | dmg, Windows installer and portable exe, APK; signed updates with veto, rollback and no downgrade (reuse the `app.release` checks); update by hub or file, never a third party store; download page. Lock the publisher key (G-467) before any real key exists. Signing accounts need the owner | T1 | G-650 to 664, ADR-0057 |

**Wave 4**

| Thread | Work | Numbers |
|--------|------|---------|
| T13 Circle apps in the shell | Signed web apps shown in the app, veto and rollback (ADR-0033) | G-665 to 679, ADR-0058 |
| T14 Harden | Threat model update, fuzz the engine protocol, pairing and discovery, accessibility, Luganda, slow devices, a privacy test that captures all traffic and shows nothing leaves except to our own devices | G-680 to 699 |
| T15 Lab rounds | Run on real devices, not by a cloud thread | G-700 onward |

## Rules for every thread

One branch and pull request per thread or per slice. Small pull requests, merged
when green. `./scripts/check.sh` and `./scripts/preflight.sh`. No personal data
or real device names. Surprises become gap files. Stop and report at each done
when. Say what was not run on a device.

## What code alone cannot finish

Real device proof, camera scanning, battery figures, a week of background
survival, signing accounts and keys, a person's reading of the `libcrux` audits
(G-070), and a stranger trying it. The code can be finished first; these follow.

## Lab constraints

- A long hub soak is running on lab machines. Do not stop, update or restart
  them until it ends. New app builds go to other lab devices first.
- There is no Windows test machine. One is needed.

## Decisions that are the owner's (none blocks the code)

1. Which machine with a public address runs the hub, if any (default: none;
   home Wi-Fi and hotspot first).
2. Colours and icon (default: neutral greys).
3. A Windows test machine, ideally an old one.
4. Accounts: Android developer registration, Apple notarisation, a Windows
   signing certificate (default: unsigned lab builds).

Settled on 2026-12-23: a Rust desktop app, and the same repository.
