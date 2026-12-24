package org.kibiina.app.system

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.BatteryManager
import android.os.Handler
import android.os.Looper
import org.kibiina.app.logic.PhoneState

/**
 * Watches what only Android knows: the network, whether it costs money, and the battery. Sends
 * a change on when the engine would act on it, not for every percent.
 */
class PhoneWatch(private val context: Context, private val changed: (PhoneState) -> Unit) {
    var state = PhoneState()
        private set
    private val main = Handler(Looper.getMainLooper())
    private var sent: PhoneState? = null

    fun start() {
        val connectivity = context.getSystemService(ConnectivityManager::class.java)
        if (connectivity.activeNetwork == null) state = state.copy(network = "none")
        connectivity.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
                val kind = when {
                    capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
                    capabilities.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "mobile"
                    else -> "other"
                }
                val metered = !capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
                update { it.copy(network = kind, metered = metered) }
            }

            override fun onLost(network: Network) = update { it.copy(network = "none", metered = false) }
        })
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_POWER_CONNECTED)
            addAction(Intent.ACTION_POWER_DISCONNECTED)
            addAction(Intent.ACTION_BATTERY_LOW)
            addAction(Intent.ACTION_BATTERY_OKAY)
        }
        // All four come from the system only.
        context.registerReceiver(object : BroadcastReceiver() {
            override fun onReceive(c: Context, intent: Intent) = readBattery()
        }, filter)
        readBattery()
    }

    fun foreground(on: Boolean) {
        update { it.copy(foreground = on) }
        if (on) readBattery()
    }

    private fun readBattery() {
        // The last battery report is kept by the system: asking for it needs no receiver.
        val battery = context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED)) ?: return
        val level = battery.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
        val scale = battery.getIntExtra(BatteryManager.EXTRA_SCALE, 100)
        val plugged = battery.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) != 0
        val percent = if (level >= 0 && scale > 0) level * 100 / scale else null
        update { it.copy(onBattery = !plugged, batteryPercent = percent) }
    }

    private fun update(change: (PhoneState) -> PhoneState) {
        main.post {
            state = change(state)
            val next = state.coarse()
            if (next != sent) {
                sent = next
                changed(next)
            }
        }
    }
}
