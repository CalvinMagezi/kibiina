package org.kibiina.app.logic

/** The shape a state goes with (`apps/design/README.md`). */
enum class Level { OK, WARN, STOP, WAIT }

/** Where the one button of a sentence leads. */
enum class Fix { CHECK_DEVICE, FREE_SPACE, ADD_DEVICE, SEND_NOW, HOW, SAY_PLACES, CHECK_WORDS, NONE }

data class Sentence(val level: Level, val key: String, val button: String?, val fix: Fix)

/** What the Home screen knows, taken from `circle.status` and what the app remembers. */
data class HomeState(
    val safe: Boolean,
    val reasons: Set<String>,
    val unsent: Long,
    val copies: Long,
    val admin: Boolean,
    val damaged: Boolean = false,
    /** When records were first seen waiting, or 0. */
    val unsentSinceMs: Long = 0,
    val wordsTestedMs: Long? = null,
    /** When this device first saw the circle, for words that were never tested. */
    val circleSinceMs: Long = 0,
)

private const val DAY_MS = 86_400_000L

private val DAMAGED = Sentence(Level.STOP, "screen.home.damaged", "screen.home.check_device", Fix.CHECK_DEVICE)
private val SAFE = Sentence(Level.OK, "screen.home.safe", null, Fix.NONE)

/**
 * Every problem that holds now, the worst first, in the order of `apps/design/screens/04-home.md`.
 * The Home screen shows the first and links to the rest. It says "safe" only when this is empty
 * and the engine says safe.
 */
fun problems(s: HomeState, nowMs: Long): List<Sentence> {
    val r = s.reasons
    val waiting = s.unsent > 0 || "unsent_records" in r || "unsent_pictures" in r
    val testedDaysAgo = s.wordsTestedMs?.let { (nowMs - it) / DAY_MS }
    val neverDays = if (s.circleSinceMs > 0) (nowMs - s.circleSinceMs) / DAY_MS else 0
    val veryOld = s.admin && (testedDaysAgo ?: neverDays) >= 90
    val out = mutableListOf<Sentence>()
    fun add(yes: Boolean, level: Level, key: String, button: String, fix: Fix) {
        if (yes) out.add(Sentence(level, key, button, fix))
    }
    if (s.damaged || "storage_damaged" in r) out.add(DAMAGED)
    add("disk_low" in r, Level.STOP, "screen.home.full", "screen.home.free_space", Fix.FREE_SPACE)
    add(s.copies <= 1, Level.STOP, "screen.home.only_copy", "screen.home.add_device", Fix.ADD_DEVICE)
    add(
        waiting && s.unsentSinceMs > 0 && nowMs - s.unsentSinceMs >= 7 * DAY_MS,
        Level.STOP,
        "screen.home.waiting_long",
        "screen.home.send_now",
        Fix.SEND_NOW,
    )
    add("clock_wrong" in r, Level.WARN, "screen.home.clock", "screen.home.how", Fix.HOW)
    add(waiting, Level.WAIT, "screen.home.waiting", "screen.home.send_now", Fix.SEND_NOW)
    add("one_place" in r && s.copies > 1, Level.STOP, "screen.home.one_place", "screen.home.say_places", Fix.SAY_PLACES)
    add(veryOld, Level.STOP, "screen.home.words_very_old", "screen.home.check_words", Fix.CHECK_WORDS)
    add("few_copies" in r && s.copies > 1, Level.WARN, "screen.home.few_copies", "screen.home.add_device", Fix.ADD_DEVICE)
    val words = "words_unchecked" in r || "words_untested" in r || "words_test_old" in r ||
        (testedDaysAgo != null && testedDaysAgo >= 35)
    add(s.admin && words && !veryOld, Level.WARN, "screen.home.words_check", "screen.home.check_words", Fix.CHECK_WORDS)
    return out
}

fun sentence(s: HomeState, nowMs: Long): Sentence {
    problems(s, nowMs).firstOrNull()?.let { return it }
    // The engine sees something the list above has no words for: never say safe.
    if (!s.safe) return Sentence(Level.WARN, "screen.home.few_copies", "screen.home.add_device", Fix.ADD_DEVICE)
    return SAFE
}
