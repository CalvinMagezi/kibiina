# Android app

Kotlin, Android 8 (API 26) and later, arm64 and armv7, target SDK 35. The engine
is the `kibiina` command shipped as `jniLibs/<abi>/libkibiina.so` and run as a
child process (`docs/app/ENGINE_CONTRACT.md`). The shell is built (T6,
ADR-0054); the rest of the screens are T9 (`docs/app/PLAN.md`). Allowed
libraries: `docs/app/DEPENDENCIES.md`.

| Folder under `app/src/main/kotlin/org/kibiina/app` | What |
|---|---|
| `engine/` | The engine process, its JSON lines and restarts. No Android code |
| `logic/` | The device secret, words, network rules, notices, folder paths. No Android code |
| `system/` | Key store, network and battery watch, the service, alarm, boot, notifications |
| `ui/`, `MainActivity.kt` | The view kit and the shell's screens |
| `files/` | `.circle` files in and out, kept folder access |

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

Every downloaded library is checked against `gradle/verification-metadata.xml`.
After adding or raising a dependency or plugin, delete `apps/android/.gradle`,
`build` and `app/build` (G-493), record it with
`./scripts/gradle.sh -p apps/android --write-verification-metadata sha256 <the tasks CI runs>`
and read the change before committing it.
