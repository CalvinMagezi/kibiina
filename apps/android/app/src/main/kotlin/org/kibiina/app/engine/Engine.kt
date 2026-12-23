package org.kibiina.app.engine

import org.json.JSONObject
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.Executor
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit

/** The key that seals this device's secrets (`engine.unlock`), or why there is none. */
sealed class Secret {
    data class Key(val hex: String) : Secret()

    /** This phone has no working key store. The secrets stay in the app's private files. */
    data object Unsealed : Secret()

    /** The secrets are sealed and the key that opens them is gone. Only the words bring them back. */
    data object Lost : Secret()
}

enum class State { OFF, STARTING, READY, RESTARTING, STOPPED }

/** Why the engine is not running and will not be started again by itself. */
enum class Stopped { NONE, CRASHING, KEY, VERSION }

/** How the supervisor waits. Tests pass short values. */
data class Timing(
    /** Waits before the next start, one per failure in the window. */
    val retryMs: List<Long> = listOf(1_000, 5_000),
    /** After this many failures inside the window the engine stays stopped. */
    val failures: Int = 3,
    val windowMs: Long = 10 * 60_000,
    /** An engine that says nothing for this long is taken for dead. */
    val readyMs: Long = 30_000,
    val shutdownMs: Long = 10_000,
)

/**
 * Keeps one engine running: starts it, unlocks it, tells it what the phone is doing, and starts
 * it again when it dies. Android kills child processes under memory pressure, so dying is normal.
 *
 * Every method may be called from any thread. Observers and replies come on [deliver].
 */
