package org.kibiina.app

import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.kibiina.app.engine.Engine
import org.kibiina.app.engine.Reply
import org.kibiina.app.engine.Secret
import org.kibiina.app.engine.State
import org.kibiina.app.engine.Stopped
import org.kibiina.app.engine.Timing
import java.io.File
import java.nio.file.Files
import java.util.Collections
import java.util.concurrent.CompletableFuture
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/** A built engine named by the environment, or a skipped test (a failed one in CI). */
private fun program(variable: String): String {
    val path = System.getenv(variable)
    if (System.getenv("KIBIINA_REQUIRE_ENGINE") != null) check(!path.isNullOrEmpty()) { "$variable is not set" }
    assumeTrue("set $variable to run this test", !path.isNullOrEmpty())
    return path!!
}

private class Watch : Engine.Observer {
    val states = Collections.synchronizedList(mutableListOf<Pair<State, Stopped>>())
    val events = Collections.synchronizedList(mutableListOf<String>())

    @Volatile var restarts = 0

    override fun onState(state: State, stopped: Stopped) {
        states.add(state to stopped)
    }

    override fun onEvent(name: String, params: JSONObject) {
        events.add(name)
    }

    override fun onRestarted() {
        restarts++
    }
}

private fun until(what: String, done: () -> Boolean) {
    val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(60)
    while (!done()) {
        check(System.nanoTime() < end) { "timed out: $what" }
        Thread.sleep(20)
    }
}

private fun Engine.ask(cmd: String, params: JSONObject = JSONObject()): Reply {
    val answer = CompletableFuture<Reply>()
    request(cmd, params) { answer.complete(it) }
    return answer.get(120, TimeUnit.SECONDS)
}

private fun Reply.ok(): JSONObject = when (this) {
    is Reply.Ok -> result
    is Reply.Failed -> error("failed: ${error.code} ${error.params}")
}

private val quick = Timing(retryMs = listOf(20, 40), readyMs = 2_000)

class EngineTest {
    private val scheduler = Executors.newSingleThreadScheduledExecutor()
    private val direct = Executor { it.run() }
    private val folder = Files.createTempDirectory("kibiina-app").toFile()
    private val engines = mutableListOf<Engine>()
    private val processes = Collections.synchronizedList(mutableListOf<Process>())
    private val key = "11".repeat(32)

    @After
    fun tidy() {
        engines.forEach { it.shutdown() }
        scheduler.submit {}.get()
        scheduler.shutdown()
        processes.forEach { it.destroyForcibly() }
        folder.deleteRecursively()
    }

    private fun engine(
        secret: () -> Secret = { Secret.Key(key) },
        timing: Timing = quick,
        appBuild: Long = 0,
        command: () -> List<String>,
    ): Pair<Engine, Watch> {
        val engine = Engine(
            launch = { ProcessBuilder(command()).start().also(processes::add) },
            secret = secret,
            appVersion = "test",
            appBuild = appBuild,
            scheduler = scheduler,
            deliver = direct,
            timing = timing,
        )
        engines.add(engine)
        val watch = Watch()
        engine.observe(watch)
        return engine to watch
    }

    private fun real(home: File, secret: () -> Secret = { Secret.Key(key) }): Pair<Engine, Watch> {
        val bin = program("KIBIINA_BIN")
        return engine(secret, timing = Timing(retryMs = listOf(20, 40))) { listOf(bin, "engine", "run", "--home", home.path) }
    }

    @Test
    fun aCircleIsMadeKeptAndComesBackAfterTheEngineDies() {
        val home = File(folder, "home")
        val (engine, watch) = real(home)
        engine.start()
        assertEquals(false, engine.ask("circle.status").ok().getBoolean("has_circle"))
        val made = engine.ask(
            "circle.create",
            JSONObject().put("device_name", "Test phone").put("circle_name", "Test farm"),
        ).ok()
        assertEquals(8, made.getJSONArray("words").length())
        // The engine sealed this device's secrets with the phone's key.
        assertTrue(File(home, "device.key").readText().startsWith("kibiina-sealed-key-1"))
        engine.ask("records.add", JSONObject().put("text", "Morning milk: 24 litres")).ok()
        assertTrue("status.changed" in watch.events)

        processes.last().destroyForcibly()
        until("the engine is started again") { watch.restarts == 1 && engine.state == State.READY }
        assertEquals(1, engine.ask("records.list").ok().getInt("total"))
        assertTrue(engine.hello!!.getBoolean("has_circle"))
    }

