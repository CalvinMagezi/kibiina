package org.kibiina.app.system

import android.app.AlarmManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.text.format.DateUtils
import android.util.Log
import org.json.JSONObject
import org.kibiina.app.KibiinaApp
import org.kibiina.app.engine.Engine
import org.kibiina.app.engine.Reply
import org.kibiina.app.logic.Memory
import org.kibiina.app.logic.Seen
import org.kibiina.app.logic.timedNotices

private const val TOGGLE_PAUSE = "org.kibiina.app.TOGGLE_PAUSE"

/** How long between wake ups while the phone sleeps. A low battery waits twice as long. */
private const val WAKE_MS = 30 * 60_000L

/**
 * Keeps the app, and so the engine, alive while there is a circle. It is a "special use"
 * foreground service: Android limits the data sync kind to six hours a day (app plan).
 */
class KeepService : Service() {
    private val app get() = KibiinaApp.of(this)
    private val main = Handler(Looper.getMainLooper())
    private lateinit var notifier: Notifier
    private var paused = false
    private var line = ""
    private var keeperLocks: Locks? = null
    private val refreshLater = Runnable { refresh() }

    private val observer = object : Engine.Observer {
        override fun onEvent(name: String, params: JSONObject) {
            when (name) {
                "status.changed", "records.changed", "sync.done" -> soon()
                "attention.raised" -> raised(params.optString("code"))
            }
        }

        override fun onRestarted() = soon()
    }

