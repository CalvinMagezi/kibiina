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
import org.kibiina.app.logic.InviteFlow
import org.kibiina.app.logic.JoinFlow
import org.kibiina.app.logic.Task
import java.util.concurrent.Callable
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * The screens' flows against the fake engine, which replays the contract's scripted exchanges.
 * Everything runs on one thread, as it does on the phone's main thread.
 */
class FlowTest {
    private val main = Executors.newSingleThreadScheduledExecutor()
    private val scheduler = Executors.newSingleThreadScheduledExecutor()
    private var engine: Engine? = null

    @After
    fun tidy() {
        engine?.shutdown()
        scheduler.submit {}.get()
        scheduler.shutdown()
        main.shutdown()
    }

    private fun <T> onMain(run: () -> T): T = main.submit(Callable { run() }).get(30, TimeUnit.SECONDS)

    private fun until(what: String, done: () -> Boolean) {
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(60)
        while (!onMain(done)) {
            check(System.nanoTime() < end) { "timed out: $what" }
            Thread.sleep(20)
        }
    }

    private fun fake(scenario: String, events: (String, JSONObject) -> Unit = { _, _ -> }): Engine {
        val path = System.getenv("KIBIINA_FAKE_BIN")
        if (System.getenv("KIBIINA_REQUIRE_ENGINE") != null) check(!path.isNullOrEmpty()) { "KIBIINA_FAKE_BIN is not set" }
        assumeTrue("set KIBIINA_FAKE_BIN to run this test", !path.isNullOrEmpty())
        val made = Engine(
            launch = { ProcessBuilder(path!!, "--scenario", scenario).start() },
            secret = { Secret.Key("11".repeat(32)) },
            appVersion = "test",
            scheduler = scheduler,
            deliver = Executor { main.execute(it) },
            timing = Timing(retryMs = listOf(20, 40)),
        )
        made.observe(object : Engine.Observer {
            override fun onState(state: State, stopped: Stopped) {}

            override fun onEvent(name: String, params: JSONObject) = events(name, params)
        })
        made.start()
        engine = made
        return made
    }

    @Test
    fun joiningShowsTheNumberThenWaitsForTheOtherPerson() {
        var flow: JoinFlow? = null
        val engine = fake("join") { name, params -> flow?.onEvent(name, params) }
        val join = onMain { JoinFlow(engine).also { flow = it } }
        onMain { join.start("kibiina-example-ticket-not-real", "New phone") }
        until("both numbers are shown") { join.stage == JoinFlow.Stage.NUMBER }
        assertEquals("4829 1300 5521 0764", onMain { join.checkNumber })
        onMain { join.confirm(true) }
        until("the records arrive") { join.stage == JoinFlow.Stage.DONE }
        assertEquals("Example farm", onMain { join.circleName })
    }

    @Test
    fun aNumberThatDoesNotMatchAddsNobody() {
        var flow: JoinFlow? = null
        val engine = fake("join") { name, params -> flow?.onEvent(name, params) }
        val join = onMain { JoinFlow(engine).also { flow = it } }
        onMain { join.start("kibiina-example-ticket-not-real", "New phone") }
        until("both numbers are shown") { join.stage == JoinFlow.Stage.NUMBER }
        onMain { join.confirm(false) }
        assertEquals(JoinFlow.Stage.FAILED, onMain { join.stage })
        assertEquals("code.wrong_number", onMain { join.error?.code })
    }

    @Test
    fun aShownCodeWaitsForTheOtherPhoneThenAddsIt() {
        var flow: InviteFlow? = null
        val engine = fake("everyday") { name, params -> flow?.onEvent(name, params) }
        val invite = onMain { InviteFlow(engine).also { flow = it } }
        onMain { invite.start() }
        until("someone asks to come in") { invite.stage == InviteFlow.Stage.ASKED }
        assertEquals("4829 1300 5521 0764", onMain { invite.asked?.checkNumber })
        assertTrue(onMain { invite.qrRows.isNotEmpty() })
        onMain { invite.approve() }
        until("they are added") { invite.stage == InviteFlow.Stage.DONE }
    }

    @Test
    fun getSomeRecordsBackAndSaySo() {
        val engine = fake("restore")
        val task = onMain { Task(engine) }
        val steps = mutableListOf<String>()
        onMain {
            val words = org.json.JSONArray(List(8) { "able" })
            val params = JSONObject().put("words", words).put("source", "keeper").put("link", "kibiina-example-link-line-not-real")
            task.start("restore.start", params)
        }
        until("the restore ends") {
            task.progress.step?.let { if (it !in steps) steps.add(it) }
            !task.running
        }
        assertEquals(null, onMain { task.error })
        assertTrue(onMain { task.result != null })
    }

    @Test
    fun aRefusedCodeSaysWhy() {
        val engine = fake("trouble")
        val task = onMain { Task(engine) }
        val words = org.json.JSONArray(List(8) { "able" })
        onMain { task.start("restore.start", JSONObject().put("words", words).put("source", "folder").put("path", "/nowhere")) }
        until("the restore ends") { !task.running }
        assertTrue(onMain { task.error != null })
    }

    @Test
    fun theFakeAnswersTheQueriesTheScreensAsk() {
        val engine = fake("everyday")
        for (cmd in listOf("circle.status", "devices.list", "records.list", "files.list", "keeper.status", "settings.get", "doctor.run", "report.build", "circle.delete_preview")) {
            var reply: Reply? = null
            onMain { engine.request(cmd) { reply = it } }
            until("$cmd answers") { reply != null }
            assertTrue("$cmd failed: $reply", reply is Reply.Ok)
        }
    }
}
