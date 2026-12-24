package org.kibiina.app.logic

/** One row of `records.list`. */
data class Record(
    val id: String,
    val authorId: String,
    val author: String,
    val ms: Long,
    val kind: String,
    val text: String,
    val photoPath: String?,
)

private const val DAY_MS = 86_400_000L

/** A date more than a day ahead of this phone's clock looks wrong. */
fun oddDate(ms: Long, nowMs: Long): Boolean = ms > nowMs + DAY_MS

/** A record this phone holds no key for has nothing to show. It is never silently dropped. */
fun closed(r: Record): Boolean = r.text.isEmpty() && r.photoPath == null

/**
 * The records of this phone that have not left it. The engine counts them but does not mark them
 * (G-610), so they are taken to be this phone's newest [unsent]. [newestFirst] is in the list's
 * order.
 */
fun notSent(newestFirst: List<Record>, me: String, unsent: Long): Set<String> =
    newestFirst.asSequence().filter { it.authorId == me }.take(unsent.coerceAtMost(1000).toInt()).map { it.id }.toSet()

/**
 * A correction is a new record that says what it corrects. The engine has no link between the
 * two yet (G-611), so the old words are quoted.
 */
fun correction(label: String, old: Record, day: String, text: String): String {
    val line = old.text.lineSequence().firstOrNull().orEmpty()
    val quote = if (line.length > 60) line.take(60).trimEnd() + "…" else line
    val what = if (quote.isEmpty()) day else "$day “$quote”"
    return "$label: $what\n$text"
}

/** The longest text the engine takes, in bytes of UTF-8. */
const val MAX_TEXT_BYTES = 32 * 1024

fun tooLong(text: String): Boolean = text.toByteArray(Charsets.UTF_8).size > MAX_TEXT_BYTES

/** The longest side of a picture kept in a record. */
const val PHOTO_SIDE = 1600

/** The longest side of the tiny copy that travels inside a record. */
const val THUMB_SIDE = 200

/** The largest tiny copy the engine takes, in bytes. */
const val MAX_THUMB_BYTES = 48 * 1024

/** The power of two to read a big picture down by, so that a small phone's memory holds it. */
fun sampleSize(width: Int, height: Int, side: Int = PHOTO_SIDE): Int {
    var n = 1
    while (maxOf(width, height) / (n * 2) >= side) n *= 2
    return n
}

/** The size after shrinking: the longest side [side] at most, never bigger than it was. */
fun shrunk(width: Int, height: Int, side: Int = PHOTO_SIDE): Pair<Int, Int> {
    val longest = maxOf(width, height)
    if (longest <= side) return width to height
    return maxOf(1, width * side / longest) to maxOf(1, height * side / longest)
}