class Engine(
    private val launch: () -> Process,
    private val secret: () -> Secret,
    private val appVersion: String,
    /** This build's number, so the engine can offer only newer ones (ADR-0057). 0 says nothing. */
    private val appBuild: Long = 0,
    private val scheduler: ScheduledExecutorService,
    private val deliver: Executor,
    private val timing: Timing = Timing(),
    private val clock: () -> Long = { System.nanoTime() / 1_000_000 },
    private val log: (String) -> Unit = {},
) : Asker {
    interface Observer {
        fun onState(state: State, stopped: Stopped) {}

        fun onEvent(name: String, params: JSONObject) {}

        /** The engine died and is running again (`attention.engine_restarted`). */
        fun onRestarted() {}
    }

    private class Waiting(
        val cmd: String,
        val params: JSONObject,
        val progress: ((JSONObject) -> Unit)?,
        val reply: (Reply) -> Unit,
    )

    private val observers = CopyOnWriteArrayList<Observer>()
    private val queue = ArrayDeque<Waiting>()
    private val failures = ArrayDeque<Long>()
    private var client: EngineClient? = null
    private var generation = 0
    private var readyTimer: ScheduledFuture<*>? = null
    private var retry: ScheduledFuture<*>? = null
    private var crashed = false
    private var hostState: JSONObject? = null

    @Volatile var state = State.OFF
        private set

    @Volatile var stopped = Stopped.NONE
        private set

    /** What `engine.hello` said the last time the engine was ready. */
    @Volatile var hello: JSONObject? = null
        private set

    fun observe(observer: Observer) {
        observers.add(observer)
        deliver.execute { observer.onState(state, stopped) }
    }

    fun forget(observer: Observer) {
        observers.remove(observer)
    }

    /** Start the engine if it is not running. A stopped one stays stopped until [startAgain]. */
    fun start() = post { if (state == State.OFF) launchNow() }

    /** The person asked, or enough time has passed: forget the failures and try once more. */
    fun startAgain() = post {
        if (state == State.STOPPED) {
            failures.clear()
            launchNow()
        }
    }

    /** Stop the engine, letting it finish what it is writing. */
    fun shutdown() = post {
        retry?.cancel(false)
        readyTimer?.cancel(false)
        generation++
        val old = client
        client = null
        failQueue("cancelled")
        setState(State.OFF)
        old?.shutdown(timing.shutdownMs)
    }

    override fun request(
        cmd: String,
        params: JSONObject,
        progress: ((JSONObject) -> Unit)?,
        reply: (Reply) -> Unit,
    ) = post {
        val waiting = Waiting(cmd, params, progress, reply)
        when (state) {
            State.READY -> send(waiting)
            State.STOPPED -> answer(reply, Reply.Failed(EngineError(stoppedCode())))
            State.OFF -> {
                queue.add(waiting)
                launchNow()
            }
            // Not sent yet, so sending it later cannot do it twice.
            State.STARTING, State.RESTARTING -> queue.add(waiting)
        }
    }

    /** What the phone is doing (`host.state`). Kept, and sent again after every start. */
    fun setHostState(params: JSONObject) = post {
        hostState = params
        if (state == State.READY) client?.send("host.state", params) {}
    }

    private fun post(block: () -> Unit) {
        scheduler.execute(block)
    }

    private fun stoppedCode() = if (stopped == Stopped.KEY) "engine.bad_key" else "internal"

    private fun setState(next: State, why: Stopped = Stopped.NONE) {
        state = next
        stopped = why
        deliver.execute { observers.forEach { it.onState(next, why) } }
    }

    private fun launchNow() {
        retry?.cancel(false)
        val mine = ++generation
        setState(if (crashed) State.RESTARTING else State.STARTING)
        val key = try {
            secret()
        } catch (e: Exception) {
            log("the key store failed: ${e.javaClass.simpleName}")
            Secret.Lost
        }
        if (key == Secret.Lost) {
            giveUp(Stopped.KEY)
            return
        }
        val process = try {
            launch()
        } catch (e: Exception) {
            log("the engine did not start: ${e.message}")
            failed()
            return
        }
        val c = EngineClient(
            process,
            object : EngineClient.Listener {
                override fun onEvent(name: String, params: JSONObject) = post {
                    if (mine != generation) return@post
                    if (name == "engine.ready") {
                        ready(mine, key, params)
                    } else {
                        deliver.execute { observers.forEach { it.onEvent(name, params) } }
                    }
                }

                override fun onLog(line: String) = log(line)

                override fun onClosed() = post {
                    if (mine == generation) failed()
                }
            },
        )
        client = c
        c.start()
        readyTimer = scheduler.schedule({ if (mine == generation && state != State.READY) c.kill() }, timing.readyMs, TimeUnit.MILLISECONDS)
    }

    private fun ready(mine: Int, key: Secret, params: JSONObject) {
        val c = client ?: return
        if (params.optInt("protocol") != PROTOCOL) {
            giveUp(Stopped.VERSION)
            return
        }
        if (key is Secret.Key) {
            c.send("engine.unlock", JSONObject().put("wrap_key", key.hex)) { r -> post { unlocked(mine, r) } }
        } else {
            greet(mine)
        }
    }

    private fun unlocked(mine: Int, reply: Reply) {
        if (mine != generation) return
        val code = (reply as? Reply.Failed)?.error?.code
        when (code) {
            "engine.bad_key" -> giveUp(Stopped.KEY)
            // An engine from before still holds the folder: end this one and wait.
            "home.in_use" -> client?.kill()
            // Anything else (a damaged home) is for the screens to say. The engine can still talk.
            else -> greet(mine)
        }
    }

    private fun greet(mine: Int) {
        val params = JSONObject().put("protocol", PROTOCOL).put("app_version", appVersion)
        if (appBuild > 0) params.put("app_kind", "android").put("app_build", appBuild)
        client?.send("engine.hello", params) { r ->
            post {
                if (mine != generation) return@post
                when {
                    r is Reply.Ok -> open(r.result)
                    (r as Reply.Failed).error.code == "protocol.unsupported" -> giveUp(Stopped.VERSION)
                    else -> client?.kill()
                }
            }
        }
    }

    private fun open(said: JSONObject) {
        readyTimer?.cancel(false)
        hello = said
        hostState?.let { client?.send("host.state", it) {} }
        val restarted = crashed
        crashed = false
        setState(State.READY)
        while (queue.isNotEmpty()) send(queue.removeFirst())
        if (restarted) deliver.execute { observers.forEach { it.onRestarted() } }
    }

    private fun send(w: Waiting) {
        val progress = w.progress?.let { p -> { params: JSONObject -> deliver.execute { p(params) } } }
        client?.send(w.cmd, w.params, progress) { r -> answer(w.reply, r) }
            ?: answer(w.reply, Reply.Failed(EngineError("internal")))
    }

    private fun answer(reply: (Reply) -> Unit, r: Reply) = deliver.execute { reply(r) }

    private fun failQueue(code: String) {
        while (queue.isNotEmpty()) answer(queue.removeFirst().reply, Reply.Failed(EngineError(code)))
    }

    private fun failed() {
        readyTimer?.cancel(false)
        generation++
        client?.kill()
        client = null
        crashed = true
        val now = clock()
        failures.addLast(now)
        while (failures.isNotEmpty() && now - failures.first() > timing.windowMs) failures.removeFirst()
        if (failures.size >= timing.failures) {
            giveUp(Stopped.CRASHING)
            return
        }
        setState(State.RESTARTING)
        val wait = timing.retryMs[minOf(failures.size - 1, timing.retryMs.lastIndex)]
        retry = scheduler.schedule({ if (state == State.RESTARTING) launchNow() }, wait, TimeUnit.MILLISECONDS)
    }

    private fun giveUp(why: Stopped) {
        readyTimer?.cancel(false)
        retry?.cancel(false)
        generation++
        client?.kill()
        client = null
        crashed = true
        setState(State.STOPPED, why)
        failQueue(stoppedCode())
    }
}
