package org.kibiina.app.system

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageInstaller
import android.os.Build
import org.kibiina.app.KibiinaApp
import org.kibiina.app.logic.Installed
import org.kibiina.app.logic.apkFits
import org.kibiina.app.logic.installed
import java.io.File
import java.io.IOException
import kotlin.concurrent.thread

private const val EXTRA_VERSION = "org.kibiina.app.VERSION"

val PackageInfo.build: Long
    get() = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
        longVersionCode
    } else {
        @Suppress("DEPRECATION")
        versionCode.toLong()
    }

fun ourBuild(context: Context): Long = context.packageManager.getPackageInfo(context.packageName, 0).build

/**
 * Hands a checked APK to Android's own installer (ADR-0057). The person confirms in the system's
 * window. Android also refuses a file not signed like the app already installed.
 */
object Install {
    /** Whether the phone lets this app ask to install. If not, a person allows it once. */
    fun allowed(context: Context): Boolean = context.packageManager.canRequestPackageInstalls()

    /** Off the main thread. [done] hears only that it could not be handed over. */
    fun start(app: KibiinaApp, apk: File, version: Long, done: (Installed) -> Unit) {
        thread {
            val refused = runCatching { handOver(app, apk, version) }.getOrDefault(Installed.FAILED)
            if (refused != null) app.onMain { done(refused) }
        }
    }

    private fun handOver(context: Context, apk: File, version: Long): Installed? {
        val manager = context.packageManager
        val info = manager.getPackageArchiveInfo(apk.path, 0)
        if (!apkFits(context.packageName, ourBuild(context), info?.packageName, info?.build ?: 0, version)) {
            return Installed.BAD
        }
        val installer = manager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(context.packageName)
        params.setSize(apk.length())
        val id = try {
            installer.createSession(params)
        } catch (_: IOException) {
            return Installed.SPACE
        }
        try {
            installer.openSession(id).use { session ->
                session.openWrite("kibiina.apk", 0, apk.length()).use { out ->
                    apk.inputStream().use { it.copyTo(out) }
                    session.fsync(out)
                }
                val answer = Intent(context, InstallReceiver::class.java).putExtra(EXTRA_VERSION, version)
                // The installer adds its answer to this intent, so it may be changed. It names our
                // own receiver, which no other app can reach.
                val mutable = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
                val pending = PendingIntent.getBroadcast(context, id, answer, PendingIntent.FLAG_UPDATE_CURRENT or mutable)
                session.commit(pending.intentSender)
            }
        } catch (e: IOException) {
            installer.abandonSession(id)
            return Installed.SPACE
        }
        return null
    }
}

/** What Android said about an install. */
class InstallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as KibiinaApp
        val version = intent.getLongExtra(EXTRA_VERSION, 0)
        val outcome = installed(intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE))
        if (outcome == Installed.ASK) {
            val confirm = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
            } else {
                @Suppress("DEPRECATION")
                intent.getParcelableExtra(Intent.EXTRA_INTENT)
            }
            confirm?.let { context.startActivity(it.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
        }
        app.installSaid(version, outcome)
    }
}
