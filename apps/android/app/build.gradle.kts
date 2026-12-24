plugins {
    id("com.android.application")
}

import groovy.json.JsonSlurper
import javax.inject.Inject

// The engine, built by scripts/build-android-engine.sh. It is a program the app starts, not a
// library it loads, so it must be unpacked at install (useLegacyPackaging).
val engine = rootProject.file("../../target/android-jni")
// The shipped app holds both ARM builds. The emulator test in CI asks for x86_64 instead.
val abis = providers.gradleProperty("kibiina.abis").orNull?.split(",") ?: listOf("arm64-v8a", "armeabi-v7a")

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
        testInstrumentationRunner = "org.kibiina.app.SmokeInstrumentation"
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
// Only packaging needs it: the unit tests run on the build machine.
tasks.matching { it.name.matches(Regex("merge.*JniLibFolders")) }.configureEach { dependsOn(checkEngine) }

/** Text files shipped as they are, in one folder of the assets: the app's words, the licences. */
abstract class CopyWords : DefaultTask() {
    @get:InputFiles abstract val words: ConfigurableFileCollection
    @get:Input abstract val folder: Property<String>
    @get:OutputDirectory abstract val out: DirectoryProperty

    @TaskAction
    fun copy() {
        val to = out.get().asFile.resolve(folder.get())
        to.deleteRecursively()
        words.forEach { it.copyTo(to.resolve(it.name)) }
    }
}

/** The licences of the crates inside the engine, read from cargo at build time (G-613). */
abstract class MakeNotices @Inject constructor(private val programs: ExecOperations) : DefaultTask() {
    @get:InputFile abstract val script: RegularFileProperty
    @get:InputFile abstract val lock: RegularFileProperty
    @get:Internal abstract val manifest: RegularFileProperty
    @get:OutputDirectory abstract val out: DirectoryProperty

    @TaskAction
    fun make() {
        programs.exec {
            commandLine(
                "python3", "-I", script.get().asFile.path,
                "--manifest", manifest.get().asFile.path, "--package", "kibiina-cli",
                "--target", "aarch64-linux-android", "--target", "armv7-linux-androideabi",
                "--out", out.get().asFile.resolve("notices/third-party.txt").path,
            )
        }
    }
}

/** The colours (apps/design/tokens.json) as Android colour resources, light and dark. */
abstract class MakeColours : DefaultTask() {
    @get:InputFile abstract val tokens: RegularFileProperty
    @get:OutputDirectory abstract val out: DirectoryProperty

    @TaskAction
    fun make() {
        @Suppress("UNCHECKED_CAST")
        val themes = (JsonSlurper().parse(tokens.get().asFile) as Map<String, Any>)["colour"] as Map<String, Map<String, String>>
        for ((theme, folder) in listOf("light" to "values", "dark" to "values-night")) {
            val lines = themes.getValue(theme).entries.joinToString("\n") { (name, value) ->
                "    <color name=\"kb_$name\">$value</color>"
            }
            val file = out.get().asFile.resolve("$folder/tokens.xml")
            file.parentFile.mkdirs()
            file.writeText("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n$lines\n</resources>\n")
        }
    }
}

val repo = rootProject.file("../..")
val copyWords = tasks.register<CopyWords>("copyWords") {
    words.from(repo.resolve("apps/strings/en.json"), repo.resolve("apps/strings/lg.json"))
    folder.set("strings")
}
val copyLicences = tasks.register<CopyWords>("copyLicences") {
    words.from(repo.resolve("LICENSE-APACHE"), repo.resolve("LICENSE-MIT"), rootProject.file("licences/LICENSE-ZXing-notice"))
    folder.set("licences")
}
val makeNotices = tasks.register<MakeNotices>("makeNotices") {
    script.set(repo.resolve("scripts/notices.py"))
    lock.set(repo.resolve("Cargo.lock"))
    manifest.set(repo.resolve("Cargo.toml"))
}
val makeColours = tasks.register<MakeColours>("makeColours") {
    tokens.set(repo.resolve("apps/design/tokens.json"))
}
androidComponents {
    onVariants { variant ->
        variant.sources.assets?.addGeneratedSourceDirectory(copyWords, CopyWords::out)
        variant.sources.assets?.addGeneratedSourceDirectory(copyLicences, CopyWords::out)
        variant.sources.assets?.addGeneratedSourceDirectory(makeNotices, MakeNotices::out)
        variant.sources.res?.addGeneratedSourceDirectory(makeColours, MakeColours::out)
    }
}

// Unit tests of the engine link run against the engine built for this computer. CI sets
// KIBIINA_REQUIRE_ENGINE so that they cannot pass by being skipped.
tasks.withType<Test>().configureEach {
    for (name in listOf("KIBIINA_BIN", "KIBIINA_FAKE_BIN", "KIBIINA_REQUIRE_ENGINE")) {
        inputs.property(name, providers.environmentVariable(name).orElse(""))
    }
}

dependencies {
    // Reads a QR code from a camera frame, offline (ADR-0053, docs/app/DEPENDENCIES.md).
    implementation("com.google.zxing:core:3.5.3")

    // Tests only; these do not ship in the app.
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20250517")
}
