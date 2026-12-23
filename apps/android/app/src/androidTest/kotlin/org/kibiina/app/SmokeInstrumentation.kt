package org.kibiina.app

import android.app.Activity
import android.app.Instrumentation
import android.os.Bundle
import org.json.JSONObject
import org.kibiina.app.engine.Reply
import java.io.File
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

/**
 * The steps `scripts/android-emulator-test.sh` runs inside the app on an emulator, with nothing
 * but the platform: no test libraries. `step=make` makes a circle and a record, `step=check`
 * finds them again after the phone restarted.
 */
class SmokeInstrumentation : Instrumentation() {
    private lateinit var arguments: Bundle

    override fun onCreate(arguments: Bundle) {
        super.onCreate(arguments)
        this.arguments = arguments
        start()
    }

    override fun onStart() {
        // This thread starts before the app has finished starting: wait for that.
        waitForIdleSync()
        val out = Bundle()
        try {
            val app = KibiinaApp.of(targetContext)
            when (arguments.getString("step")) {
                "make" -> make(app)
                "check" -> check(app)
                else -> error("say -e step make or check")
            }
            finish(Activity.RESULT_OK, out)
        } catch (e: Throwable) {
            out.putString("failed", e.toString())
            synchronized(app().engineLog) { out.putString("engine_log", app().engineLog.takeLast(20).joinToString("\n")) }
            finish(Activity.RESULT_CANCELED, out)
        }
    }

    private fun app() = KibiinaApp.of(targetContext)

    private fun make(app: KibiinaApp) {
        ask(app, "circle.create", JSONObject().put("device_name", "Test phone").put("circle_name", "Test farm"))
        ask(app, "records.add", JSONObject().put("text", "Morning milk: 24 litres"))
        check(File(app.home, "device.key").readText().startsWith("kibiina-sealed-key-1")) { "the key file is not sealed" }
        val end = System.currentTimeMillis() + 30_000
        while (!app.hasCircle) {
            check(System.currentTimeMillis() < end) { "the app did not notice the circle" }
            Thread.sleep(200)
        }
        // Write what is waiting to be written before this process is ended.
        app.prefs.edit().commit()
    }

    private fun check(app: KibiinaApp) {
        check(app.hasCircle) { "the app forgot the circle" }
        val total = ask(app, "records.list").getInt("total")
        check(total == 1) { "records after the restart: $total" }
    }

    private fun ask(app: KibiinaApp, cmd: String, params: JSONObject = JSONObject()): JSONObject {
        val answer = CompletableFuture<Reply>()
        app.engine.request(cmd, params) { answer.complete(it) }
        return when (val r = answer.get(180, TimeUnit.SECONDS)) {
            is Reply.Ok -> r.result
            is Reply.Failed -> error("$cmd: ${r.error.code}")
        }
    }
}
