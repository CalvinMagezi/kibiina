package org.kibiina.app.logic

import org.json.JSONObject

/** One line of `apps.list` (ADR-0058). */
data class CircleApp(
    val name: String,
    val state: String,
    val publisher: String,
    val vouched: Boolean,
    val canGoBack: Boolean,
    val version: Long?,
    val newVersion: Long?,
    val bytes: Long?,
    val sealed: Boolean,
) {
    /** What the person is told the app can do with their records (ADR-0068). */
    val boxWords: String get() = if (sealed) "screen.apps.box" else "screen.apps.box_page"

    /** On this device, so it can be opened and has a button on Home. */
    val added: Boolean get() = version != null

    val runnable: Boolean get() = state == "ready" || state == "update"

    companion object {
        fun of(o: JSONObject) = CircleApp(
            name = o.optString("app"),
            state = o.optString("state"),
            publisher = o.optString("publisher"),
            vouched = o.optBoolean("vouched"),
            canGoBack = o.optBoolean("can_go_back"),
            version = o.longOrNull("version"),
            newVersion = o.longOrNull("new_version"),
            bytes = o.longOrNull("bytes"),
            sealed = o.optBoolean("sealed"),
        )

        fun list(result: JSONObject): List<CircleApp> = result.optJSONArray("apps").objects().map(::of)
    }
}

/** A publisher's code in lines of four groups, easy to compare aloud. */
fun publisherLines(code: String): List<String> = code.split(' ').chunked(4).map { it.joinToString("  ") }

private val APP_NAME = Regex("[a-z0-9]+(-[a-z0-9]+)*")

/** The rule of `check_app_name`: what a shortcut may name. */
fun isAppName(name: String): Boolean = name.length <= 48 && APP_NAME.matches(name)

private val BOX_URL = Regex("^(http://127\\.0\\.0\\.1:[0-9]{1,5})/")

/** The origin of the engine's server for one app, or null for any other address. */
fun boxOrigin(url: String): String? = BOX_URL.find(url)?.groupValues?.get(1)

/** May the page at [origin] go to [url]? Only to itself. */
fun samePage(origin: String, url: String): Boolean = url.startsWith("$origin/")

/** May the page load [url]? Itself, and what it made in its own memory. */
fun mayLoad(origin: String, url: String): Boolean =
    samePage(origin, url) || url.startsWith("data:") || url.startsWith("blob:$origin/")

/** A `.kibapp` file says what it is in its first bytes. The engine checks everything else. */
fun looksLikeApp(start: ByteArray): Boolean = String(start, Charsets.ISO_8859_1).contains("kibiina-app-file/")
