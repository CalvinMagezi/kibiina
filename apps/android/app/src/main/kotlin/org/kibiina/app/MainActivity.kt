package org.kibiina.app

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import android.text.format.DateUtils
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import org.json.JSONObject
import org.kibiina.app.engine.Engine
import org.kibiina.app.engine.Reply
import org.kibiina.app.engine.State
import org.kibiina.app.engine.Stopped
import org.kibiina.app.files.TooBig
import org.kibiina.app.files.copyIncoming
import org.kibiina.app.files.incomingFile
import org.kibiina.app.files.shareFolder
import org.kibiina.app.files.shareUri
import org.kibiina.app.logic.Maker
import org.kibiina.app.logic.Words
import org.kibiina.app.system.KeepService
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Sign
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlin.concurrent.thread

private const val NOTIFICATIONS = 1

private enum class Screen { MAIN, KEEP_RUNNING, OPEN_FILE }

/**
 * The shell's screens: language, the engine's own states, a short home, keep it running, and a
 * file another app hands over. The rest of the screens (`apps/design`) build on [Page].
 */
class MainActivity : Activity() {
    private val app get() = KibiinaApp.of(this)
    private val words: Words get() = app.words()
    private var screen = Screen.MAIN
    private var status: JSONObject? = null

    /** A sentence about the last thing done, shown once on the home screen. */
    private var said: String? = null
    private var file: File? = null
    private var reading = false
    private var back: Any? = null

