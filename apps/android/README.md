# Android app

Kotlin, Android 8 (API 26) and later, arm64 and armv7, target SDK 35. The engine
is the `kibiina` command shipped as `jniLibs/<abi>/libkibiina.so` and run as a
child process (`docs/app/ENGINE_CONTRACT.md`). The shell (T6, ADR-0054) and the
screens of `apps/design` (T9) are built, with a camera screen that reads the
pairing code and the keeper's line (`ScanActivity`, ADR-0053). What the engine
does not offer yet is hidden or says so (G-501, G-610 to G-614). Allowed
libraries: `docs/app/DEPENDENCIES.md`.

| Folder under `app/src/main/kotlin/org/kibiina/app` | What |
|---|---|
| `engine/` | The engine process, its JSON lines and restarts. No Android code |
| `logic/` | What can be tested without a phone: the device secret, words, network and Home rules, pairing and long task flows. No Android code |
| `system/` | Key store, network and battery watch, the service, alarm, boot, notifications |
| `screens/` | One class per screen of `apps/design` |
| `ui/`, `MainActivity.kt` | The view kit, the stack of screens (`Nav`) and the one activity |
| `files/` | `.circle` files in and out, pictures, kept folder access |

Do not commit a Gradle wrapper jar or raster images: the scan refuses binary
files (G-489). CI installs a pinned Gradle with a checksum. Icons are vector
drawables. Build against `kibiina-fake-engine` until the engine is done.

## Build it

CI builds it on every merge (`docs/app/DOWNLOADS.md`). By hand, with the Android
SDK and NDK and JDK 17. `scripts/gradle.sh` fetches the one Gradle version used:

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi
ANDROID_NDK_HOME=<ndk folder> ./scripts/build-android-engine.sh
./scripts/gradle.sh -p apps/android :app:assembleLab
```

Tests run the app's engine link against engines built for this computer:

```sh
cargo build --release -p kibiina-cli -p kibiina-engine --bin kibiina --bin kibiina-fake-engine
KIBIINA_BIN=$PWD/target/release/kibiina KIBIINA_FAKE_BIN=$PWD/target/release/kibiina-fake-engine \
  ./scripts/gradle.sh -p apps/android :app:testDebugUnitTest :app:lintDebug
```

On an emulator (or a test phone, whose app data it erases), build the debug and
test APKs (`:app:assembleDebug :app:assembleDebugAndroidTest`, with
`-Pkibiina.abis=x86_64` after `KIBIINA_ABIS=x86_64 ./scripts/build-android-engine.sh`
for an x86_64 emulator), then:

```sh
./scripts/android-emulator-test.sh <app-debug.apk> <app-debug-androidTest.apk>
```

It also draws every screen (`-e step walk`). Add `-e shots 1` to save a picture
of each in the app's `files/shots`; screens with words or codes come out blank,
because Android is told not to capture them.

Every downloaded library is checked against `gradle/verification-metadata.xml`.
After adding or raising a dependency or plugin, delete `apps/android/.gradle`,
`build` and `app/build` (G-493), record it with
`./scripts/gradle.sh -p apps/android --write-verification-metadata sha256 <the tasks CI runs>`
and read the change before committing it.
