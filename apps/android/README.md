# Android app

Kotlin, Android 8 (API 26) and later, arm64 and armv7, target SDK 35. The engine
is the `kibiina` command shipped as `jniLibs/<abi>/libkibiina.so` and run as a
child process (`docs/app/ENGINE_CONTRACT.md`). Built by T6 and T9
(`docs/app/PLAN.md`). Allowed libraries: `docs/app/DEPENDENCIES.md`.

Do not commit a Gradle wrapper jar or raster images: the scan refuses binary
files (G-489). CI installs a pinned Gradle with a checksum. Icons are vector
drawables. Build against `kibiina-fake-engine` until the engine is done.

## Build it

CI builds it on every merge (`docs/app/DOWNLOADS.md`). By hand, with the Android
SDK and NDK, JDK 17 and the Gradle version named in `.github/workflows/app.yml`:

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi
ANDROID_NDK_HOME=<ndk folder> ./scripts/build-android-engine.sh
gradle -p apps/android :app:assembleLab
```

Every downloaded library is checked against `gradle/verification-metadata.xml`.
After adding or raising a dependency or plugin, delete `apps/android/.gradle`,
`build` and `app/build` (G-493), record it with
`gradle -p apps/android --write-verification-metadata sha256 <the tasks CI runs>`
and read the change before committing it.
