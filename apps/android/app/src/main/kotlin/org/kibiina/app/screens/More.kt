package org.kibiina.app.screens

import android.app.Activity
import android.app.KeyguardManager
import android.content.Intent
import android.provider.Settings
import org.json.JSONArray
import org.json.JSONObject
import org.kibiina.app.engine.Reply
import org.kibiina.app.files.FolderAccess
import org.kibiina.app.files.shareText
import org.kibiina.app.logic.Task
import org.kibiina.app.logic.Words
import org.kibiina.app.logic.objects
import org.kibiina.app.logic.strings
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import org.kibiina.app.ui.Sign
import org.kibiina.app.ui.TabScreen
import org.kibiina.app.ui.Typed
import java.io.File
import java.io.IOException
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

class MoreScreen : TabScreen(4) {
    override val route = "more"

    override fun render(page: Page) {
        page.title(words["screen.more.title"])
        fun row(key: String, open: () -> Screen) = page.item(words[key], "") { nav.push(open()) }
        row("screen.more.apps") { AppsScreen() }
        page.heading(words["screen.more.group_data"])
        row("screen.more.data") { DataScreen() }
        row("screen.more.keeper") { if (nav.isAdmin) KeeperScreen() else LinkScreen() }
        row("screen.more.carry") { CarryScreen() }
        row("screen.more.export") { ExportScreen() }
        page.heading(words["screen.more.group_safety"])
        row("screen.more.words") { WordsScreen() }
        row("screen.more.lock") { LockScreen() }
        page.heading(words["screen.more.group_device"])
        row("screen.more.language") { LanguageScreen(fromMore = true) }
        row("screen.more.updates") { UpdatesScreen() }
        row("screen.more.leave") { LeaveScreen() }
        row("screen.more.delete") { DeleteScreen() }
        page.heading(words["screen.more.group_help"])
        row("screen.more.doctor") { DoctorScreen() }
        row("screen.more.about") { AboutScreen() }
    }
}

/** How much data is spent, and when. */
class DataScreen : Screen() {
    override val route = "data"
    private var settings: JSONObject? = null
    private var failed: String? = null

    override fun shown() {
        ask("settings.get") { r -> if (r is Reply.Ok) settings = r.result else if (r is Reply.Failed) failed = say(r.error) }
        nav.refreshStatus()
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.more.data"])
        failed?.let { page.warning(Sign.STOP, it) }
        val s = settings ?: return
        page.switch(words["screen.data.wifi_only"], s.optBoolean("wifi_only")) { on -> set(JSONObject().put("wifi_only", on)) }
        val limit = s.optLong("daily_limit_bytes")
        val shown = if (limit > 0) words["screen.data.limit", "size" to Words.size(limit)] else words["screen.data.limit_none"]
        page.heading(shown)
        for (n in listOf(0L, 1_000_000L, 5_000_000L, 20_000_000L, 100_000_000L)) {
            val name = if (n == 0L) words["screen.data.limit_none"] else Words.size(n)
            page.radio(name, "", limit == n) { set(JSONObject().put("daily_limit_bytes", n)) }
        }
        val used = nav.status?.optLong("data_today_bytes") ?: 0
        page.body(words["screen.data.used_today", "size" to Words.size(used)])
        if (limit > 0 && used >= limit) page.warning(Sign.WARN, words["screen.data.limit_reached"])
        page.secondary(words["screen.data.battery"]) { nav.settings(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS) }
        val paused = s.optBoolean("paused")
        page.main(words[if (paused) "screen.data.resume" else "screen.data.pause"]) {
            ask(if (paused) "sync.resume" else "sync.pause") { r ->
                if (r is Reply.Failed) failed = say(r.error) else shown()
            }
        }
    }

    private fun set(change: JSONObject) {
        ask("settings.set", change) { r ->
            when (r) {
                is Reply.Ok -> settings = r.result
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }
}

/** Ask for the phone's screen lock to open the app. */
class LockScreen : Screen() {
    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.more.lock"])
        val keyguard = nav.app.getSystemService(KeyguardManager::class.java)
        if (!keyguard.isDeviceSecure) {
            page.body(words["screen.lock.no_lock"])
            page.main(words["screen.permission.open_settings"]) { nav.settings(Settings.ACTION_SECURITY_SETTINGS) }
            return
        }
        page.switch(words["screen.lock.on"], nav.app.appLock) { on ->
            // Turning it on or off asks for the screen lock itself.
            nav.activity?.confirmCredential { ok ->
                if (ok) nav.app.appLock = on
                nav.render()
            }
            nav.render()
        }
    }
}

/** The eight words: test them, or make new ones. */
class WordsScreen(private val startNew: Boolean = false) : Screen() {
    override val route = "words"
    override val secret: Boolean get() = typing
    private var typing = false
    private var asked = false
    private var failed: String? = null
    private var said: String? = null
    private var making = false
    private val eight = EightWords()

