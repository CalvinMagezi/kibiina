# Allowed dependencies

The rule of ADR-0050: as little third party code as we can, every piece of it
with a reason, and nothing that talks to someone else's service.

## The test a new dependency must pass

1. We cannot write it safely ourselves in reasonable time. We never write our
   own ciphers, hashes or signatures (`CLAUDE.md` rule 1).
2. It makes no network call of its own, collects nothing and needs no account.
3. Its licence is in `deny.toml`'s list (or is one the pull request argues for).
4. It is maintained, and its size cost is measured for phone builds.
5. The pull request says what it is for, and what we would do without it.

## Rust

Every crate in `Cargo.lock` is listed in
[`release/deps-allowed.txt`](../../release/deps-allowed.txt) under a heading that
says why. `scripts/lint-app.py` fails the required check when one is not.
`cargo deny` checks licences, advisories and sources.

The desktop app has its own lock file, so its list is
`apps/desktop/deps-allowed.txt`, checked by `python3 -I scripts/lint-app.py
--desktop` in the `App: desktop dependency list` job. Its window toolkit is the
largest addition expected; T7a measures it.

Expected and already agreed: platform bindings for Windows and macOS (keychain,
DPAPI, tray, firewall), which may hold `unsafe` inside the dependency. Our
crates keep `unsafe_code = "forbid"`.

## Kotlin (Android)

Allowed:

| What | Why |
|------|-----|
| Android platform SDK | The system itself |
| Kotlin standard library and coroutines | The language |
| The smallest set of AndroidX that the screens need (core, activity, lifecycle) | Back gesture, edge to edge, lifecycle |
| Jetpack Compose, only if T6 shows the APK stays under its size target | Screens |
| ZXing core (`com.google.zxing:core`, Apache-2.0) | Reads a QR code from the camera, offline (ADR-0053). About 230 KB of the download. Without it a phone could only paste a code |

Tests only, never in the app: JUnit 4 and `org.json` (the platform has its own
`org.json`, but unit tests run without a phone).

Not allowed: Play Services, Firebase, any analytics, crash, advertising or push
library, any HTTP client (the engine does the network), any image loading
library (the platform decodes images).

Gradle uses dependency verification (`gradle/verification-metadata.xml`), added
by T6, so a changed artifact fails the build. Build plugins come from the
Google and Maven Central repositories only. Maven Central is asked through
Google's copy of it first, because Central turns busy build machines away.
Every file is checked against its pinned hash whichever answers.
