package org.kibiina.app.logic

/**
 * The app's words, from `apps/strings`. A key missing in the chosen language falls back to
 * English, and an unknown error code shows the words for `internal`.
 */
class Words(private val english: Map<String, String>, private val chosen: Map<String, String>) {
    operator fun get(key: String, vararg values: Pair<String, Any>): String {
        var text = chosen[key] ?: english[key] ?: return key
        for ((name, value) in values) text = text.replace("{$name}", value.toString())
        return text
    }

    fun has(key: String): Boolean = key in english

    /** The words for an engine error code, with its values. Sizes are written as sizes. */
    fun error(code: String, params: Map<String, Any> = emptyMap()): String {
        val key = if (has("error.$code")) "error.$code" else "error.internal"
        val values = params.map { (name, value) ->
            name to if (name.endsWith("bytes") && value is Number) size(value.toLong()) else value
        }
        return get(key, *values.toTypedArray())
    }

    companion object {
        fun size(bytes: Long): String = when {
            bytes < 1_000_000 -> "${(bytes + 999) / 1000} KB"
            bytes < 1_000_000_000 -> oneDecimal(bytes / 1e6) + " MB"
            else -> oneDecimal(bytes / 1e9) + " GB"
        }

        private fun oneDecimal(n: Double): String {
            val tenths = Math.round(n * 10)
            return if (tenths % 10 == 0L) "${tenths / 10}" else "${tenths / 10}.${tenths % 10}"
        }
    }
}