    private val observer = object : Engine.Observer {
        override fun onState(state: State, stopped: Stopped) {
            if (state == State.READY) refresh() else render()
        }

        override fun onRestarted() {
            said = words["attention.engine_restarted"]
            render()
        }

        override fun onEvent(name: String, params: JSONObject) {
            if (name == "status.changed" || name == "records.changed" || name == "sync.done") refresh()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        savedInstanceState?.getString("screen")?.let { screen = Screen.valueOf(it) }
        if (savedInstanceState == null) takeFile(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        takeFile(intent)
    }

    override fun onStart() {
        super.onStart()
        app.engine.observe(observer)
        app.engine.startAgain()
        app.engine.start()
        // In case the system ended the service: opening the app brings it back.
        if (app.hasCircle) KeepService.start(this)
    }

    override fun onResume() {
        super.onResume()
        // Coming back from a settings page: what was asked may be allowed now.
        render()
    }

    override fun onStop() {
        app.engine.forget(observer)
        super.onStop()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        // A file half opened is asked about again only if the intent brings it back.
        outState.putString("screen", if (screen == Screen.OPEN_FILE) Screen.MAIN.name else screen.name)
    }

    private fun refresh() {
        render()
        app.engine.request("circle.status") { r ->
            if (r is Reply.Ok) status = r.result
            render()
        }
    }

    private fun go(next: Screen) {
        screen = next
        render()
    }

    private fun render() {
        if (isFinishing || isDestroyed) return
        handleBack()
        val page = Page(this)
        val engine = app.engine
        when {
            !app.languageChosen -> language(page)
            engine.state == State.STOPPED -> stopped(page, engine.stopped)
            engine.state == State.RESTARTING -> page.state(Sign.WAIT, words["screen.engine.restarting"])
            engine.state != State.READY -> page.state(Sign.WAIT, words["screen.common.starting"])
            screen == Screen.KEEP_RUNNING -> keepRunning(page)
            screen == Screen.OPEN_FILE -> openFile(page)
            status?.optBoolean("has_circle") == true -> home(page, status!!)
            else -> welcome(page)
        }
        page.show()
    }

    private fun language(page: Page) {
        page.title(words["screen.language.title"])
        val pick = { code: String ->
            app.chooseLanguage(code)
            render()
        }
        // Each language is named in its own words, so a person can find theirs.
        page.choice("English", "") { pick("en") }
        page.choice("Oluganda", "") { pick("lg") }
    }

    private fun stopped(page: Page, why: Stopped) {
        val sentence = when (why) {
            Stopped.KEY -> words.error("engine.bad_key")
            Stopped.VERSION -> words.error("protocol.unsupported")
            else -> words["screen.engine.stopped"]
        }
        page.state(Sign.STOP, sentence)
        page.main(words["screen.engine.restart"]) { app.engine.startAgain() }
    }

    private fun welcome(page: Page) {
        page.title(words["screen.welcome.line"])
        said?.let { page.body(it) }
        val later = {
            said = words.error("not_built")
            render()
        }
        page.choice(words["screen.welcome.new"], words["screen.welcome.new_about"], later)
        page.choice(words["screen.welcome.join"], words["screen.welcome.join_about"], later)
        page.choice(words["screen.welcome.restore"], words["screen.welcome.restore_about"], later)
    }

    private fun home(page: Page, s: JSONObject) {
        page.title(s.optString("circle_name"))
        val unsent = s.optLong("unsent")
        // The whole order of sentences is the Home screen's work (apps/design/screens/04).
        val reason = "attention." + s.optJSONArray("reasons")?.optString(0)
        when {
            unsent > 0 -> page.state(Sign.WAIT, words["screen.home.waiting"])
            s.optBoolean("safe") -> page.state(Sign.OK, words["screen.home.safe"])
            words.has(reason) && '{' !in words[reason] -> page.state(Sign.WARN, words[reason])
            else -> page.state(Sign.WARN, words["screen.home.few_copies"])
        }
        val last = s.optLong("last_sync_ms")
        page.muted(words["screen.home.last_sent"] + ": " + if (last > 0) time(last) else words["screen.common.never"])
        said?.let { page.body(it) }
        if (needsNotifications()) {
            page.body(words["screen.permission.notifications"])
            page.quiet(words["screen.permission.allow"]) { askNotifications() }
        }
        page.main(words["screen.home.send_now"]) { sendNow() }
        page.quiet(words["screen.carry.share"]) { share() }
        page.quiet(words["screen.keep_running.title"]) { go(Screen.KEEP_RUNNING) }
    }

    private fun keepRunning(page: Page) {
        page.title(words["screen.keep_running.title"])
        page.body(words["screen.keep_running.why"])
        val allowed = getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName)
        if (!allowed) page.body(words["screen.keep_running.battery"])
        Maker.of(Build.MANUFACTURER, Build.BRAND)?.let { maker ->
            page.body(words["screen.keep_running.maker", "maker" to maker.label])
            for (n in 1..maker.steps) {
                page.muted(words["screen.keep_running.maker_step", "number" to n, "total" to maker.steps])
                page.body(words["screen.keep_running.${maker.key}_$n"])
            }
            page.quiet(words["screen.permission.open_settings"]) { openAppSettings() }
        }
        if (allowed) {
            page.main(words["screen.common.continue"]) { go(Screen.MAIN) }
        } else {
            page.main(words["screen.keep_running.allow"]) { askBattery() }
            page.quiet(words["screen.keep_running.not_now"]) {
                said = words["screen.keep_running.refused"]
                go(Screen.MAIN)
            }
        }
    }

    // ---- a file from another app ----

    private fun takeFile(intent: Intent?) {
        val uri = intent?.let(::incomingFile) ?: return
        said = null
        file = null
        reading = true
        screen = Screen.OPEN_FILE
        thread {
            val copy = runCatching { copyIncoming(applicationContext, uri) }
            runOnUiThread {
                reading = false
                file = copy.getOrNull()
                val failed = copy.exceptionOrNull()
                if (failed != null) {
                    said = words.error(if (failed is TooBig) "file.too_large" else "file.not_found")
                    screen = Screen.MAIN
                }
                render()
            }
        }
    }

    private fun openFile(page: Page) {
        page.title(words["screen.carry.title"])
        val path = file
        when {
            // Until the status is in, we do not know whether there is a circle to add to.
            reading || path == null || status == null -> page.state(Sign.WAIT, words["screen.carry.reading"])
            status?.optBoolean("has_circle") != true -> {
                page.body(words["screen.carry.join_first"])
                page.main(words["screen.common.close"]) { closeFile() }
            }
            else -> {
                // Any app can hand over a file, so nothing is read in without a yes.
                page.body(words["screen.carry.confirm"])
                page.main(words["screen.common.continue"]) { import(path) }
                page.quiet(words["screen.common.cancel"]) { closeFile() }
            }
        }
    }

    private fun import(path: File) {
        reading = true
        render()
        app.engine.request("transfer.import", JSONObject().put("from", path.path)) { r ->
            reading = false
            said = when (r) {
                is Reply.Ok -> r.result.optLong("new_records").let { n ->
                    if (n > 0) words["screen.carry.got", "count" to n] else words["screen.carry.nothing_new"]
                }
                is Reply.Failed -> if (r.error.code == "code.damaged") words["screen.carry.damaged"] else words.error(r.error.code)
            }
            closeFile()
        }
    }

    private fun closeFile() {
        file?.delete()
        file = null
        go(Screen.MAIN)
    }

    // ---- actions ----

    private fun sendNow() {
        said = words["screen.common.checking"]
        render()
        app.engine.request("sync.now") { r ->
            said = (r as? Reply.Failed)?.let { words.error(it.error.code, it.error.params.toMap()) }
            refresh()
        }
    }

    private fun share() {
        val folder = shareFolder(this)
        folder.deleteRecursively()
        folder.mkdirs()
        val name = status?.optString("circle_name").orEmpty().filter { it.code < 128 && (it.isLetterOrDigit() || it == '-') }
        val day = SimpleDateFormat("yyyy-MM-dd", Locale.ROOT).format(Date())
        val to = File(folder, "${name.ifEmpty { "kibiina" }}-$day.circle")
        app.engine.request("transfer.export", JSONObject().put("to", to.path)) { r ->
            if (r is Reply.Failed) {
                said = words.error(r.error.code, r.error.params.toMap())
                render()
                return@request
            }
            val uri: Uri = shareUri(this, to)
            val send = Intent(Intent.ACTION_SEND)
                .setType("application/octet-stream")
                .putExtra(Intent.EXTRA_STREAM, uri)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            send.clipData = android.content.ClipData.newRawUri(to.name, uri)
            startActivity(Intent.createChooser(send, words["screen.carry.share"]))
        }
    }

    private fun needsNotifications() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
        checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED

    private fun askNotifications() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), NOTIFICATIONS)
        }
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, results: IntArray) {
        render()
    }

    /** The system's own question. It is the reason this app is not in a store (ADR-0054). */
    @android.annotation.SuppressLint("BatteryLife")
    private fun askBattery() {
        startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:$packageName")))
    }

    private fun openAppSettings() {
        startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName")))
    }

    private fun time(ms: Long): String =
        DateUtils.formatDateTime(this, ms, DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_ALL)

    // ---- back ----

    private fun handleBack() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        val wanted = screen != Screen.MAIN
        val registered = back as OnBackInvokedCallback?
        if (wanted && registered == null) {
            val callback = OnBackInvokedCallback { closeFile() }
            onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback)
            back = callback
        } else if (!wanted && registered != null) {
            onBackInvokedDispatcher.unregisterOnBackInvokedCallback(registered)
            back = null
        }
    }

    @Deprecated("Android 12 and older")
    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        if (screen != Screen.MAIN) closeFile() else super.onBackPressed()
    }
}

private fun JSONObject.toMap(): Map<String, Any> = keys().asSequence().associateWith { get(it) }
