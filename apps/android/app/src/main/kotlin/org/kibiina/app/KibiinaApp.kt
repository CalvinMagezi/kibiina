package org.kibiina.app

import android.app.Activity
import android.app.Application
import android.content.Context
import android.content.SharedPreferences
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.system.Os
import android.util.Log
import org.json.JSONObject
import org.kibiina.app.engine.Engine
import org.kibiina.app.engine.Reply
import org.kibiina.app.engine.State
import org.kibiina.app.engine.Stopped
import org.kibiina.app.logic.DeviceSecret
import org.kibiina.app.logic.Installed
import org.kibiina.app.logic.PhoneState
import org.kibiina.app.logic.Words
import org.kibiina.app.system.KeepService
import org.kibiina.app.system.KeystoreSealer
import org.kibiina.app.system.PhoneWatch
import org.kibiina.app.system.ourBuild
import org.kibiina.app.ui.Nav
import java.io.File
import java.security.SecureRandom
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit

/**
 * One engine for the whole app, shared by the screens, the service and the alarm. It starts when
 * one of them asks for something.
 */
class KibiinaApp : Application() {
    lateinit var engine: Engine
        private set
    lateinit var prefs: SharedPreferences
        private set
    lateinit var phone: PhoneWatch
        private set

    /** The last lines of the engine's log, for a report. It never holds secrets (the contract). */
    val engineLog = ArrayDeque<String>()

    private val main = Handler(Looper.getMainLooper())
    private val scheduler: ScheduledExecutorService = Executors.newSingleThreadScheduledExecutor { r ->
        Thread(r, "engine")
    }
    private var words: Words? = null
    private var visible = 0

    /** The screens. Made when the first one is wanted: the service needs none. */
    val nav: Nav by lazy { Nav(this).also { it.locked = appLock } }

    /** What Android last said about an install, or null. */
    var installOutcome: Installed? = null

    /** A version that will never install is put aside, so it is not offered again. */
    fun installSaid(version: Long, outcome: Installed) {
        installOutcome = outcome
        if (outcome == Installed.BAD) {
            engine.request("update.failed", JSONObject().put("version", version)) {}
        }
        nav.render()
    }

    /** Where the engine keeps this device's records and keys. Never backed up. */
    val home: File get() = File(noBackupFilesDir, "home")

