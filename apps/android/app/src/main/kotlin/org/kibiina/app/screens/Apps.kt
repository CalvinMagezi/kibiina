package org.kibiina.app.screens

import android.app.Activity
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.drawable.Icon
import android.net.Uri
import org.json.JSONObject
import org.kibiina.app.MainActivity
import org.kibiina.app.R
import org.kibiina.app.SHORTCUT
import org.kibiina.app.box.AppViewActivity
import org.kibiina.app.engine.Reply
import org.kibiina.app.files.TooBig
import org.kibiina.app.files.copyIncoming
import org.kibiina.app.files.incomingFile
import org.kibiina.app.logic.CircleApp
import org.kibiina.app.logic.Words
import org.kibiina.app.logic.publisherLines
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import org.kibiina.app.ui.Sign
import java.io.File
import kotlin.concurrent.thread

private fun stateSign(state: String): Sign? = when (state) {
    "update", "unknown_publisher" -> Sign.WARN
    "stopped", "withdrawn", "problem" -> Sign.STOP
    else -> null
}

/**
 * The circle's apps (design `apps`). With [incoming], a `.kibapp` file another app handed over,
 * it first asks whether to add it: any app can hand one over.
 */
class AppsScreen(private var incoming: File? = null) : Screen() {
    override val route = "apps"
    private var apps: List<CircleApp>? = null
    private var said: String? = null
    private var failed: String? = null
    private var working = false

    override fun shown() = load()

    override fun event(name: String, params: JSONObject) {
        if (name == "records.changed" || name == "sync.done") load()
    }

    override fun closed() {
        incoming?.delete()
    }

    private fun load() {
        ask("apps.list") { r ->
            when (r) {
                is Reply.Ok -> {
                    val list = CircleApp.list(r.result)
                    apps = list
                    nav.app.addedApps = list.filter { it.added && it.runnable }.map { it.name }
                }
                // Without a circle there is nothing to list, and the page says so itself.
                is Reply.Failed -> if (nav.hasCircle) failed = say(r.error)
            }
        }
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.apps.title"])
        said?.let { page.warning(Sign.OK, it) }
        failed?.let { page.warning(Sign.STOP, it) }
        if (working) page.state(Sign.WAIT, words["screen.common.checking"])
        val waiting = incoming
        if (waiting != null) {
            if (nav.status != null && !nav.hasCircle) {
                page.body(words["screen.carry.join_first"])
                page.main(words["screen.welcome.join"]) { nav.reset(WelcomeScreen()) }
                return
            }
            page.body(words["screen.apps.add_confirm"])
            page.main(words["screen.apps.add_file"], !working) { add(waiting) }
            page.quiet(words["screen.common.cancel"]) { nav.pop() }
            return
        }
        val list = apps ?: return
        if (list.isEmpty()) page.body(words["screen.apps.empty"])
        for (app in list) {
            page.item(app.name, words["screen.apps.state_${app.state}"], stateSign(app.state)) {
                nav.push(AppScreen(app.name))
            }
        }
        page.secondary(words["screen.apps.add_file"], !working) { choose() }
    }

    private fun choose() {
        val pick = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
        nav.pick(pick) { result, data ->
            val uri = data?.data
            if (result != Activity.RESULT_OK || uri == null) return@pick
            copyThenAdd(uri)
        }
    }

    private fun copyThenAdd(uri: Uri) {
        val from = incomingFile(Intent(Intent.ACTION_VIEW).setData(uri)) ?: return
        val context = nav.app
        working = true
        thread {
            val copy = runCatching { copyIncoming(context, from) }
            context.onMain {
                working = false
                val file = copy.getOrNull()
                if (file != null) {
                    add(file)
                } else {
                    val code = if (copy.exceptionOrNull() is TooBig) "file.too_large" else "file.not_found"
                    failed = words.error(code)
                    nav.render()
                }
            }
        }
    }

    private fun add(file: File) {
        working = true
        said = null
        failed = null
        nav.render()
        ask("apps.add_file", JSONObject().put("path", file.path)) { r ->
            working = false
            file.delete()
            incoming = null
            when (r) {
                is Reply.Ok -> said = words["screen.apps.file_added"]
                is Reply.Failed -> failed = say(r.error)
            }
            load()
        }
    }
}

/** One circle app (design `app`). With [openNow] it starts the app as soon as it may. */
class AppScreen(private val name: String, private var openNow: Boolean = false) : Screen() {
    override val route = "app:$name"
    private var app: CircleApp? = null
    private var admin = false
    private var loaded = false
    private var said: String? = null
    private var failed: String? = null
    private var working = false

    /** Opened from Home or a shortcut: closing the app goes back there, not to its details. */
    private var leaveAfter = openNow

    override fun shown() = load()

    override fun event(name: String, params: JSONObject) {
        if ((name == "records.changed" || name == "sync.done") && !working) load()
    }

