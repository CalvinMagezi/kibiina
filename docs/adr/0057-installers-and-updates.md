# ADR-0057: Installers, and updates that only our publisher can make

Status: proposed 2026-12-23. Carries out T12 of the app plan
([`PLAN.md`](../app/PLAN.md)). Builds on
[ADR-0033](0033-signed-app-releases.md),
[ADR-0044](0044-changing-the-publisher-key.md) and
[ADR-0060](0060-locking-the-publisher-key-file.md).

## Context

**What problem does this solve?** A farm's phones and the office computer have
to get fixes without a store, often without a good connection, and a bad or
forged build must never replace a good one. A stolen download link or a shop's
"update" on a memory card must not be able to take over a family's records.

**What is the value at scale?** Every install lives for years. One update road
that works offline, costs data only once per place and refuses strangers is
what lets us keep fixing the app for people we never meet.

## Decision

1. **A build is a release.** Each kind of device has its own app name
   (`kibiina-android`, `kibiina-windows-x86-64`, `kibiina-macos-apple-chip`,
   `kibiina-macos-intel`) in the same signed format apps already use: Ed25519
   and ML-DSA-65 together, the pinned publisher, the spare key, witnesses, and a
   version that never goes down. No new cryptography and no new format.
2. **The publisher is compiled in.** The fingerprint is read from
   `release/publisher.pin` when the program is built. It is never typed, fetched
   or read from disk at run time. A build made without one says it cannot update
   itself and takes nothing.
3. **The version is the build number**, one thousand plus the number of commits
   (`scripts/build-number.sh`). A build never takes its own number or a lower
   one, and Android refuses a lower number too.
4. **The engine decides, the shell installs.** The engine fetches from the
   circle (after the person agrees to the size) or opens a carried `.kibapp`
   file, checks it, and writes the files out (`update.*` in the contract). Each
   shell only puts checked files in place. A file for another kind of device can
   be passed into the circle, so one person with data carries it for everyone.
   What a member writes into the circle cannot block an update or spend more
   data than agreed: every copy of a release is tried, a few from each member,
   and a road that costs data stops at the agreed size. A change of key that the
   device or its circle has seen counts for a file too.
5. **Desktop: swap, watch, go back.** The running app copies the new build
   beside itself, asks it to check itself (`--self-check` starts an engine and
   answers with its number), renames the old one aside and the new one in, and
   watches it. A build that dies or never says it is alive is undone, and the
   version is put aside. A marker file makes a power cut safe: after three
   starts that never work, the build before is put back.
6. **Android: the system installs.** The checked APK goes to Android's own
   installer, which asks the person and refuses another signing key or a lower
   number. The app checks the package name and number first. Android cannot go
   back a version, so a bad build is fixed by a newer one.
7. **Windows installs itself.** The download named `Kibiina-setup.exe` is the
   program: it copies itself to the person's folder, adds a Start Menu shortcut
   and an entry under Settings, Apps. No administrator and no installer tool.
   Windows' own scripting object makes the shortcut, with the paths passed in
   the environment (G-663). Removing it keeps the records.
8. **macOS keeps the disk image**, with the app folder carried as the update.
9. **CI builds, the owner signs.** `app-release.yml` makes unsigned builds on a
   draft release, one road per system. `scripts/app-release.sh` signs them on an
   offline machine and checks each against the pin. No signing key is ever in
   CI. The download page is one HTML file with sizes, SHA-256 and the
   fingerprint.
10. **No third party store.** Updates arrive from the keeper, the circle or a
    file. The Android app can also send itself to another phone.

## Consequences

- One person with a connection can update a whole farm, over Wi-Fi or
  Bluetooth, and a phone with no data can get the app from a neighbour.
- Until the owner makes the publisher key, records its fingerprint and signs a
  release, every build says it cannot update itself. Lab builds keep being
  replaced by hand.
- Downloads are not signed for Windows SmartScreen or Apple's notary, so the
  first install warns. That costs money and accounts (the owner's call).
- A new phone trusts the first copy it gets. The fingerprint on the download
  page is what a careful person compares.
- The new build is trusted to report that it works. A build that lies is stopped
  by the publisher check, not by the watcher.
- Android has no rollback (G-650). A computer can go back one version by
  choice, and that version is not offered again.

## What would make us revisit

- Android gains a way to go back a version without removing the app.
- A store becomes the only practical road for a group we serve.
- Real phones show the system installer or the background restart behaves
  differently from what we tested.

## Considered and not taken

- **An installer tool** (WiX, Inno Setup, NSIS): another build dependency and a
  second program to trust, for what a few hundred lines do.
- **A launcher stub** that starts the current build: two programs to update. The
  old process watching the new one does the same job.
- **Patches instead of whole files:** releases already fetch only changed files,
  and a binary patcher is new code at the most sensitive spot.
- **Signing updates with the system certificates alone:** not post quantum, and
  someone else decides who we are.
