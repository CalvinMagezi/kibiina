// The Kibiina app for Android (ADR-0050). Build plugins and libraries come only
// from the Google and Maven Central repositories (docs/app/DEPENDENCIES.md).
pluginManagement {
    repositories {
        google()
        mavenCentral()
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}
rootProject.name = "kibiina"
include(":app")