    private fun load() {
        ask("apps.list") { r ->
            loaded = true
            when (r) {
                is Reply.Ok -> {
                    val list = CircleApp.list(r.result)
                    nav.app.addedApps = list.filter { it.added && it.runnable }.map { it.name }
                    app = list.firstOrNull { it.name == this.name }
                    admin = r.result.optBoolean("admin")
                }
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }

    override fun render(page: Page) {
        // Only from here: a locked app draws the lock, not this screen.
        if (openNow) {
            openNow = false
            open()
        }
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(name)
        said?.let { page.warning(Sign.OK, it) }
        failed?.let { page.warning(Sign.STOP, it) }
        if (working) {
            page.state(Sign.WAIT, words["screen.apps.getting"])
            page.progress(null, null)
            return
        }
        val a = app
        if (a == null) {
            if (loaded && failed == null) page.body(words.error("app.unknown"))
            return
        }
        when {
            a.state == "new" && a.vouched -> {
                page.body(words["screen.apps.vouched"])
                page.body(words["screen.apps.box"])
                page.main(words["screen.apps.add", "size" to Words.size(a.bytes ?: 0)]) { install(null) }
            }
            a.state == "new" || a.state == "unknown_publisher" -> {
                page.body(words["screen.apps.compare"])
                for (line in publisherLines(a.publisher)) page.heading(line)
                page.body(words["screen.apps.box"])
                page.main(words["screen.apps.codes_match"]) { install(a.publisher) }
            }
            a.state == "ready" -> {
                page.main(words["screen.apps.open"]) { open() }
                page.secondary(words["screen.apps.shortcut"]) { shortcut() }
                goBack(page, a)
                remove(page)
            }
            a.state == "update" -> {
                page.main(words["screen.apps.update", "size" to Words.size(a.bytes ?: 0)]) { update() }
                page.secondary(words["screen.apps.open"]) { open() }
                goBack(page, a)
                remove(page)
            }
            else -> {
                page.state(Sign.STOP, words["screen.apps.${a.state}_body"])
                if (a.state == "stopped") goBack(page, a)
                if (a.added || a.state == "problem") remove(page)
            }
        }
        if (admin) everyone(page, a)
    }

    private fun goBack(page: Page, a: CircleApp) {
        if (!a.canGoBack) return
        page.secondary(words["screen.apps.go_back"]) {
            nav.confirm(words["screen.apps.go_back_title"], words["screen.apps.go_back_body"], words["screen.apps.go_back"]) {
                act("apps.rollback")
            }
        }
    }

    private fun remove(page: Page) {
        page.secondary(words["screen.apps.remove"]) {
            nav.confirm(words["screen.apps.remove_title"], words["screen.apps.remove_body"], words["screen.apps.remove"]) {
                act("apps.remove", JSONObject().put("confirm", true))
            }
        }
    }

    /** What only the person who looks after the circle may say. */
    private fun everyone(page: Page, a: CircleApp) {
        if (a.state == "withdrawn") return
        page.heading(words["screen.apps.everyone"])
        val version = a.version
        if (a.runnable && !a.vouched) {
            page.secondary(words["screen.apps.vouch"]) { act("apps.vouch", done = "screen.apps.vouched_done") }
        }
        if (a.runnable && version != null) {
            page.secondary(words["screen.apps.stop"]) {
                nav.confirm(words["screen.apps.stop_title"], words["screen.apps.stop_body"], words["screen.apps.stop"]) {
                    act("apps.stop", JSONObject().put("version", version))
                }
            }
        }
        page.secondary(words["screen.apps.withdraw"]) {
            nav.confirm(words["screen.apps.withdraw_title"], words["screen.apps.withdraw_body"], words["screen.apps.withdraw"]) {
                act("apps.withdraw", JSONObject().put("confirm", true))
            }
        }
    }

    private fun act(cmd: String, params: JSONObject = JSONObject(), done: String? = null) {
        if (working) return
        working = true
        said = null
        failed = null
        nav.render()
        ask(cmd, params.put("app", name)) { r ->
            working = false
            when (r) {
                is Reply.Ok -> said = done?.let { words[it] }
                is Reply.Failed -> failed = say(r.error)
            }
            load()
        }
    }

    private fun install(pin: String?) {
        act("apps.install", JSONObject().apply { if (pin != null) put("pin", pin) })
    }

    private fun update() = act("apps.update", done = "screen.apps.updated")

    private fun open() {
        if (working) return
        failed = null
        ask("apps.open", JSONObject().put("app", name)) { r ->
            when (r) {
                is Reply.Ok -> show(r.result.optString("url"))
                is Reply.Failed -> {
                    leaveAfter = false
                    failed = say(r.error)
                    load()
                }
            }
        }
    }

    private fun show(url: String) {
        // The app may have locked, or gone to the background, while the engine answered.
        val activity = nav.activity ?: return
        if (nav.locked || nav.stack.lastOrNull() !== this) return
        val box = AppViewActivity.intent(
            activity,
            url,
            title = name,
            close = words["screen.common.close"],
            reopen = words["screen.apps.reopen"],
            lock = nav.app.appLock,
        )
        nav.openBox(box) {
            // The server for it is closed with its box.
            nav.app.engine.request("apps.close", JSONObject().put("app", name)) {}
            if (leaveAfter && !nav.locked) nav.pop() else load()
        }
    }

    /** A button on the phone's home screen that opens this app, through the app's own lock. */
    private fun shortcut() {
        val context = nav.activity ?: return
        val manager = context.getSystemService(ShortcutManager::class.java) ?: return
        if (!manager.isRequestPinShortcutSupported) {
            failed = words.error("file.not_allowed")
            nav.render()
            return
        }
        val open = Intent(context, MainActivity::class.java)
            .setAction(Intent.ACTION_MAIN)
            .putExtra(org.kibiina.app.EXTRA_OPEN, SHORTCUT + name)
        val info = ShortcutInfo.Builder(context, SHORTCUT + name)
            .setShortLabel(name)
            .setIcon(Icon.createWithResource(context, R.mipmap.ic_launcher))
            .setIntent(open)
            .build()
        manager.requestPinShortcut(info, null)
    }
}