    override fun onCreate() {
        super.onCreate()
        // The box a circle app runs in has its own process. It must not start a second engine,
        // watch the phone or touch the records: its activity needs nothing from here.
        if (processName().endsWith(APPS_PROCESS)) return
        prefs = getSharedPreferences("app", Context.MODE_PRIVATE)
        val secret = DeviceSecret(
            blob = File(noBackupFilesDir, "device-secret"),
            deviceKey = File(home, "device.key"),
            sealer = KeystoreSealer(),
            random = { SecureRandom().nextBytes(it) },
        )
        engine = Engine(
            launch = ::launchEngine,
            secret = secret::get,
            appVersion = packageManager.getPackageInfo(packageName, 0).versionName ?: "0",
            appBuild = ourBuild(this),
            scheduler = scheduler,
            deliver = Executor { main.post(it) },
            log = ::keepLog,
        )
        phone = PhoneWatch(this) { engine.setHostState(it.toJson()) }
        phone.start()
        engine.observe(object : Engine.Observer {
            override fun onState(state: State, stopped: Stopped) {
                Log.i(TAG, "engine $state $stopped")
                if (state == State.READY) noteCircle(engine.hello?.optBoolean("has_circle") == true)
            }

            override fun onEvent(name: String, params: JSONObject) {
                // Creating, joining or restoring a circle shows up as a status change.
                if (name == "status.changed") {
                    engine.request("circle.status") { r ->
                        if (r is Reply.Ok) noteCircle(r.result.optBoolean("has_circle"))
                    }
                }
            }
        })
        registerActivityLifecycleCallbacks(object : ActivityLifecycleCallbacks {
            override fun onActivityStarted(activity: Activity) {
                if (++visible == 1) phone.foreground(true)
            }

            override fun onActivityStopped(activity: Activity) {
                if (--visible == 0) phone.foreground(false)
            }

            override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {}

            override fun onActivityResumed(activity: Activity) {}

            override fun onActivityPaused(activity: Activity) {}

            override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) {}

            override fun onActivityDestroyed(activity: Activity) {}
        })
    }

    private fun processName(): String = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
        getProcessName()
    } else {
        File("/proc/self/cmdline").readText().trimEnd('\u0000')
    }

    private fun launchEngine(): Process {
        val program = File(applicationInfo.nativeLibraryDir, "libkibiina.so")
        val builder = ProcessBuilder(program.path, "engine", "run", "--home", home.path)
        // Android gives a child no writable temporary folder unless it is told one.
        builder.environment()["HOME"] = filesDir.path
        builder.environment()["TMPDIR"] = cacheDir.path
        return builder.start()
    }

    private fun keepLog(line: String) {
        synchronized(engineLog) {
            engineLog.addLast(line.take(500))
            while (engineLog.size > 200) engineLog.removeFirst()
        }
    }

    /** Remember whether there is a circle: it decides if the app keeps running after a restart. */
    fun noteCircle(hasCircle: Boolean) {
        // Only on a change: the service asks for the status, which comes back here.
        if (hasCircle == prefs.getBoolean(HAS_CIRCLE, false)) return
        prefs.edit().putBoolean(HAS_CIRCLE, hasCircle).apply()
        if (hasCircle) KeepService.start(this)
    }

    val hasCircle: Boolean get() = prefs.getBoolean(HAS_CIRCLE, false)

    fun words(): Words {
        words?.let { return it }
        val english = load("en")
        val language = prefs.getString(LANGUAGE, null)
        val chosen = if (language == null || language == "en") english else load(language)
        return Words(english, chosen).also { words = it }
    }

    fun chooseLanguage(code: String) {
        prefs.edit().putString(LANGUAGE, code).apply()
        words = null
    }

    val languageChosen: Boolean get() = prefs.contains(LANGUAGE)

    val language: String get() = prefs.getString(LANGUAGE, null) ?: "en"

    /** Ask for the screen lock when the app is opened. */
    var appLock: Boolean
        get() = prefs.getBoolean(APP_LOCK, false)
        set(on) {
            prefs.edit().putBoolean(APP_LOCK, on).apply()
        }

    /** The circle apps on this device, so that Home can draw their buttons without asking. */
    var addedApps: List<String>
        get() = prefs.getStringSet(ADDED_APPS, null).orEmpty().sorted()
        set(names) {
            if (names.sorted() != addedApps) prefs.edit().putStringSet(ADDED_APPS, names.toSet()).apply()
        }

    /**
     * The engine deleted its records and keys. What the app itself kept about the circle goes
     * too: drafts of notes, shrunk pictures and files on their way in or out.
     */
    fun forgetCircle() {
        val edit = prefs.edit()
        prefs.all.keys.filter { it.startsWith("draft_") }.forEach(edit::remove)
        listOf("circle_since", "unsent_since", "keeper_away_since", "shown_notices", ADDED_APPS).forEach(edit::remove)
        edit.apply()
        listOf(
            File(filesDir, "pictures"),
            File(noBackupFilesDir, "carried"),
            File(cacheDir, "incoming"),
            File(cacheDir, "share"),
            File(cacheDir, "capture"),
        ).forEach { it.deleteRecursively() }
        noteCircle(false)
    }

    fun onMain(run: () -> Unit) {
        main.post(run)
    }

    private fun load(code: String): Map<String, String> {
        val json = JSONObject(assets.open("strings/$code.json").bufferedReader().use { it.readText() })
        return json.keys().asSequence().filterNot { it.startsWith("_") }.associateWith { json.getString(it) }
    }

    /**
     * A round for the wake up timer: while the phone sleeps, the engine's own timer does not run.
     * [done] is called once, when the round is over or was not wanted.
     */
    fun wakeSync(done: () -> Unit) {
        engine.startAgain()
        engine.request("settings.get") { r ->
            val settings = (r as? Reply.Ok)?.result
            val wanted = settings != null &&
                phone.state.mayTransfer(settings.optBoolean("wifi_only"), settings.optBoolean("paused"))
            if (!wanted) {
                done()
            } else {
                engine.request("sync.now") { done() }
            }
        }
    }

    /** Stop the engine, for a test that restarts it. */
    fun stopForTests() {
        engine.shutdown()
        scheduler.awaitTermination(1, TimeUnit.SECONDS)
    }

    companion object {
        const val TAG = "kibiina"
        private const val HAS_CIRCLE = "has_circle"
        private const val LANGUAGE = "language"
        private const val APP_LOCK = "app_lock"
        private const val APPS_PROCESS = ":apps"
        private const val ADDED_APPS = "added_apps"

        fun of(context: Context) = context.applicationContext as KibiinaApp
    }
}

fun PhoneState.toJson(): JSONObject = JSONObject()
    .put("network", network)
    .put("metered", metered)
    .put("on_battery", onBattery)
    .put("foreground", foreground)
    .apply { batteryPercent?.let { put("battery_percent", it) } }

/** `Os.statvfs` is the one way to ask how much room is left that works on every version. */
fun freeBytes(folder: File): Long = Os.statvfs(folder.path).let { it.f_bavail * it.f_frsize }
