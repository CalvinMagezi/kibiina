package org.kibiina.app

import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.kibiina.app.engine.Engine
import org.kibiina.app.engine.Reply
import org.kibiina.app.engine.Secret
import org.kibiina.app.engine.State
import org.kibiina.app.engine.Stopped
import org.kibiina.app.logic.InviteFlow
import org.kibiina.app.logic.JoinFlow
import org.kibiina.app.logic.QrRead
import org.kibiina.app.logic.ScanKind
import org.kibiina.app.logic.ScanWatch
import org.kibiina.app.logic.light
import java.nio.file.Files
import java.util.concurrent.Callable
import java.util.concurrent.CompletableFuture
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/** A grey frame as a camera would hand it over, with the code a little off and turned. */
private class Frame(rows: List<String>, turns: Int, private val dot: Int = 6) {
    val width = 640
    val height = 480

    /** Cameras often pad each row. */
    val stride = 704
    val grey = ByteArray(stride * (height - 1) + width) { 0xc8.toByte() }

    init {
        val n = rows.size
        val left = (width - n * dot) / 2 + 7
        val top = (height - n * dot) / 2 - 5
        check(n * dot + 2 * 4 * dot <= height) { "the code does not fit the frame" }
        for (y in -4 * dot until (n + 4) * dot) {
            for (x in -4 * dot until (n + 4) * dot) {
                var mx = Math.floorDiv(x, dot)
                var my = Math.floorDiv(y, dot)
                repeat(turns) { mx = my.also { my = n - 1 - mx } }
                val dark = mx in 0 until n && my in 0 until n && rows[my][mx] == '1'
                // Not quite black and white, with a little grain.
                val value = (if (dark) 40 else 210) + (x * 7 + y * 13).mod(17) - 8
                val px = left + x
                val py = top + y
                if (px in 0 until width && py in 0 until height) grey[py * stride + px] = value.toByte()
            }
        }
    }

    fun read(with: QrRead = QrRead()) = with.read(grey, stride, width, height)
}

class ScanTest {
    private val main = Executors.newSingleThreadScheduledExecutor()
    private val scheduler = Executors.newSingleThreadScheduledExecutor()
    private val folder = Files.createTempDirectory("kibiina-scan").toFile()
    private val engines = mutableListOf<Engine>()

    @After
    fun tidy() {
        engines.forEach { it.shutdown() }
        scheduler.submit {}.get()
        scheduler.shutdown()
        main.shutdown()
        folder.deleteRecursively()
    }

    @Test
    fun aFrameWithNoCodeReadsNothing() {
        val reader = QrRead()
        val blank = ByteArray(640 * 480) { 120 }
        assertNull(reader.read(blank, 640, 640, 480))
        val noise = ByteArray(640 * 480) { (it * 7919 % 251).toByte() }
        assertNull(reader.read(noise, 640, 640, 480))
        // Too small to hold anything must not stop the camera.
        assertNull(reader.read(ByteArray(4), 2, 2, 2))
        assertEquals(120, light(blank, 640, 640, 480))
    }

    @Test
    fun onlyTheWantedKindOfCodeIsTaken() {
        val pair = ScanWatch(ScanKind.PAIR)
        assertEquals(ScanWatch.Say.LOOKING, pair.frame(null, 120, 0))
        assertEquals(ScanWatch.Say.WRONG, pair.frame("https://example.com/", 120, 100))
        // The words stay long enough to be read.
        assertEquals(ScanWatch.Say.WRONG, pair.frame(null, 120, 2_000))
        assertEquals(ScanWatch.Say.LOOKING, pair.frame(null, 120, 3_200))
        assertEquals(ScanWatch.Say.WRONG, pair.frame("khub://v2/example", 120, 4_000))
        assertEquals(ScanWatch.Say.FOUND, pair.frame("KIB1-PAIR-AEBAGBAF", 120, 5_000))
        val keeper = ScanWatch(ScanKind.KEEPER)
        assertEquals(ScanWatch.Say.WRONG, keeper.frame("KIB1-PAIR-AEBAGBAF", 120, 0))
        assertEquals(ScanWatch.Say.FOUND, keeper.frame("khub://v2/example", 120, 100))
    }

