package org.kibiina.app.ui

import android.app.Activity
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.text.format.DateUtils
import org.json.JSONObject
import org.kibiina.app.EXTRA_SCANNED
import org.kibiina.app.EXTRA_SCAN_KIND
import org.kibiina.app.KibiinaApp
import org.kibiina.app.MainActivity
import org.kibiina.app.ScanActivity
import org.kibiina.app.engine.Engine
import org.kibiina.app.engine.EngineError
import org.kibiina.app.engine.Reply
import org.kibiina.app.engine.State
import org.kibiina.app.engine.Stopped
import org.kibiina.app.logic.InviteFlow
import org.kibiina.app.logic.JoinFlow
import org.kibiina.app.logic.ScanKind
import org.kibiina.app.logic.Task
import org.kibiina.app.logic.Words
import org.kibiina.app.screens.Setup
import org.kibiina.app.screens.Tabs
import org.kibiina.app.screens.rootScreen
import org.kibiina.app.screens.screenFor

private const val FIRST_REQUEST = 100
private const val AWAY_LOCK_MS = 2 * 60_000L

/**
 * The stack of screens and what outlives any one of them. It lives as long as the app's process,
 * so a turn of the phone or a second look keeps where a person was.
 */
class Nav(val app: KibiinaApp) : Engine.Observer {
    var activity: MainActivity? = null
        private set
    val stack = mutableListOf<Screen>()

    /** The last `circle.status`, or null before the first. */
    var status: JSONObject? = null
        private set

    /** The circle's records cannot be read (`home.damaged`). */
    var damaged = false
        private set

    /** The words while the screens that show and check them are open. Never written anywhere. */
    var eightWords: List<String>? = null

    /** A short note about what was just done, shown once. */
    var said: String? = null

    /** The app lock is closed (More, Lock the app). */
    var locked = false

    val join = JoinFlow(app.engine) { render() }
    val invite = InviteFlow(app.engine) { render() }
    val restore = Task(app.engine) { render() }
    val job = Task(app.engine) { render() }

    /** Which screen last started [job], so another does not show its result. */
    var jobOwner: Any? = null

    private val main = Handler(Looper.getMainLooper())
    private val results = HashMap<Int, (Int, Intent?) -> Unit>()
    private var nextRequest = FIRST_REQUEST
    private var statusAsked = false
    private var drawing = false
    private var redraw = false
    private var rootRoute: String? = null

    /** A screen waiting for the first status, such as a file another app handed over. */
    private var waiting: Screen? = null

    /** A picker or a system question is open: coming back from it must not lock the app. */
    var awayForSystem = false
        private set

    private var leftAtMs = 0L

    /** A circle app's box is open. It is part of the app, so time in it is not time away. */
    private var inBox = false

    /** The app went out of sight. [nowMs] counts while the phone sleeps. */
    fun left(nowMs: Long) {
        leftAtMs = nowMs
    }

    /** Back in sight. A picker or a settings page left open for long is leaving all the same. */
    fun cameBack(nowMs: Long) {
        if (app.appLock && awayForSystem && !inBox && leftAtMs > 0 && nowMs - leftAtMs > AWAY_LOCK_MS) locked = true
        leftAtMs = 0
    }

    fun settled() {
        awayForSystem = false
    }

    val words: Words get() = app.words()

    init {
        app.engine.observe(this)
    }

    val hasCircle: Boolean get() = status?.optBoolean("has_circle") == true

    val isAdmin: Boolean get() = status?.optString("role") == "admin"

    val canWrite: Boolean get() = status?.optString("role") != "reader"

    val features: List<String>
        get() {
            val list = app.engine.hello?.optJSONArray("features") ?: return emptyList()
            return (0 until list.length()).map { list.getString(it) }
        }

    fun attach(a: MainActivity, savedRoute: String?) {
        activity = a
        awayForSystem = false
        if (rootRoute == null) rootRoute = savedRoute
    }

    fun detach(a: MainActivity) {
        if (activity === a) activity = null
    }

    /** What to open after the system ended the app. */
    fun savedRoute(): String? = stack.lastOrNull { it.route != null }?.route

    // ---- the engine ----

    override fun onState(state: State, stopped: Stopped) {
        if (state == State.READY) refreshStatus()
        render()
    }

    override fun onRestarted() {
        said = words["attention.engine_restarted"]
        refreshStatus()
        render()
    }

    override fun onEvent(name: String, params: JSONObject) {
        join.onEvent(name, params)
        invite.onEvent(name, params)
        if (name in setOf("status.changed", "records.changed", "sync.done", "data.used", "attention.raised", "attention.cleared")) {
            refreshStatus()
        }
        stack.lastOrNull()?.event(name, params)
    }

