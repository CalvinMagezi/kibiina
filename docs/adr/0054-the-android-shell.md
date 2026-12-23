# ADR-0054: The Android shell

Status: proposed 2026-12-23 and built. Carries out item 3 of
[ADR-0050](0050-our-own-app.md).

## Context

**What problem does this solve?** A record keeper with one cheap Android phone
needs the circle to keep working in their pocket: after the phone restarts,
after Android ends the engine to free memory, on a paid link, and without ever
losing the key that opens their records.

**What is the value at scale?** Android is most of the phones the people this
is for own, often with 2 GB of memory and a maker that closes background apps.
If the app stops, records stay on one phone, which is the one place they must
not stay.

## Decision

1. **Platform views only.** No AndroidX, Compose or any library in the app
   beyond the Kotlin standard library. The APK with both ARM engines is about
   6 MB. JUnit and `org.json` are used by tests only.
2. **One engine per app, supervised.** A dead or silent engine is started
   again after 1 s, then 5 s; after three failures in ten minutes the app says
   it stopped and waits for the person, or for the next wake up. Requests not
   yet sent wait for the new engine; sent ones are failed, never sent twice.
3. **The device secret.** 32 random bytes, sealed with an AES-256-GCM key that
   never leaves the Android Keystore, and handed to the engine as
   `engine.unlock`. It is written, synced and read back before the engine sees
   it. Once `device.key` is sealed a lost secret is reported, never replaced:
   the eight words bring the circle back. A phone whose key store does not work
   runs unsealed, as the command does.
4. **A `specialUse` foreground service**, only while there is a circle, with
   the quiet notification of the design. A boot receiver starts it after a
   restart or an update.
5. **A wake up every half hour** (an inexact alarm that works in deep sleep,
   an hour on a low battery), because the engine's own timer stands still while
   the phone sleeps (G-555). The round keeps the person's choices: nothing when
   paused, and nothing on a paid link when Wi-Fi only is set.
6. **The keeper stays awake.** While this phone keeps for others it holds a
   wake lock, a Wi-Fi lock and a multicast lock (ADR-0052). Only then.
7. **Battery exemption** is asked with the system's own question, after ours.
   Samsung, Xiaomi and Transsion (Tecno, Infinix, itel) get their own steps.
8. **Kept folders need "all files access"** on Android 11 and later, because
   the engine reads files by path. It is asked only when a person first keeps a
   folder, after our own words say why. Older versions ask for storage.
9. **Files in and out.** A `.circle` file from another app is copied first,
   only from a `content:` link, with a size limit, and read in only after a
   yes. Sharing gives the chosen app one saved file through a read only
   provider of our own.
10. **Words and colours are built from `apps/strings` and `apps/design`**, so
    there is one source for both.

## What we weighed

- **Compose** would be easier for screens but adds many libraries and size. The
  plan asked for as little third party code as we can. Screen work (T9) builds
  on the small view kit in `ui/Kit.kt`.
- **A copy of each kept folder** through the system picker would avoid "all
  files access", but doubles the space used on phones that have little, and a
  two way copy is a new place to lose data. Revisit if people refuse the
  permission.

## Consequences

The app cannot go on Google Play as it is (the battery and all files
permissions are restricted there). It is not planned to (ADR-0050). Android
17 will require a new local network permission once the app targets it.

## Checked and not checked

Unit tests drive the real engine (built for the build machine) through the
supervisor: making a circle, killing the engine, the wrong key. An emulator job
in `app.yml` installs on Android 8.0, kills the engine and restarts the device.
**Not checked on a real phone:** the 24 hours with the screen off, any maker's
steps, and Android 12's limit on child processes.

## What would make us revisit

The soak on a real phone showing the engine or service does not survive, or
the view kit slowing screen work down.
