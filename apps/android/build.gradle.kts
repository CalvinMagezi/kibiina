plugins {
    // Android Gradle plugin 9 compiles Kotlin itself. The Gradle version that goes with it is
    // pinned, with its checksum, in .github/workflows/app.yml (G-489: no wrapper jar).
    id("com.android.application") version "9.5.3" apply false
}