    fun refreshStatus() {
        if (app.engine.state != State.READY || statusAsked) return
        statusAsked = true
        app.engine.request("circle.status") { r ->
            statusAsked = false
            val before = hasCircle
            val was = status
            when (r) {
                is Reply.Ok -> {
                    status = r.result
                    damaged = false
                }
                is Reply.Failed -> damaged = r.error.code == "home.damaged"
            }
            // The circle went away (left or deleted): nothing under it may stay on the stack.
            if (was != null && before && !hasCircle) reset()
            if (was == null || before != hasCircle) app.noteCircle(hasCircle)
            render()
        }
    }

    // ---- moving about ----

    fun push(screen: Screen) {
        stack.lastOrNull()?.scrollY = activity?.scrollY() ?: 0
        add(screen)
        render()
    }

    /** In place of the top screen. */
    fun replace(screen: Screen) {
        stack.removeLastOrNull()?.closed()
        add(screen)
        render()
    }

    fun pop() {
        stack.removeLastOrNull()?.closed()
        stack.lastOrNull()?.shown()
        render()
    }

    /** Throw the stack away; the next draw picks the right first screen. */
    fun reset() {
        while (stack.isNotEmpty()) stack.removeAt(stack.lastIndex).closed()
        render()
    }

    /** Throw the stack away and start from these, bottom first. */
    fun reset(vararg screens: Screen) {
        while (stack.isNotEmpty()) stack.removeAt(stack.lastIndex).closed()
        screens.forEach { add(it) }
        render()
    }

    /** Show [screen] now, or once the engine has said where this device stands. */
    fun openWhenReady(screen: Screen) {
        if (status == null || stack.isEmpty()) {
            waiting = screen
            render()
        } else {
            push(screen)
        }
    }

    /** One of the five tabs: Home stays underneath, so back goes there. */
    fun tab(index: Int) {
        if (stack.lastOrNull()?.tab == index && stack.size <= 2) return
        while (stack.isNotEmpty()) stack.removeAt(stack.lastIndex).closed()
        add(Tabs.open(0))
        if (index != 0) add(Tabs.open(index))
        render()
    }

    private fun add(screen: Screen) {
        screen.nav = this
        stack.add(screen)
        screen.shown()
    }

    /** Back one step. False at the bottom, where the system takes over. */
    fun back(): Boolean {
        val top = stack.lastOrNull() ?: return false
        if (locked) return false
        if (top.back()) {
            render()
            return true
        }
        if (stack.size <= 1) return false
        pop()
        return true
    }

    val canGoBack: Boolean get() = !locked && stack.size > 1

    fun open(route: String) {
        if (!hasCircle || stack.lastOrNull()?.route == route) return
        val screen = screenFor(route) ?: return
        if (screen.tab != null && screen is TabScreen) {
            tab(screen.tab!!)
        } else {
            push(screen)
        }
    }

    /** The records are gone: start over, straight into getting them back. */
    fun restoreFresh() {
        damaged = false
        status = null
        app.noteCircle(false)
        reset(org.kibiina.app.screens.WelcomeScreen(), org.kibiina.app.screens.RestoreWordsScreen())
        refreshStatus()
    }

    // ---- drawing ----

    /** Draw the top screen, or the state of the engine when it cannot answer yet. */
    fun render() {
        val a = activity ?: return
        if (a.isFinishing || a.isDestroyed) return
        // A screen that asks while it is drawn must not draw inside its own drawing.
        if (drawing) {
            redraw = true
            return
        }
        drawing = true
        try {
            draw(a)
        } finally {
            drawing = false
        }
        if (redraw) {
            redraw = false
            main.post { render() }
        }
    }

