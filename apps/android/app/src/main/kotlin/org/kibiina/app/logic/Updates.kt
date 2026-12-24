package org.kibiina.app.logic

import org.json.JSONObject

/** What `update.status` said (ADR-0057). Numbers are 0 when it did not give one. */
data class UpdateState(val state: String, val version: Long, val bytes: Long, val failed: Long) {
    /** A newer version waits, here or in the circle. */
    val newer: Boolean get() = state == "found" || state == "ready"
}

fun updateState(said: JSONObject): UpdateState = UpdateState(
    said.optString("state", "off"),
    said.optLong("version"),
    said.optLong("bytes"),
    said.optLong("failed_version"),
)

/**
 * Whether a file the engine checked may be handed to Android: it must be this app, the very build
 * the publisher signed, and newer than the one running.
 */
fun apkFits(ourPackage: String, ourBuild: Long, packageName: String?, build: Long, release: Long): Boolean =
    packageName == ourPackage && build == release && build > ourBuild

/** Android's answer to an install, and what it means here. */
enum class Installed { OK, ASK, DECLINED, SPACE, BAD, FAILED }

/** `PackageInstaller.STATUS_*`, written out so that this needs no phone to test. */
fun installed(status: Int): Installed = when (status) {
    -1 -> Installed.ASK
    0 -> Installed.OK
    3 -> Installed.DECLINED
    6 -> Installed.SPACE
    // Invalid, conflicting or for another kind of phone: the file will never install.
    4, 5, 7 -> Installed.BAD
    else -> Installed.FAILED
}

/**
 * A carried update of this app is named so. A circle app also ends in `.kibapp` (ADR-0058), and
 * anything else handed over is a saved file.
 */
fun isUpdateFile(name: String?): Boolean =
    name?.lowercase()?.let { it.startsWith("kibiina-") && it.endsWith(".kibapp") } == true