    @Test
    fun theWrongKeyStopsTheEngineAndSaysSo() {
        val home = File(folder, "home")
        val (first, _) = real(home)
        first.start()
        first.ask("circle.create", JSONObject().put("device_name", "Test phone").put("circle_name", "Test farm")).ok()
        first.shutdown()
        until("the first engine left") { first.state == State.OFF }

        val (second, _) = real(home) { Secret.Key("22".repeat(32)) }
        second.start()
        until("the wrong key is refused") { second.state == State.STOPPED }
        assertEquals(Stopped.KEY, second.stopped)
        assertEquals("engine.bad_key", (second.ask("circle.status") as Reply.Failed).error.code)
    }

    @Test
    fun aRecordWrittenJustBeforeClosingIsKept() {
        val home = File(folder, "home")
        val (engine, _) = real(home)
        engine.start()
        engine.ask("circle.create", JSONObject().put("device_name", "Test phone").put("circle_name", "Test farm")).ok()
        engine.request("records.add", JSONObject().put("text", "Last thing before closing")) {}
        engine.shutdown()
        until("the engine left") { !processes.last().isAlive }
        val (again, _) = real(home)
        assertEquals(1, again.ask("records.list").ok().getInt("total"))
    }

    @Test
    fun aBuildWithNoPublisherNeverOffersAnUpdate() {
        val bin = program("KIBIINA_BIN")
        val home = File(folder, "home")
        val (engine, _) = engine(appBuild = 7) { listOf(bin, "engine", "run", "--home", home.path) }
        engine.start()
        val said = engine.ask("update.status").ok()
        assertEquals("off", said.getString("state"))
        assertEquals(7L, said.getLong("build"))
    }

    @Test
    fun theFakeEngineAnswersAndReportsProgress() {
        val fake = program("KIBIINA_FAKE_BIN")
        val (engine, watch) = engine { listOf(fake, "--scenario", "everyday") }
        val steps = Collections.synchronizedList(mutableListOf<String>())
        val answer = CompletableFuture<Reply>()
        engine.request("words.test", JSONObject().put("words", org.json.JSONArray(List(8) { "able" })), { steps.add(it.getString("step")) }) {
            answer.complete(it)
        }
        assertEquals(true, answer.get(60, TimeUnit.SECONDS).ok().getBoolean("passed"))
        assertEquals(listOf("fetch", "check"), steps.toList())
        assertTrue(watch.states.any { it.first == State.READY })
    }

    @Test
    fun anEngineThatKeepsDyingIsLeftStoppedUntilAskedAgain() {
        val (engine, _) = engine { listOf("sh", "-c", "exit 1") }
        val waiting = CompletableFuture<Reply>()
        engine.request("circle.status") { waiting.complete(it) }
        assertEquals("internal", (waiting.get(30, TimeUnit.SECONDS) as Reply.Failed).error.code)
        assertEquals(State.STOPPED, engine.state)
        assertEquals(Stopped.CRASHING, engine.stopped)
        assertEquals(3, processes.size)
        engine.startAgain()
        until("it tried again") { processes.size >= 6 && engine.state == State.STOPPED }
    }

    @Test
    fun anEngineThatSaysNothingIsStopped() {
        val (engine, _) = engine(timing = Timing(retryMs = listOf(10), readyMs = 100, failures = 2)) {
            listOf("sleep", "30")
        }
        engine.start()
        until("silent engines are given up on") { engine.state == State.STOPPED }
        // Killing does not wait: give each one a moment to go. They would sleep for 30 s.
        assertTrue(processes.all { it.waitFor(5, TimeUnit.SECONDS) })
    }

    @Test
    fun anotherProtocolIsNotTalkedTo() {
        val (engine, _) = engine {
            listOf("sh", "-c", "echo '{\"v\":2,\"event\":\"engine.ready\",\"params\":{\"protocol\":2}}'; cat >/dev/null")
        }
        engine.start()
        until("the version is refused") { engine.state == State.STOPPED }
        assertEquals(Stopped.VERSION, engine.stopped)
    }

    @Test
    fun aLostKeyNeverStartsTheEngine() {
        val (engine, _) = engine(secret = { Secret.Lost }) { listOf("sh", "-c", "cat >/dev/null") }
        engine.start()
        until("stopped") { engine.state == State.STOPPED }
        assertEquals(Stopped.KEY, engine.stopped)
        assertTrue(processes.isEmpty())
    }

    @Test
    fun aLineWithoutEndIsNotHeld() {
        val (engine, _) = engine(timing = Timing(retryMs = listOf(10), failures = 1)) {
            listOf("sh", "-c", "yes x | tr -d '\\n'")
        }
        engine.start()
        until("the flood is cut off") { engine.state == State.STOPPED }
    }
}
