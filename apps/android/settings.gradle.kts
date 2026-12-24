// The Kibiina app for Android (ADR-0050). Build plugins and libraries come only
// from the Google and Maven Central repositories (docs/app/DEPENDENCIES.md).
// Maven Central is asked through Google's copy of it first: Central itself turns
// busy shared build machines away. Every download is checked against
// gradle/verification-metadata.xml, wherever it came from.
pluginManagement {
    repositories {
        google()
        maven("https://maven-central.storage-download.googleapis.com/maven2/")
        mavenCentral()
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        maven("https://maven-central.storage-download.googleapis.com/maven2/")
        mavenCentral()
    }
}
rootProject.name = "kibiina"
include(":app")
