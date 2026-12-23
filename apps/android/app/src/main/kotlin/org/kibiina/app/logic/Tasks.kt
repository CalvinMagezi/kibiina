package org.kibiina.app.logic

import org.json.JSONObject
import org.kibiina.app.engine.Asker
import org.kibiina.app.engine.EngineError
import org.kibiina.app.engine.Reply

/** Where a long command is, from its `progress` events. */
data class Progress(
    val step: String? = null,
    val done: Long? = null,
    val total: Long? = null,
    val bytes: Long = 0,
    /** The id of the request the progress is for, so that it can be cancelled. */
    val request: Long? = null,
) {
    fun take(p: JSONObject) = Progress(
        step = p.optString("step").ifEmpty { step },
        done = p.longOrNull("done"),
        total = p.longOrNull("total"),
        bytes = p.longOrNull("bytes") ?: bytes,
        request = p.longOrNull("for") ?: request,
    )
}

fun JSONObject.longOrNull(name: String): Long? = if (has(name) && !isNull(name)) optLong(name) else null

fun JSONObject.stringOrNull(name: String): String? = if (has(name) && !isNull(name)) optString(name) else null

/**
 * One long command that goes on when its screen is left: getting records back, fetching files,
 * checking words. [changed] is called on every step and at the end.
 */
class Task(private val asker: Asker, private val changed: () -> Unit = {}) {
    var running = false
        private set
    var progress = Progress()
        private set
    var result: JSONObject? = null
        private set
    var error: EngineError? = null
        private set
    private var cancelWanted = false

    /** Which run this is, so that a reply to one that was forgotten changes nothing. */
    private var run = 0

    fun start(cmd: String, params: JSONObject = JSONObject(), then: (Reply) -> Unit = {}) {
        if (running) return
        running = true
        cancelWanted = false
        progress = Progress()
        result = null
        error = null
        val mine = ++run
        changed()
        asker.request(cmd, params, { p ->
            if (mine != run) return@request
            progress = progress.take(p)
            if (cancelWanted) sendCancel()
            changed()
        }) { r ->
            if (mine != run) return@request
            running = false
            when (r) {
                is Reply.Ok -> result = r.result
                is Reply.Failed -> error = r.error
            }
            then(r)
            changed()
        }
    }

    /** Ask the engine to stop. Before its first progress there is no id yet, so it is kept. */
    fun cancel() {
        if (!running) return
        cancelWanted = true
        sendCancel()
    }

    private fun sendCancel() {
        val id = progress.request ?: return
        cancelWanted = false
        asker.request("engine.cancel", JSONObject().put("target", id)) {}
    }

    /** Forget the last run, so a screen starts clean. */
    fun clear() {
        run++
        running = false
        cancelWanted = false
        progress = Progress()
        result = null
        error = null
    }
}
