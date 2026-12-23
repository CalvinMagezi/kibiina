package org.kibiina.app.engine

import org.json.JSONException
import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** The only protocol version this app speaks (`docs/app/ENGINE_CONTRACT.md`). */
const val PROTOCOL = 1

/** The longest line the contract allows, plus its newline. */
private const val MAX_LINE = 1024 * 1024 + 1

/** A code and its values, as the engine sends them. The app turns them into words. */
data class EngineError(val code: String, val params: JSONObject = JSONObject())

sealed class Reply {
    data class Ok(val result: JSONObject) : Reply()

    data class Failed(val error: EngineError) : Reply()
}

/**
 * One running engine process and the JSON lines to and from it. Callbacks come on the reading
 * thread. Request lines hold secrets (words, codes, keys), so nothing here logs what it sends.
 */
class EngineClient(private val process: Process, private val listener: Listener) {
    interface Listener {
        fun onEvent(name: String, params: JSONObject)

        /** A line of the engine's own log, from standard error. */
        fun onLog(line: String)

        /** The engine's output ended: the process is gone or going. Called once. */
        fun onClosed()
    }

    private class Call(val progress: ((JSONObject) -> Unit)?, val reply: (Reply) -> Unit)

    private val lock = Any()
    private var nextId = 1L
    private val pending = HashMap<Long, Call>()
    private var closed = false

    // Writes go on their own thread: a full pipe must never stop the screen.
    private val writer = Executors.newSingleThreadExecutor { r -> Thread(r, "engine-write").apply { isDaemon = true } }

    fun start() {
        thread(name = "engine-read", isDaemon = true) { read(process.inputStream) }
        thread(name = "engine-log", isDaemon = true) {
            try {
                process.errorStream.bufferedReader().forEachLine(listener::onLog)
            } catch (_: IOException) {
                // The process ended. Its output says so too.
            }
        }
    }

    /** Send a request. The reply comes once, on success, failure or the engine's end. */
    fun send(
        cmd: String,
        params: JSONObject = JSONObject(),
        progress: ((JSONObject) -> Unit)? = null,
        reply: (Reply) -> Unit,
    ): Long {
        val request = JSONObject().put("v", PROTOCOL).put("cmd", cmd).put("params", params)
        // Under the lock, so the writer is never asked for anything after it is shut down.
        synchronized(lock) {
            if (!closed) {
                val id = nextId++
                pending[id] = Call(progress, reply)
                val line = request.put("id", id).toString()
                writer.execute { write(line, id) }
                return id
            }
        }
        reply(Reply.Failed(EngineError("internal")))
        return -1
    }

    private fun write(line: String, id: Long) {
        try {
            val out = process.outputStream
            out.write(line.toByteArray(Charsets.UTF_8))
            out.write('\n'.code)
            out.flush()
        } catch (_: IOException) {
            take(id)?.reply?.invoke(Reply.Failed(EngineError("internal")))
        }
    }

    private fun take(id: Long): Call? = synchronized(lock) { pending.remove(id) }

    private fun read(stream: InputStream) {
        val input = BufferedInputStream(stream)
        val line = ByteArrayOutputStream()
        try {
            while (true) {
                val b = input.read()
                if (b < 0) break
                if (b == '\n'.code) {
                    handle(line.toString("UTF-8"))
                    line.reset()
                    continue
                }
                line.write(b)
                // An engine that talks past the limit is broken: stop it rather than fill memory.
                if (line.size() >= MAX_LINE) {
                    process.destroy()
                    break
                }
            }
        } catch (_: IOException) {
            // The process ended.
        }
        finish()
    }

    private fun handle(text: String) {
        val msg = try {
            JSONObject(text)
        } catch (_: JSONException) {
            listener.onLog("a line from the engine was not JSON")
            return
        }
        val event = msg.optString("event")
        if (event.isNotEmpty()) {
            val params = msg.optJSONObject("params") ?: JSONObject()
            if (event == "progress") {
                synchronized(lock) { pending[params.optLong("for", -1)] }?.progress?.invoke(params)
            } else {
                listener.onEvent(event, params)
            }
            return
        }
        val id = msg.optLong("re", -1)
        val call = take(id) ?: return
        if (msg.optBoolean("ok")) {
            call.reply(Reply.Ok(msg.optJSONObject("result") ?: JSONObject()))
        } else {
            val error = msg.optJSONObject("error")
            val code = error?.optString("code").orEmpty().ifEmpty { "internal" }
            call.reply(Reply.Failed(EngineError(code, error?.optJSONObject("params") ?: JSONObject())))
        }
    }

    private fun finish() {
        val left: List<Call>
        synchronized(lock) {
            if (closed) return
            closed = true
            left = pending.values.toList()
            pending.clear()
            writer.shutdown()
        }
        left.forEach { it.reply(Reply.Failed(EngineError("internal"))) }
        listener.onClosed()
    }

    /** Ask the engine to finish what it is writing and exit, and make sure it does. */
    fun shutdown(timeoutMs: Long) {
        send("engine.shutdown") {}
        synchronized(lock) {
            if (!closed) {
                writer.execute {
                    try {
                        // End of input is the second way the engine is told to go.
                        process.outputStream.close()
                    } catch (_: IOException) {
                    }
                }
            }
        }
        if (!process.waitFor(timeoutMs, TimeUnit.MILLISECONDS)) process.destroyForcibly()
    }

    fun kill() {
        process.destroyForcibly()
    }
}
