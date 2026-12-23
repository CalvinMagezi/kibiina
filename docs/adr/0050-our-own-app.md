# ADR-0050: Our own Kibiina app for Android, Windows and macOS

Status: accepted 2026-12-23 by the maintainer. Supersedes the advice of
[`ROAD-TO-APPS.md`](../ROAD-TO-APPS.md) against a desktop app, and widens
[ADR-0035](0035-scope-of-app-delivery.md): a shell that shows signed circle
apps is now planned.

## Context

**What problem does this solve?** Today only a person who can use a terminal can
join a circle. A record keeper, a farm manager or a relative cannot. The browser
build cannot reach a keeper on the local network, cannot run in the background
and cannot refuse a bad update.

**What is the value at scale?** A person installs one thing, scans one code, and
their records survive a lost phone. Every estate and farm app then has a way
onto people's devices that we control, with no store account, host or push
service in the path.

**What it costs, said plainly.** Three builds (Android, Windows, macOS) on top
of the command and the browser build, each with signing, updates and device
testing. ADR-0007 says to cut what takes more than a day a week to keep alive.
The route does not reach the iPad or iPhone, and the pilot farm's first device
is an iPad, so the browser build still has to work there.

## Decision

1. **We build a Kibiina app** for Android (8 and later, arm64 and armv7),
   Windows (10 and later, x86_64) and macOS (11 and later, Apple chips and
   Intel). Version one manages circles: join, records, files, people, recovery,
   keeper. It is very light and can run in the background. Signed circle apps
   (ADR-0033 to 0035) are shown inside it later.
2. **The engine stays in Rust.** The command line's logic moves into a new
   crate, `kibiina-engine`, which the command and both apps use. Apps talk to it
   through a versioned contract of JSON lines
   ([`ENGINE_CONTRACT.md`](../app/ENGINE_CONTRACT.md)). We do not rewrite the
   engine or its cryptography in another language.
3. **Android is a Kotlin shell** that runs the Rust command as a child process
   from its native library folder, under a `specialUse` foreground service. No
   JNI or FFI, so no `unsafe` in our code.
4. **The desktop is one small Rust app** linking the engine, for Windows and
   both Macs. The window toolkit is chosen by measurement.
5. **No third party service sees or carries our data.** No push, analytics,
   crash reporting, Play Services, public relays or fonts from a CDN. Libraries
   only from the allow-list ([`DEPENDENCIES.md`](../app/DEPENDENCIES.md)). Away
   from home, a `kibiina hub` on a machine with a public address is enough,
   because it holds only sealed files.
6. **App builds never hold up the command.** They live in their own workflow,
   which is never a required check. The required check has no macOS runner. The
   desktop app is its own cargo workspace. `scripts/lint-app.py` checks this.
7. **One repository.** `apps/android`, `apps/desktop`, `apps/strings` and
   `apps/design` sit beside the crates, so engine and screens change together.
8. **No consumer product lives here.** The farm and bookkeeping apps stay in
   their own repositories. The Kibiina app manages circles.

The work, its order and its done-when tests are in
[`docs/app/PLAN.md`](../app/PLAN.md).

## What we do not do

- No iOS app. The browser build covers the iPad and iPhone.
- No app store listing or public release. Signing accounts and keys are the
  maintainer's decision; until then builds are unsigned lab builds.
- No live direct road between phones behind carrier networks in version one.

## Kill rules

- If keeping the apps alive takes more than a day a week once they ship, cut the
  desktop app first and keep Android.
- If no person who is not a maintainer has joined a circle through the app
  within 90 days of the first lab round on real devices, stop building screens
  and ask them why.

## Consequences

- `CLAUDE.md` rule 9 changes: `apps/` holds our own app, not only the hosting
  probe. Cloud and CI machines may install the Android and GUI toolchains the
  apps need. A person's own machine still asks first.
- Binary files stay out of the repository (the scan refuses them), so there is
  no Gradle wrapper jar and no raster icon: CI installs a pinned Gradle with a
  checksum, and icons are vectors (G-489).
- The protocol is unchanged. Pairing by QR code (ADR-0053) and finding a keeper
  on the network (ADR-0052) will need their own records.

## Revisit

After the first lab round with the Android app on a real phone, or if the iPad
turns out to be the only device the pilot uses.
