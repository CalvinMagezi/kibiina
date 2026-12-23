# Android app

Kotlin, Android 8 (API 26) and later, arm64 and armv7, target SDK 35. The engine
is the `kibiina` command shipped as `jniLibs/<abi>/libkibiina.so` and run as a
child process (`docs/app/ENGINE_CONTRACT.md`). Built by T6 and T9
(`docs/app/PLAN.md`). Allowed libraries: `docs/app/DEPENDENCIES.md`.

Do not commit a Gradle wrapper jar or raster images: the scan refuses binary
files (G-489). CI installs a pinned Gradle with a checksum. Icons are vector
drawables. Build against `kibiina-fake-engine` until the engine is done.
