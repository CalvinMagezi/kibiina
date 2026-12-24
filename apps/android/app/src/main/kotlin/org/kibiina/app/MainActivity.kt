package org.kibiina.app

import android.app.Activity
import android.app.KeyguardManager
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.view.WindowManager
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import org.json.JSONObject
import org.kibiina.app.files.TooBig
import org.kibiina.app.files.copyIncoming
import org.kibiina.app.files.holdsApp
import org.kibiina.app.files.incomingFile
import org.kibiina.app.files.incomingName
import org.kibiina.app.logic.isAppName
import org.kibiina.app.logic.isUpdateFile
import org.kibiina.app.screens.AppsScreen
import org.kibiina.app.screens.CarryInScreen
import org.kibiina.app.screens.UpdatesScreen
import org.kibiina.app.system.KeepService
import org.kibiina.app.ui.Nav
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import kotlin.concurrent.thread

/** The screens a notification may open. Any app can start this activity, so nothing else. */
private val NOTIFIED = setOf("home", "invite", "people", "updates", "words")

private const val CONFIRM = 1

/** A home screen shortcut to one circle app says `open-app:<name>`. */
const val SHORTCUT = "open-app:"

/** What a notification says to open. */
const val EXTRA_OPEN = "open"

/**
 * The one window. [Nav] holds the screens and lives as long as the process; this puts what it
 * draws on the glass, and handles what only an activity can: back, pickers, the screen lock and
 * what other apps hand over.
 */
class MainActivity : Activity() {
    private val app get() = KibiinaApp.of(this)
    private val nav: Nav get() = app.nav
    private var page: Page? = null
    private var shownNow: Screen? = null
    private var announced: String? = null
    private var back: Any? = null

    /** Waiting for the system's screen lock to answer. */
    private var confirming: ((Boolean) -> Unit)? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        nav.attach(this, savedInstanceState?.getString("route") ?: notified(intent))
        if (savedInstanceState == null) takeFile(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        notified(intent)?.let(nav::open)
        takeFile(intent)
    }

    private fun notified(intent: Intent?): String? = intent?.getStringExtra(EXTRA_OPEN)?.takeIf {
        it in NOTIFIED || (it.startsWith(SHORTCUT) && isAppName(it.removePrefix(SHORTCUT)))
    }

    override fun onStart() {
        super.onStart()
        nav.cameBack(SystemClock.elapsedRealtime())
        app.engine.startAgain()
        app.engine.start()
        // In case the system ended the service: opening the app brings it back.
        if (app.hasCircle) KeepService.start(this)
    }

    override fun onResume() {
        super.onResume()
        nav.settled()
        // Coming back from a settings page: what was asked may be allowed now.
        nav.refreshStatus()
        nav.render()
        if (nav.locked && confirming == null) unlock()
    }

    override fun onStop() {
        nav.left(SystemClock.elapsedRealtime())
        // A turn of the phone, a picker or a system question is not leaving the app.
        if (!isChangingConfigurations && !nav.awayForSystem && confirming == null) {
            nav.stack.toList().forEach { it.event("app.background", JSONObject()) }
            if (app.appLock) nav.locked = true
        }
        super.onStop()
    }

    override fun onDestroy() {
        nav.detach(this)
        super.onDestroy()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString("route", nav.savedRoute())
    }

    // ---- drawing ----

    /** How far down the person is, so that a redraw keeps the place. */
    fun scrollY(): Int = page?.scroll?.scrollY ?: 0

    /** Put a drawn page on the screen, with what [screen] asks of the window. */
    fun present(next: Page, screen: Screen?) {
        val same = screen != null && screen === shownNow
        val from = if (same) scrollY() else screen?.scrollY ?: 0
        // Drawing the same screen again must not move a screen reader to the top (G-685).
        val reader = if (same) page?.readerAt() else null
        next.show()
        page = next
        shownNow = screen
        reader?.let(next::putReaderAt)
        val say = next.spoken
        if (say != null && say != announced) next.announce(say)
        announced = say
        next.scroll?.let { scroll -> scroll.post { scroll.scrollTo(0, from) } }
        secure(screen?.secret == true || app.appLock)
        bright(screen?.bright == true)
        handleBack()
    }

    /** No screenshots and no picture in the app switcher while words or codes are shown. */
    private fun secure(on: Boolean) {
        if (on) window.addFlags(WindowManager.LayoutParams.FLAG_SECURE) else window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
    }

    /** A code another camera must read: full brightness, and the screen stays on. */
    private fun bright(on: Boolean) {
        if (on) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        val attributes = window.attributes
        val level = if (on) 1f else WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
        if (attributes.screenBrightness != level) {
            attributes.screenBrightness = level
            window.attributes = attributes
        }
    }

    // ---- the screen lock ----

    fun lockedPage(next: Page) {
        next.title(app.words()["screen.lock.locked"])
        next.main(app.words()["screen.lock.unlock"]) { unlock() }
    }

    private fun unlock() {
        confirmCredential { ok ->
            if (ok) nav.locked = false
            nav.render()
        }
    }

    /** Ask for the phone's own PIN, pattern or fingerprint. */
    fun confirmCredential(done: (Boolean) -> Unit) {
        val keyguard = getSystemService(KeyguardManager::class.java)

        @Suppress("DEPRECATION")
        val ask = keyguard.createConfirmDeviceCredentialIntent(app.words()["screen.lock.unlock"], "")
        // Null when the phone has no screen lock: there is nothing left to ask, so let them in.
        if (ask == null) {
            done(true)
            return
        }
        confirming = done
        @Suppress("DEPRECATION")
        startActivityForResult(ask, CONFIRM)
    }

    // ---- answers from the system ----

    @Deprecated("The platform Activity has no other way without AndroidX")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (requestCode == CONFIRM) {
            val done = confirming
            confirming = null
            done?.invoke(resultCode == RESULT_OK)
            return
        }
        nav.result(requestCode, resultCode, data)
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, results: IntArray) {
        nav.answered()
    }

    // ---- a file from another app ----

    fun takeFile(intent: Intent?) {
        val uri = intent?.let(::incomingFile) ?: return
        val context = applicationContext
        thread {
            // A newer version of the app travels like any file (ADR-0057).
            val update = isUpdateFile(incomingName(context, uri))
            val copy = runCatching { copyIncoming(context, uri, if (update) "in.kibapp" else "in.circle") }
            // A circle app is handed over the same way (ADR-0058). Read here, off the main thread.
            val isApp = !update && copy.map(::holdsApp).getOrDefault(false)
            app.onMain {
                val failed = copy.exceptionOrNull()
                val problem = failed?.let { app.words().error(if (it is TooBig) "file.too_large" else "file.not_found") }
                val file = copy.getOrNull()
                val screen = when {
                    update && file != null -> UpdatesScreen(file)
                    isApp -> AppsScreen(file)
                    else -> CarryInScreen(file, problem)
                }
                nav.openWhenReady(screen)
            }
        }
    }

    // ---- back ----

    private fun handleBack() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        val registered = back as OnBackInvokedCallback?
        if (nav.canGoBack && registered == null) {
            val callback = OnBackInvokedCallback { nav.back() }
            onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback)
            back = callback
        } else if (!nav.canGoBack && registered != null) {
            onBackInvokedDispatcher.unregisterOnBackInvokedCallback(registered)
            back = null
        }
    }

    @Deprecated("Android 12 and older")
    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        if (!nav.back()) super.onBackPressed()
    }
}
