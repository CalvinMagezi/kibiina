package org.kibiina.app

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.os.Bundle
import org.json.JSONObject
import org.kibiina.app.engine.Reply
import org.kibiina.app.files.shrinkPicture
import org.kibiina.app.files.thumbnail
import org.kibiina.app.files.tinyCopy
import org.kibiina.app.logic.MAX_THUMB_BYTES
import org.kibiina.app.logic.Device
import org.kibiina.app.logic.Installed
import org.kibiina.app.logic.Record
import org.kibiina.app.logic.ScanKind
import org.kibiina.app.screens.*
import org.kibiina.app.system.Install
import org.kibiina.app.ui.Screen
import java.io.File
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

/**
 * The steps `scripts/android-emulator-test.sh` runs inside the app on an emulator, with nothing
 * but the platform: no test libraries. `step=make` makes a circle and a record, `step=check`
 * finds them again after the phone restarted. `step=scan` opens the camera. `step=walk` draws every screen on a real Android,
 * so that one that cannot be drawn fails here; `-e shots 1` also saves a picture of each.
 * `step=add_app` takes the signed app the test script left in the cache, adds it to the circle
 * and installs it, so that the script can then open it as a person would (ADR-0058).
 * `step=install -e version N` hands `cache/next.apk`, build N, to Android's installer.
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
                "walk" -> walk(app)
                "photo" -> photo(app)
                "add_app" -> addApp(app)
                "scan" -> scan()
                "install" -> install(app)
                else -> error("say -e step make, check, walk, photo, add_app, scan or install")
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

    /** A picture as a camera would leave it goes on a record and comes back whole. */
    private fun photo(app: KibiinaApp) {
        val shot = File(app.cacheDir, "shot.png")
        val camera = Bitmap.createBitmap(3000, 2000, Bitmap.Config.ARGB_8888)
        for (x in 0 until camera.width step 4) {
            for (y in 0 until camera.height step 4) camera.setPixel(x, y, -0x1000000 or (x * 31 + y * 17))
        }
        shot.outputStream().use { camera.compress(Bitmap.CompressFormat.PNG, 100, it) }
        camera.recycle()
        val picture = shrinkPicture(app, Uri.fromFile(shot))
        val tiny = tinyCopy(picture)
        check(tiny.length() <= MAX_THUMB_BYTES) { "the tiny copy is ${tiny.length()} bytes" }
        ask(
            app, "records.add",
            JSONObject().put("text", "Cow 4 has a cut").put("photo_path", picture.path).put("thumb_path", tiny.path),
        )
        val record = ask(app, "records.list", JSONObject().put("query", "Cow 4 has")).getJSONArray("records").getJSONObject(0)
        check(thumbnail(record.getString("photo_path"), 200) != null) { "the tiny picture does not open" }
        val whole = ask(app, "records.photo", JSONObject().put("id", record.getString("id"))).getString("path")
        check(File(whole).readBytes().contentEquals(picture.readBytes())) { "the picture came back different" }
    }

    private fun addApp(app: KibiinaApp) {
        app.chooseLanguage("en")
        Setup.set(app, Setup.DONE)
        val file = File(app.cacheDir, "test-app.kibapp")
        val added = ask(app, "apps.add_file", JSONObject().put("path", file.path))
        val name = added.getString("app")
        ask(app, "apps.install", JSONObject().put("app", name).put("pin", added.getString("publisher")))
        app.addedApps = listOf(name)
        app.prefs.edit().commit()
    }

    /** Android ends this process when it replaces the app, so returning means it did not. */
    private fun install(app: KibiinaApp) {
        val version = requireNotNull(arguments.getString("version")).toLong()
        var refused: Installed? = null
        app.onMain { Install.start(app, File(app.cacheDir, "next.apk"), version) { refused = it } }
        val end = System.currentTimeMillis() + 300_000
        while (System.currentTimeMillis() < end) {
            val said = refused ?: app.installOutcome
            check(said == null || said == Installed.ASK) { "not installed: $said" }
            Thread.sleep(500)
        }
        error("not installed in time")
    }

    private fun walk(app: KibiinaApp) {
        app.chooseLanguage(arguments.getString("language") ?: "en")
        Setup.set(app, Setup.DONE)
        val open = Intent(targetContext, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val activity = startActivitySync(open) as MainActivity
        val shots = arguments.getString("shots") != null
        val folder = File(app.filesDir, "shots")
        folder.deleteRecursively()
        folder.mkdirs()
        val end = System.currentTimeMillis() + 60_000
        while (app.nav.status == null || app.nav.stack.isEmpty()) {
            check(System.currentTimeMillis() < end) { "the first screen never came" }
            Thread.sleep(200)
        }
        val record = Record("e1", "d1", "Test phone", System.currentTimeMillis(), "app.note", "Morning milk", null)
        val device = Device("d2", "Office laptop", "writer", false, false, null, "office")
        val screens: List<Pair<String, () -> Screen>> = listOf(
            "welcome" to { WelcomeScreen() },
            "name_device" to { NameDeviceScreen {} },
            "name_circle" to { NameCircleScreen("Test phone") },
            "words_show" to { WordsShowScreen {} },
            "words_check" to { WordsCheckScreen({}, {}) },
            "place" to { PlaceScreen(null) {} },
            "keep_running" to { KeepRunningScreen {} },
            "language" to { LanguageScreen(fromMore = true) },
            "join" to { JoinScreen("Test phone") },
            "join_file" to { JoinFileScreen("Test phone") },
            "restore_words" to { RestoreWordsScreen("Test phone") },
            "restore_from" to { RestoreFromScreen(List(8) { "able" }, null) },
            "home" to { HomeScreen() },
            "apps" to { AppsScreen() },
            "app" to { AppScreen("milk-log") },
            "problems" to { ProblemsScreen() },
            "records" to { RecordsScreen() },
            "person_filter" to { PersonFilterScreen(listOf(device), null) {} },
            "record" to { RecordScreen(record) },
            "add_note" to { AddNoteScreen(null) },
            "correct_note" to { AddNoteScreen(record) },
            "add_photo" to { AddPhotoScreen() },
            "files" to { FilesScreen() },
            "free_space" to { FreeSpaceScreen() },
            "sweep" to { SweepScreen() },
            "people" to { PeopleScreen() },
            "remove" to { RemoveScreen(device) },
            "lost" to { LostScreen {} },
            "invite" to { InviteScreen() },
            "invite_file" to { InviteFileScreen("writer") },
            "keeper" to { KeeperScreen() },
            "keeper_code" to { KeeperCodeScreen() },
            "link" to { LinkScreen() },
            "more" to { MoreScreen() },
            "data" to { DataScreen() },
            "lock" to { LockScreen() },
            "words" to { WordsScreen() },
            "carry" to { CarryScreen() },
            "carry_in" to { CarryInScreen(null, "Test") },
            "export" to { ExportScreen() },
            "updates" to { UpdatesScreen() },
            "doctor" to { DoctorScreen() },
            "report" to { ReportScreen() },
            "leave" to { LeaveScreen() },
            "delete" to { DeleteScreen() },
            "about" to { AboutScreen() },
            "licences" to { LicencesScreen() },
            "other_software" to { OtherSoftwareScreen() },
            "damaged" to { DamagedScreen() },
        )
        for ((name, make) in screens) {
            runOnMainSync { app.nav.reset(HomeScreen(), make()) }
            waitForIdleSync()
            // Give the engine's answers time to be drawn too.
            Thread.sleep(arguments.getString("wait")?.toLong() ?: 700)
            waitForIdleSync()
            if (shots) save(File(folder, "$name.png"))
        }
        runOnMainSync {
            app.nav.locked = true
            app.nav.render()
        }
        waitForIdleSync()
        runOnMainSync {
            app.nav.locked = false
            app.nav.reset()
            activity.finish()
        }
    }

    /**
     * The camera really opens and frames reach the reader, on a real Android. With
     * `-e code <start>` the camera must also be looking at a code that starts so.
     */
    private fun scan() {
        val wanted = arguments.getString("code")
        val open = Intent(targetContext, ScanActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            .putExtra(EXTRA_SCAN_KIND, ScanKind.PAIR.name)
        val activity = startActivitySync(open) as ScanActivity
        val end = System.currentTimeMillis() + 120_000
        while (activity.frames < 5 || (wanted != null && !activity.isFinishing)) {
            check(System.currentTimeMillis() < end) {
                "the camera gave ${activity.frames} frames" + if (wanted != null) " and no code" else ""
            }
            Thread.sleep(200)
        }
        runOnMainSync { activity.finish() }
    }

    private fun save(to: File) {
        val picture = uiAutomation.takeScreenshot() ?: return
        to.outputStream().use { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }
        picture.recycle()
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
