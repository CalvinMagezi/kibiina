package org.kibiina.app.logic

/** One row of `devices.list`. */
data class Device(
    val id: String,
    val name: String,
    val role: String,
    val me: Boolean,
    val removed: Boolean,
    val lastSeenMs: Long?,
    val place: String?,
)

private const val DAY_MS = 86_400_000L

/** A copy is fresh if its device was seen in the last 14 days. */
const val FRESH_DAYS = 14L

/** The circle's limit of people who look after it. */
const val MOST_ADMINS = 3

enum class Seen14 { FRESH, STALE, NEVER }

fun freshness(d: Device, nowMs: Long): Seen14 = when {
    d.me -> Seen14.FRESH
    d.lastSeenMs == null -> Seen14.NEVER
    nowMs - d.lastSeenMs > FRESH_DAYS * DAY_MS -> Seen14.STALE
    else -> Seen14.FRESH
}

fun daysAgo(ms: Long, nowMs: Long): Long = ((nowMs - ms) / DAY_MS).coerceAtLeast(0)

fun admins(all: List<Device>): Int = all.count { !it.removed && it.role == "admin" }

/** Changing or removing this one would leave nobody looking after the circle. */
fun lastAdmin(all: List<Device>, d: Device): Boolean = d.role == "admin" && admins(all) <= 1

/** Roles the app offers, the usual one first in place (`contributor` is for apps of their own). */
val OFFERED_ROLES = listOf("reader", "writer", "admin")

/** The rows of `devices.list`. */
object Devices {
    fun of(result: org.json.JSONObject): List<Device> = result.optJSONArray("devices").objects().map { d ->
        Device(
            id = d.optString("device_id"),
            name = d.optString("name"),
            role = d.optString("role"),
            me = d.optBoolean("me"),
            removed = d.optBoolean("removed"),
            lastSeenMs = d.longOrNull("last_seen_ms"),
            place = d.stringOrNull("place"),
        )
    }
}
