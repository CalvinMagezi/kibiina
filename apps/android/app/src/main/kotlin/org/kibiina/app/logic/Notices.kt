package org.kibiina.app.logic

/** What `circle.status` said, the parts that notifications are timed from. */
data class Seen(
    val hasCircle: Boolean,
    val admin: Boolean,
    val unsent: Long,
    val keeperLinked: Boolean,
    val keeperReachable: Boolean,
    val keeperOkMs: Long?,
    val wordsTestedMs: Long?,
)

/** Kept between looks, so that each notice is shown once until its cause clears. */
data class Memory(
    val circleSinceMs: Long = 0,
    val unsentSinceMs: Long = 0,
    val keeperAwaySinceMs: Long = 0,
    val shown: Set<String> = emptySet(),
)

private const val DAY = 86_400_000L

/**
 * The timed notifications of `apps/design/screens/11-notifications-and-tray.md`: the keeper
 * away for a day, records unsent for three days, the words never tested after a week.
 */
fun timedNotices(seen: Seen, memory: Memory, nowMs: Long): Pair<List<String>, Memory> {
    if (!seen.hasCircle) return emptyList<String>() to Memory()
    val circleSince = memory.circleSinceMs.takeIf { it > 0 } ?: nowMs
    val unsentSince = if (seen.unsent > 0) memory.unsentSinceMs.takeIf { it > 0 } ?: nowMs else 0
    val away = seen.keeperLinked && !seen.keeperReachable
    // The engine remembers when it last reached the keeper only while it runs, so the app also
    // notes when it first saw it away.
    val awaySince = if (away) {
        seen.keeperOkMs ?: memory.keeperAwaySinceMs.takeIf { it > 0 } ?: nowMs
    } else {
        0
    }
    val due = buildSet {
        if (away && nowMs - awaySince >= DAY) add("screen.notify.keeper_away")
        if (unsentSince > 0 && nowMs - unsentSince >= 3 * DAY) add("screen.notify.unsent")
        if (seen.admin && seen.wordsTestedMs == null && nowMs - circleSince >= 7 * DAY) add("screen.notify.words")
    }
    val show = (due - memory.shown).toList()
    return show to Memory(circleSince, unsentSince, awaySince, due)
}
