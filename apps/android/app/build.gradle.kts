plugins {
    id("com.android.application")
}

// The engine, built by scripts/build-android-engine.sh. It is a program the app starts, not a
// library it loads, so it must be unpacked at install (useLegacyPackaging).
val engine = rootProject.file("../../target/android-jni")
val abis = listOf("arm64-v8a", "armeabi-v7a")

android {
    namespace = "org.kibiina.app"
    compileSdk = 35

    defaultConfig {
        applicationId = "org.kibiina.app"
        minSdk = 26
        targetSdk = 35
        // Higher on every CI build, so a newer build is never taken for an older one.
        versionCode = (System.getenv("KIBIINA_BUILD_NUMBER") ?: "1").toInt()
        versionName = "0.0.0-lab." + (System.getenv("KIBIINA_BUILD_NUMBER") ?: "1")
        ndk { abiFilters += abis }
    }

    buildTypes {
        // What CI hands out until there is a real signing key: not debuggable (so a cable cannot
        // read its private files), signed with a throwaway key (G-491), installed beside any
        // later real release because of its own name.
        create("lab") {
            initWith(getByName("release"))
            applicationIdSuffix = ".lab"
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    sourceSets.getByName("main").jniLibs.directories.add(engine.path)

    packaging {
        jniLibs {
            useLegacyPackaging = true
            // Already stripped by the engine build. Ship it byte for byte, so that what was
            // checked for 16 KB pages is what is installed.
            keepDebugSymbols.add("**/libkibiina.so")
        }
    }
}

// An APK without the engine looks fine and does nothing, so refuse to make one.
val checkEngine = tasks.register("checkEngine") {
    val wanted = abis.map { File(engine, "$it/libkibiina.so") }
    doLast {
        val missing = wanted.filterNot { it.isFile }
        check(missing.isEmpty()) { "missing $missing: run scripts/build-android-engine.sh first" }
    }
}
tasks.named("preBuild") { dependsOn(checkEngine) }