    private fun draw(a: MainActivity) {
        val page = Page(a)
        val engine = app.engine
        var shown: Screen? = null
        when {
            locked -> a.lockedPage(page)
            !app.languageChosen -> {
                if (stack.lastOrNull() !is org.kibiina.app.screens.LanguageScreen) {
                    add(org.kibiina.app.screens.LanguageScreen())
                }
                shown = stack.last()
            }
            engine.state == State.STOPPED -> stopped(page, engine.stopped)
            engine.state == State.RESTARTING -> page.state(Sign.WAIT, words["screen.engine.restarting"])
            engine.state != State.READY -> page.state(Sign.WAIT, words["screen.common.starting"])
            damaged -> {
                // Everything else reads the records, so only what helps with damage may stay.
                if (stack.none { it is org.kibiina.app.screens.DamagedScreen }) {
                    while (stack.isNotEmpty()) stack.removeAt(stack.lastIndex).closed()
                    add(org.kibiina.app.screens.DamagedScreen())
                }
                shown = stack.last()
            }
            status == null -> {
                refreshStatus()
                page.state(Sign.WAIT, words["screen.common.starting"])
            }
            else -> {
                if (stack.isEmpty()) {
                    add(rootScreen(this))
                    val saved = rootRoute
                    rootRoute = null
                    if (saved != null && hasCircle && Setup.done(app)) open(saved)
                }
                waiting?.let {
                    waiting = null
                    add(it)
                }
                shown = stack.last()
            }
        }
        shown?.let { screen ->
            if (app.phone.state.network == "none" && hasCircle) page.bar(words["screen.common.offline"])
            screen.render(page)
            said = null
            if (screen.tab != null && hasCircle) page.tabs(Tabs.bar(this, screen.tab!!))
        }
        a.present(page, shown)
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

    // ---- things every screen needs ----

    /** A sheet that says what will happen before it does; the button names the action. */
    fun confirm(title: String, body: String, action: String, yes: () -> Unit) {
        val a = activity ?: return
        AlertDialog.Builder(a)
            .setTitle(title)
            .setMessage(body)
            .setPositiveButton(action) { _, _ -> yes() }
            .setNegativeButton(words["screen.common.cancel"], null)
            .show()
    }

    /** Open a system screen or picker and hear what it answered. */
    fun pick(intent: Intent, done: (resultCode: Int, data: Intent?) -> Unit) {
        val a = activity ?: return
        val code = nextRequest++
        results[code] = done
        try {
            awayForSystem = true
            a.startActivityForResult(intent, code)
        } catch (_: ActivityNotFoundException) {
            results.remove(code)
            awayForSystem = false
            said = words.error("file.not_allowed")
            render()
        }
    }

    /** Open a circle app's box, and hear when it is gone. */
    fun openBox(intent: Intent, done: () -> Unit) {
        pick(intent) { result, _ ->
            inBox = false
            // It closed because the phone was left, not by its Close button: lock, as the app does.
            if (app.appLock && result != Activity.RESULT_OK) locked = true
            done()
        }
        inBox = awayForSystem
    }

    fun result(code: Int, resultCode: Int, data: Intent?) {
        awayForSystem = false
        results.remove(code)?.invoke(resultCode, data)
        render()
    }

    /** False on a phone with no camera: then there is no button to scan with. */
    val canScan: Boolean get() = app.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)

    /** Point the camera at a code. [done] is not called when the person gives up. */
    fun scan(kind: ScanKind, done: (String) -> Unit) {
        val intent = Intent(app, ScanActivity::class.java).putExtra(EXTRA_SCAN_KIND, kind.name)
        pick(intent) { result, data ->
            val text = data?.getStringExtra(EXTRA_SCANNED)
            if (result == Activity.RESULT_OK && text != null) done(text)
        }
    }

    fun allowed(permission: String): Boolean = app.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED

    /** What to do once the system's question is answered with a yes. */
    private var onAllowed: Pair<String, () -> Unit>? = null

    /** Ask for one permission, and go on with [then] if it is given. */
    fun permission(name: String, then: () -> Unit) {
        if (allowed(name)) {
            then()
            return
        }
        onAllowed = name to then
        permissions(name)
    }

    /** Ask the system for permissions, then redraw. */
    fun permissions(vararg names: String) {
        val a = activity ?: return
        awayForSystem = true
        a.requestPermissions(names, nextRequest++)
    }

    fun answered() {
        awayForSystem = false
        onAllowed?.let { (name, then) ->
            onAllowed = null
            if (allowed(name)) then()
        }
        render()
    }

    /** Start something outside the app: a share sheet, a settings page. */
    fun leave(intent: Intent) {
        val a = activity ?: return
        try {
            awayForSystem = true
            a.startActivity(intent)
        } catch (_: ActivityNotFoundException) {
            said = words.error("file.not_allowed")
            render()
        }
    }

    fun settings(action: String, own: Boolean = false) {
        val a = activity ?: return
        val intent = Intent(action)
        if (own) intent.data = Uri.fromParts("package", a.packageName, null)
        leave(intent)
    }

    fun errorText(e: EngineError): String =
        words.error(e.code, e.params.keys().asSequence().associateWith { e.params.get(it) })

    /** Date and time the way the phone writes them; "today" is left to the system. */
    fun time(ms: Long): String = DateUtils.formatDateTime(
        app,
        ms,
        DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_ALL,
    )

    fun date(ms: Long): String =
        DateUtils.formatDateTime(app, ms, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH)

    fun after(ms: Long, run: () -> Unit) {
        main.postDelayed(run, ms)
    }
}