    override fun onCreate() {
        super.onCreate()
        notifier = Notifier(this, app.words())
        line = app.words()["screen.common.checking"]
        app.engine.observe(observer)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Android ends a service that does not show its notification within seconds.
        show(first = true)
        app.engine.startAgain()
        app.engine.start()
        if (intent?.action == TOGGLE_PAUSE) togglePause() else soon()
        scheduleWake()
        return START_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onDestroy() {
        app.engine.forget(observer)
        main.removeCallbacks(refreshLater)
        keeperLocks?.release()
        super.onDestroy()
    }

    private fun show(first: Boolean) {
        val toggle = PendingIntent.getService(
            this,
            1,
            Intent(this, KeepService::class.java).setAction(TOGGLE_PAUSE),
            PendingIntent.FLAG_IMMUTABLE,
        )
        val note = notifier.service(line, paused, toggle)
        if (!first) {
            notifier.update(note)
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startForeground(SERVICE_NOTIFICATION, note, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        } else {
            startForeground(SERVICE_NOTIFICATION, note)
        }
    }

    private fun soon() {
        main.removeCallbacks(refreshLater)
        main.postDelayed(refreshLater, 500)
    }

    private fun togglePause() {
        app.engine.request(if (paused) "sync.resume" else "sync.pause") { soon() }
    }

    private fun refresh() {
        app.engine.request("settings.get") { settings ->
            if (settings is Reply.Ok) paused = settings.result.optBoolean("paused")
            app.engine.request("circle.status") { r -> if (r is Reply.Ok) status(r.result) }
        }
        app.engine.request("keeper.status") { r ->
            keeping(r is Reply.Ok && r.result.optBoolean("on"))
        }
    }

    private fun status(s: JSONObject) {
        val words = app.words()
        app.noteCircle(s.optBoolean("has_circle"))
        if (!s.optBoolean("has_circle")) {
            stopSelf()
            return
        }
        val unsent = s.optLong("unsent")
        val last = s.optLong("last_sync_ms")
        line = when {
            paused -> words["screen.service.paused"]
            unsent > 0 -> words["screen.service.waiting", "count" to unsent]
            last > 0 -> words["screen.service.last_sent", "time" to time(last)]
            s.optBoolean("safe") -> words["screen.home.safe"]
            else -> ""
        }
        show(first = false)
        notices(s)
    }

    private fun time(ms: Long): CharSequence =
        DateUtils.formatDateTime(this, ms, DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_ALL)

    private fun notices(s: JSONObject) {
        val keeper = s.optJSONObject("keeper") ?: JSONObject()
        val seen = Seen(
            hasCircle = true,
            admin = s.optString("role") == "admin",
            unsent = s.optLong("unsent"),
            keeperLinked = keeper.optBoolean("linked"),
            keeperReachable = keeper.optBoolean("reachable"),
            keeperOkMs = keeper.optLong("last_ok_ms").takeIf { it > 0 },
            wordsTestedMs = s.optLong("words_tested_ms").takeIf { it > 0 },
        )
        val (show, memory) = timedNotices(seen, loadMemory(), System.currentTimeMillis())
        saveMemory(memory)
        show.forEach(notifier::alert)
    }

    private fun raised(code: String) {
        val key = when (code) {
            "join_request" -> "screen.notify.join_request"
            "device_added" -> "screen.notify.added"
            "device_removed" -> "screen.notify.removed"
            "update_ready" -> "screen.notify.update"
            else -> return
        }
        notifier.alert(key)
    }

    private fun loadMemory(): Memory {
        val p = app.prefs
        return Memory(
            circleSinceMs = p.getLong("circle_since", 0),
            unsentSinceMs = p.getLong("unsent_since", 0),
            keeperAwaySinceMs = p.getLong("keeper_away_since", 0),
            shown = p.getStringSet("shown_notices", emptySet()).orEmpty(),
        )
    }

    private fun saveMemory(m: Memory) {
        app.prefs.edit()
            .putLong("circle_since", m.circleSinceMs)
            .putLong("unsent_since", m.unsentSinceMs)
            .putLong("keeper_away_since", m.keeperAwaySinceMs)
            .putStringSet("shown_notices", m.shown)
            .apply()
    }

    /** A keeper answers other phones at any moment, so it must not sleep. Only while it keeps. */
    private fun keeping(on: Boolean) {
        if (on && keeperLocks == null) {
            keeperLocks = Locks(this).also { it.acquire() }
        } else if (!on) {
            keeperLocks?.release()
            keeperLocks = null
        }
    }

    private fun scheduleWake() {
        val alarms = getSystemService(AlarmManager::class.java)
        val pi = PendingIntent.getBroadcast(
            this,
            2,
            Intent(this, WakeReceiver::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val low = (app.phone.state.batteryPercent ?: 100) < 20 && app.phone.state.onBattery
        val wait = if (low) 2 * WAKE_MS else WAKE_MS
        // Inexact on purpose: the system batches it with other wake ups, which saves battery.
        alarms.setAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, SystemClock.elapsedRealtime() + wait, pi)
    }

    companion object {
        fun start(context: Context) {
            try {
                context.startForegroundService(Intent(context, KeepService::class.java))
            } catch (e: IllegalStateException) {
                // Android refuses some starts from the background. The next time the app is
                // opened, or the next restart of the phone, starts it.
                Log.w(KibiinaApp.TAG, "the service could not start now: ${e.javaClass.simpleName}")
            }
        }
    }
}

/** The locks a keeper needs: stay awake, keep Wi-Fi on, hear other phones asking for it. */
private class Locks(context: Context) {
    private val cpu = context.getSystemService(PowerManager::class.java)
        .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "kibiina:keeper")
    private val wifi = context.applicationContext.getSystemService(WifiManager::class.java)

    @Suppress("DEPRECATION")
    private val wifiLock = wifi.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "kibiina:keeper")
    private val multicast = wifi.createMulticastLock("kibiina:keeper")

    fun acquire() {
        cpu.setReferenceCounted(false)
        cpu.acquire()
        wifiLock.acquire()
        multicast.acquire()
    }

    fun release() {
        if (cpu.isHeld) cpu.release()
        if (wifiLock.isHeld) wifiLock.release()
        if (multicast.isHeld) multicast.release()
    }
}
