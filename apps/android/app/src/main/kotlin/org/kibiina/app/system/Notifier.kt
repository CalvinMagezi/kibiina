package org.kibiina.app.system

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import org.kibiina.app.EXTRA_OPEN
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
            .setContentIntent(open("home"))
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
            .setContentIntent(open(route(key)))
            .setAutoCancel(true)
            .build()
        manager.notify(key, 2, note)
    }

    private fun route(key: String): String = when (key) {
        "screen.notify.join_request" -> "invite"
        "screen.notify.added", "screen.notify.removed" -> "people"
        "screen.notify.update" -> "updates"
        "screen.notify.words" -> "words"
        else -> "home"
    }

    /** One intent for each place, or the last one made would win for all of them. */
    private fun open(route: String): PendingIntent = PendingIntent.getActivity(
        context,
        route.hashCode(),
        Intent(context, MainActivity::class.java).putExtra(EXTRA_OPEN, route),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )
}