    @Test
    fun darknessIsSaidOnlyAfterFiveSeconds() {
        val watch = ScanWatch(ScanKind.PAIR)
        assertEquals(ScanWatch.Say.LOOKING, watch.frame(null, 10, 1_000))
        assertEquals(ScanWatch.Say.LOOKING, watch.frame(null, 10, 5_900))
        assertEquals(ScanWatch.Say.DARK, watch.frame(null, 10, 6_000))
        assertEquals(ScanWatch.Say.LOOKING, watch.frame(null, 90, 6_100))
        assertEquals(ScanWatch.Say.LOOKING, watch.frame(null, 10, 6_200))
    }

    // ---- two real engines, no typing ----

    private fun <T> onMain(run: () -> T): T = main.submit(Callable { run() }).get(30, TimeUnit.SECONDS)

    private fun until(what: String, done: () -> Boolean) {
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(90)
        while (!onMain(done)) {
            check(System.nanoTime() < end) { "timed out: $what" }
            Thread.sleep(20)
        }
    }

    private fun engine(name: String, events: (String, JSONObject) -> Unit): Engine {
        val path = System.getenv("KIBIINA_BIN")
        if (System.getenv("KIBIINA_REQUIRE_ENGINE") != null) check(!path.isNullOrEmpty()) { "KIBIINA_BIN is not set" }
        assumeTrue("set KIBIINA_BIN to run this test", !path.isNullOrEmpty())
        val home = folder.resolve(name).path
        val made = Engine(
            launch = { ProcessBuilder(path!!, "engine", "run", "--home", home).start() },
            secret = { Secret.Key("11".repeat(32)) },
            appVersion = "test",
            scheduler = scheduler,
            deliver = Executor { main.execute(it) },
        )
        made.observe(object : Engine.Observer {
            override fun onState(state: State, stopped: Stopped) {}

            override fun onEvent(name: String, params: JSONObject) = events(name, params)
        })
        made.start()
        engines.add(made)
        return made
    }

    private fun Engine.ok(cmd: String, params: JSONObject): JSONObject {
        val answer = CompletableFuture<Reply>()
        onMain { request(cmd, params) { answer.complete(it) } }
        return when (val r = answer.get(90, TimeUnit.SECONDS)) {
            is Reply.Ok -> r.result
            is Reply.Failed -> error("$cmd: ${r.error.code}")
        }
    }

    /**
     * The whole road of adding a phone, with the picture standing in for the two screens and the
     * camera: the code one engine draws is read from a frame, and that text joins the other.
     * The engines meet over this computer's own network address.
     */
    @Test
    fun aCodeReadByTheCameraAddsThePhone() {
        var inviting: InviteFlow? = null
        var joining: JoinFlow? = null
        val old = engine("old") { name, params -> inviting?.onEvent(name, params) }
        val new = engine("new") { name, params -> joining?.onEvent(name, params) }
        old.ok("circle.create", JSONObject().put("device_name", "Old phone").put("circle_name", "Test farm"))
        val invite = onMain { InviteFlow(old).also { inviting = it } }
        val join = onMain { JoinFlow(new).also { joining = it } }

        onMain { invite.start() }
        until("the code is on screen") { invite.stage == InviteFlow.Stage.SHOWING }
        val rows = onMain { invite.qrRows }
        // Seen the right way up and on its side.
        val reader = QrRead()
        val scanned = Frame(rows, 0).read(reader)
        assertNotNull("the camera reads the code", scanned)
        assertEquals(scanned, Frame(rows, 1).read(reader))
        assertEquals(ScanWatch.Say.FOUND, ScanWatch(ScanKind.PAIR).frame(scanned, 120, 0))

        onMain { join.start(scanned!!, "New phone") }
        until("both sides show a number") {
            join.stage == JoinFlow.Stage.NUMBER && invite.stage == InviteFlow.Stage.ASKED
        }
        assertEquals(onMain { invite.asked?.checkNumber }, onMain { join.checkNumber })
        onMain {
            join.confirm(true)
            invite.approve()
        }
        until("the new phone is in") { join.stage == JoinFlow.Stage.DONE && invite.stage == InviteFlow.Stage.DONE }
        assertEquals("Test farm", onMain { join.circleName })
    }
}
