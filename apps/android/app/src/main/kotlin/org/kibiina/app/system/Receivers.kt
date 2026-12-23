package org.kibiina.app.system

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import org.kibiina.app.KibiinaApp

/** The longest one wake up may hold the phone awake, whatever the engine does. */
private const val AWAKE_MS = 3 * 60_000L

/** Start again after the phone restarts or the app is updated, when there is a circle. */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val action = intent.action
        if (action != Intent.ACTION_BOOT_COMPLETED && action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        if (KibiinaApp.of(context).hasCircle) KeepService.start(context)
    }
}

/**
 * Wakes the phone now and then so records can go while it sleeps: the engine's own timer stands
 * still in deep sleep. Also brings back an engine or service the system ended.
 */
class WakeReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = KibiinaApp.of(context)
        if (!app.hasCircle) return
        val awake = context.getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "kibiina:wake")
        awake.setReferenceCounted(false)
        awake.acquire(AWAKE_MS)
        // Also sets the next wake up.
        KeepService.start(context)
        // The reply comes on the main thread, after this returns.
        Handler(Looper.getMainLooper()).post {
            app.wakeSync { if (awake.isHeld) awake.release() }
        }
    }
}