    private val task: Task get() = nav.job
    private val mine: Boolean get() = nav.jobOwner == this

    override fun shown() {
        nav.refreshStatus()
        if (startNew && !asked) confirmNew()
    }

    override fun back(): Boolean {
        if (!typing) return false
        typing = false
        eight.clear()
        return true
    }

    override fun closed() {
        if (mine && !task.running) task.clear()
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { if (!back()) nav.pop() else nav.render() }
        page.title(words["screen.more.words"])
        if (!nav.isAdmin) {
            page.body(words["screen.words.not_yours"])
            return
        }
        failed?.let { page.warning(Sign.STOP, it) }
        said?.let { page.warning(Sign.OK, it) }
        if ((nav.status?.optLong("unsent") ?: 0) > 0) page.muted(words["screen.words.send_first"])
        if (mine && task.running) {
            progressView(page, words, task.progress, words["step.check"])
            return
        }
        val result = if (mine) task.result else null
        val error = if (mine) task.error else null
        if (result != null) {
            if (result.optBoolean("passed")) page.state(Sign.OK, words["screen.words.passed"]) else page.state(Sign.WARN, words["screen.words.differs"])
        }
        if (error != null) {
            page.warning(Sign.STOP, say(error))
            if (error.code == "restore.nothing_found") page.body(words["screen.words.need_place"])
        }
        if (typing) {
            var button: android.widget.Button? = null
            eight.render(this, page) { button }
            button = page.main(words["screen.words.test"], eight.words() != null) { test() }
            return
        }
        if (making) page.state(Sign.WAIT, words["screen.common.checking"])
        page.secondary(words["screen.words.new"], !making) { confirmNew() }
        page.main(words["screen.words.test"]) {
            typing = true
            task.clear()
            eight.load(this)
            nav.render()
        }
    }

    private fun test() {
        val all = eight.words() ?: return
        typing = false
        nav.jobOwner = this
        task.clear()
        eight.clear()
        task.start("words.test", JSONObject().put("words", JSONArray(all))) { nav.refreshStatus() }
    }

    private fun confirmNew() {
        asked = true
        nav.confirm(words["screen.words.new_title"], words["screen.words.new_body"], words["screen.words.new_do"]) {
            making = true
            failed = null
            nav.render()
            ask("words.new") { r ->
                making = false
                when (r) {
                    is Reply.Ok -> {
                        nav.eightWords = r.result.optJSONArray("words").strings()
                        showNew()
                    }
                    is Reply.Failed -> failed = say(r.error)
                }
            }
        }
    }

    private fun showNew() {
        nav.push(
            WordsShowScreen {
                nav.replace(
                    WordsCheckScreen(onBack = { nav.replace(WordsShowScreen { nav.pop() }) }) {
                        nav.pop()
                    },
                )
            },
        )
    }
}

/** Each check the engine runs, with a fix where the app can give one. */
class DoctorScreen : Screen() {
    override val route = "doctor"
    private var askKeeper = false
    private var checks: List<JSONObject>? = null
    private var failed: String? = null

    private val task: Task get() = nav.job
    private val mine: Boolean get() = nav.jobOwner == this

    override fun shown() {
        if (checks == null) run()
    }

