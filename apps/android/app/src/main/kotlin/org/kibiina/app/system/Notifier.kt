package org.kibiina.app.system

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import org.kibiina.app.MainActivity
import org.kibiina.app.R
import org.kibiina.app.logic.Words

private const val SERVICE_CHANNEL = "service"
private const val ALERT_CHANNEL = "alerts"

const val SERVICE_NOTIFICATION = 1

/** The app's notifications. Few, and never with records, file names or words in them. */
class Notifier(private val context: Context, private val words: Words) {
    private val manager = context.getSystemService(NotificationManager::class.java)

    init {
        val service = NotificationChannel(SERVICE_CHANNEL, words["screen.service.title"], NotificationManager.IMPORTANCE_LOW)
        service.setShowBadge(false)
        manager.createNotificationChannel(service)
        manager.createNotificationChannel(
            NotificationChannel(ALERT_CHANNEL, words["screen.notify.channel"], NotificationManager.IMPORTANCE_DEFAULT),
        )
    }

    /** The quiet, ongoing one the system asks of a service that stays. */
    fun service(line: String, paused: Boolean, toggle: PendingIntent): Notification {
        val label = if (paused) words["screen.service.resume"] else words["screen.service.pause"]
        return Notification.Builder(context, SERVICE_CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(words["screen.service.title"])
            .setContentText(line)
            .setContentIntent(open())
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            .addAction(Notification.Action.Builder(null, label, toggle).build())
            .build()
    }

    fun update(notification: Notification) = manager.notify(SERVICE_NOTIFICATION, notification)

    fun alert(key: String) {
        val note = Notification.Builder(context, ALERT_CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(words["screen.nav.home"])
            .setContentText(words[key])
            .setStyle(Notification.BigTextStyle().bigText(words[key]))
            .setContentIntent(open())
            .setAutoCancel(true)
            .build()
        manager.notify(key, 2, note)
    }

    private fun open(): PendingIntent = PendingIntent.getActivity(
        context,
        0,
        Intent(context, MainActivity::class.java),
        PendingIntent.FLAG_IMMUTABLE,
    )
}
