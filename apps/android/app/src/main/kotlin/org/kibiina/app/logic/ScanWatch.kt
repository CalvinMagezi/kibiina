package org.kibiina.app.logic

/** What a person is scanning for. A code of the other kind is not taken. */
enum class ScanKind {
    /** A code another device shows to let this one in. */
    PAIR,

    /** A keeper's line. */
    KEEPER,
    ;

    fun fits(text: String): Boolean = when (this) {
        PAIR -> text.startsWith("kib1-pair-", ignoreCase = true)
        KEEPER -> text.startsWith("khub://")
    }
}

private const val DARK_BELOW = 50
private const val DARK_AFTER_MS = 5_000L
private const val WRONG_FOR_MS = 3_000L

/** What the scan screen says, frame by frame (`apps/design/screens/02-adding.md`). */
class ScanWatch(private val kind: ScanKind) {
    enum class Say { LOOKING, DARK, WRONG, FOUND }

    private var darkSince: Long? = null
    private var wrongUntil = 0L

    /** [code] is what was read in this frame, if anything; [light] is how light it was. */
    fun frame(code: String?, light: Int, nowMs: Long): Say {
        if (code != null) {
            if (kind.fits(code)) return Say.FOUND
            wrongUntil = nowMs + WRONG_FOR_MS
        }
        darkSince = if (light < DARK_BELOW) darkSince ?: nowMs else null
        val since = darkSince
        return when {
            nowMs < wrongUntil -> Say.WRONG
            since != null && nowMs - since >= DARK_AFTER_MS -> Say.DARK
            else -> Say.LOOKING
        }
    }
}