    private fun run() {
        nav.jobOwner = this
        task.clear()
        failed = null
        task.start("doctor.run", JSONObject().put("keeper", askKeeper)) { r ->
            when (r) {
                is Reply.Ok -> checks = r.result.optJSONArray("checks").objects()
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.more.doctor"])
        failed?.let { page.warning(Sign.STOP, it) }
        if (mine && task.running) {
            page.state(Sign.WAIT, words["screen.doctor.checking"])
            return
        }
        val all = checks ?: return
        val bad = all.filter { !it.optBoolean("ok") }
        if (bad.isEmpty()) page.state(Sign.OK, words["screen.doctor.fine"]) else page.heading(words["screen.doctor.problems"])
        for (check in all) {
            val ok = check.optBoolean("ok")
            page.warning(if (ok) Sign.OK else Sign.STOP, words["check.${check.optString("code")}"])
            val fix = check.optString("fix")
            if (!ok && fix.isNotEmpty()) page.secondary(words["fix.$fix"]) { fix(fix) }
        }
        page.switch(words["screen.doctor.ask_keeper"], askKeeper) { on ->
            askKeeper = on
            run()
        }
        page.secondary(words["screen.doctor.report"]) { nav.push(ReportScreen()) }
        page.main(words["screen.common.try_again"]) { run() }
    }

    private fun fix(code: String) {
        when (code) {
            "start_or_join" -> nav.reset(WelcomeScreen())
            "link_keeper" -> nav.push(LinkScreen())
            "check_wifi" -> nav.settings(Settings.ACTION_WIFI_SETTINGS)
            "check_folder" -> nav.tab(2)
            "add_device" -> if (nav.isAdmin) nav.push(InviteScreen()) else nav.tab(3)
            "test_words" -> nav.push(WordsScreen())
            "set_clock" -> nav.settings(Settings.ACTION_DATE_SETTINGS)
            "free_space" -> nav.push(FreeSpaceScreen())
            "restart" -> {
                nav.app.engine.shutdown()
                nav.app.engine.start()
                nav.pop()
            }
            "restore" -> nav.push(DamagedScreen())
        }
    }
}

/** The whole report as text, before anything leaves the phone. */
class ReportScreen : Screen() {
    private var text: String? = null
    private var failed: String? = null

    override fun shown() {
        ask("report.build") { r ->
            when (r) {
                is Reply.Ok -> text = r.result.optString("text")
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.report.title"])
        page.body(words["screen.report.about"])
        failed?.let { page.warning(Sign.STOP, it) }
        val report = text ?: return
        // Only what is shown is sent.
        page.code(report)
        page.main(words["screen.report.share"]) { shareText(nav, "kibiina-report.txt", report, words["screen.report.share"]) }
    }
}

/** Everything as plain files anyone can read, into a folder the person picks. */
class ExportScreen : Screen() {
    private var folder: File? = null
    private var needsAccess = false
    private var failed: String? = null

    private val task: Task get() = nav.job
    private val mine: Boolean get() = nav.jobOwner == this

    override fun closed() {
        if (mine && !task.running) task.clear()
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.export.title"])
        page.warning(Sign.WARN, words["screen.export.warning"])
        failed?.let { page.warning(Sign.STOP, it) }
        if (mine && task.running) {
            progressView(page, words, task.progress, words["step.write"])
            return
        }
        val result = if (mine) task.result else null
        if (result != null) {
            page.state(Sign.OK, words["screen.export.done", "name" to folder?.name.orEmpty()])
            page.main(words["screen.common.close"]) { nav.pop() }
            return
        }
        if (mine) task.error?.let { page.warning(Sign.STOP, say(it)) }
        if (needsAccess) {
            page.body(words["screen.permission.files"])
            page.secondary(words["screen.permission.allow"]) { FolderAccess.ask(nav) }
        }
        val into = folder
        if (into != null) page.fact(words["screen.export.choose"], into.path) { choose() }
        if (into == null) {
            page.main(words["screen.export.choose"]) { choose() }
        } else {
            page.main(words["screen.export.do"]) {
                nav.jobOwner = this
                task.clear()
                task.start("transfer.readable", JSONObject().put("to", into.path))
            }
        }
    }

    private fun choose() {
        if (!FolderAccess.granted(nav)) {
            needsAccess = true
            nav.render()
            return
        }
        needsAccess = false
        nav.pick(FolderAccess.pick()) { result, data ->
            val tree = data?.data ?: return@pick
            if (result != Activity.RESULT_OK) return@pick
            val path = FolderAccess.path(tree)
            if (path == null) {
                failed = words.error("file.not_allowed")
                return@pick
            }
            val day = SimpleDateFormat("yyyy-MM-dd-HHmm", Locale.ROOT).format(Date())
            folder = File(path, "kibiina-export-$day")
            if (mine) task.clear()
        }
    }
}

/** Leave the circle. Refused while this phone is the only copy or the only one looking after it. */
class LeaveScreen : Screen() {
    private var preview: JSONObject? = null
    private var lastAdmin = false
    private var working = false
    private var failed: String? = null
    private var stillListed = false

    override fun shown() {
        ask("circle.delete_preview") { r -> if (r is Reply.Ok) preview = r.result else if (r is Reply.Failed) failed = say(r.error) }
        ask("devices.list") { r ->
            if (r is Reply.Ok) {
                val all = org.kibiina.app.logic.Devices.of(r.result)
                lastAdmin = all.firstOrNull { it.me }?.let { org.kibiina.app.logic.lastAdmin(all, it) } == true &&
                    all.count { !it.removed } > 1
            }
        }
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.leave.title", "circle" to nav.status?.optString("circle_name").orEmpty()])
        failed?.let { page.warning(Sign.STOP, it) }
        if (working) {
            page.state(Sign.WAIT, words["screen.common.checking"])
            return
        }
        val p = preview ?: return
        page.body(words["screen.leave.body"])
        val unsent = p.optLong("unsent")
        val onlyCopy = p.optBoolean("last_copy")
        if (lastAdmin) page.warning(Sign.STOP, words["screen.leave.last_admin"])
        if (onlyCopy) page.warning(Sign.STOP, words["screen.leave.only_copy"])
        if (unsent > 0) {
            page.warning(Sign.WARN, words["screen.leave.unsent", "count" to unsent])
            page.secondary(words["screen.home.send_now"]) {
                ask("sync.now") { r ->
                    if (r is Reply.Failed) failed = say(r.error)
                    shown()
                }
            }
        }
        if (nav.app.phone.state.network == "none") page.muted(words["screen.leave.needs_send"])
        page.main(words["screen.leave.do"], !lastAdmin && !onlyCopy) {
            nav.confirm(words["screen.leave.title", "circle" to nav.status?.optString("circle_name").orEmpty()], words["screen.leave.body"], words["screen.leave.do"]) {
                leave()
            }
        }
    }

    private fun leave() {
        working = true
        failed = null
        nav.render()
        nav.app.engine.request("circle.leave", JSONObject().put("confirm", true)) { r ->
            working = false
            when (r) {
                is Reply.Ok -> {
                    nav.app.forgetCircle()
                    stillListed = r.result.optBoolean("still_listed")
                    if (stillListed) nav.said = words["screen.leave.still_listed"]
                    Setup.set(nav.app, Setup.DONE)
                    nav.reset()
                    nav.refreshStatus()
                }
                is Reply.Failed -> {
                    failed = say(r.error)
                    nav.render()
                }
            }
        }
    }
}

/** Delete this phone's copy, only after the circle's name is typed. */
class DeleteScreen : Screen() {
    private var preview: JSONObject? = null
    private val typed = Typed()
    private var failed: String? = null
    private var working = false

    override fun shown() {
        ask("circle.delete_preview") { r -> if (r is Reply.Ok) preview = r.result else if (r is Reply.Failed) failed = say(r.error) }
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.delete.title"])
        val name = nav.status?.optString("circle_name").orEmpty()
        page.body(words["screen.delete.body"])
        failed?.let { page.warning(Sign.STOP, it) }
        val p = preview ?: return
        if (p.optBoolean("last_copy")) page.warning(Sign.STOP, words["screen.delete.last_copy"])
        val unsent = p.optLong("unsent")
        if (unsent > 0) page.warning(Sign.WARN, words["screen.leave.unsent", "count" to unsent])
        var button: android.widget.Button? = null
        page.field(words["screen.delete.type_name", "circle" to name], typed) { text ->
            button?.let { page.enable(it, text.trim() == name && !working) }
        }
        button = page.main(words["screen.delete.do"], typed.text.trim() == name && !working) { delete() }
    }

    private fun delete() {
        working = true
        nav.render()
        nav.app.engine.request("circle.delete_local", JSONObject().put("confirm", true)) { r ->
            working = false
            when (r) {
                is Reply.Ok -> {
                    nav.app.forgetCircle()
                    Setup.set(nav.app, Setup.DONE)
                    nav.reset()
                    nav.refreshStatus()
                }
                is Reply.Failed -> {
                    failed = say(r.error)
                    nav.render()
                }
            }
        }
    }
}

class AboutScreen : Screen() {
    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.about.title"])
        page.body(words["screen.about.what"])
        val version = nav.app.packageManager.getPackageInfo(nav.app.packageName, 0).versionName.orEmpty()
        page.muted(words["screen.about.version", "version" to version])
        page.secondary(words["screen.about.licences"]) { nav.push(LicencesScreen()) }
    }
}

/** The licences of what is in the app, kept on the phone so that no network is needed. */
class LicencesScreen : Screen() {
    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.about.licences"])
        val folder = "licences"
        for (name in nav.app.assets.list(folder).orEmpty().sorted()) {
            page.heading(name.removePrefix("LICENSE-"))
            page.code(nav.app.assets.open("$folder/$name").bufferedReader().use { it.readText() })
        }
        page.secondary(words["screen.about.other_software"]) { nav.push(OtherSoftwareScreen()) }
    }
}

/** How much of the long list of others' licences is drawn at once, for a phone with little memory. */
private const val NOTICES_PAGE = 24_000

/** The licences of the software the engine is built from, a page at a time (G-613). */
class OtherSoftwareScreen : Screen() {
    private var shown = NOTICES_PAGE

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.about.other_software"])
        val all = nav.app.assets.open("notices/third-party.txt").bufferedReader().use { it.readText() }
        // Whole lines only.
        var from = 0
        while (from < minOf(shown, all.length)) {
            val to = all.indexOf('\n', minOf(from + NOTICES_PAGE, all.length) - 1).let { if (it < 0) all.length else it + 1 }
            page.code(all.substring(from, to))
            from = to
        }
        if (from < all.length) {
            page.secondary(words["screen.about.more_text"]) {
                shown = from + NOTICES_PAGE
                nav.render()
            }
        }
    }
}
