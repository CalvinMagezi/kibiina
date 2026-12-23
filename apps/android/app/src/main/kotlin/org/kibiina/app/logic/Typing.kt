package org.kibiina.app.logic

/** The eight words as a person types them. The list is the engine's (`words.list`). */
class WordList(private val words: List<String>) {
    private val all = words.toHashSet()

    val size: Int get() = words.size

    /**
     * The word typed: itself, or the one word the first four or more letters name. Null when it
     * is none.
     */
    fun resolve(typed: String): String? {
        val t = typed.trim().lowercase()
        if (t in all) return t
        if (t.length < 4) return null
        val starting = words.filter { it.startsWith(t) }
        return starting.singleOrNull()
    }

    /** Words to offer while typing. */
    fun suggest(typed: String, most: Int = 4): List<String> {
        val t = typed.trim().lowercase()
        if (t.isEmpty()) return emptyList()
        return words.filter { it.startsWith(t) }.take(most)
    }

    /** For a word that is not in the list: the ones a slip of the hand away. */
    fun nearest(typed: String, most: Int = 3): List<String> {
        val t = typed.trim().lowercase()
        if (t.length < 3) return emptyList()
        return words.asSequence()
            .filter { kotlin.math.abs(it.length - t.length) <= 2 }
            .map { it to distance(t, it) }
            .filter { it.second <= 2 }
            .sortedBy { it.second }
            .take(most)
            .map { it.first }
            .toList()
    }

    private fun distance(a: String, b: String): Int {
        var row = IntArray(b.length + 1) { it }
        for (i in 1..a.length) {
            val next = IntArray(b.length + 1)
            next[0] = i
            for (j in 1..b.length) {
                val swap = row[j - 1] + if (a[i - 1] == b[j - 1]) 0 else 1
                next[j] = minOf(next[j - 1] + 1, row[j] + 1, swap)
            }
            row = next
        }
        return row[b.length]
    }
}

/** Which three of the eight words to ask for, in order. */
fun wordsToAsk(random: (Int) -> Int): List<Int> {
    val left = (1..8).toMutableList()
    return List(3) { left.removeAt(random(left.size)) }.sorted()
}
