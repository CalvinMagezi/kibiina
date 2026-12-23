package org.kibiina.app.engine

import org.json.JSONObject

/**
 * Sends one command and hears its reply, on the thread the app draws on. [Engine] is one; the
 * flows in `logic/` take this so that they can be tested against the fake engine.
 */
interface Asker {
    fun request(
        cmd: String,
        params: JSONObject = JSONObject(),
        progress: ((JSONObject) -> Unit)? = null,
        reply: (Reply) -> Unit,
    )
}
