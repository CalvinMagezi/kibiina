package org.kibiina.app.screens

import android.app.Activity
import android.content.Intent
import android.net.Uri
import org.json.JSONArray
import org.json.JSONObject
import org.kibiina.app.files.FolderAccess
import org.kibiina.app.files.keepCarried
import org.kibiina.app.files.returnCarried
import org.kibiina.app.logic.Task
import org.kibiina.app.logic.ScanKind
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import org.kibiina.app.ui.Sign
import org.kibiina.app.ui.Typed
import kotlin.concurrent.thread

/** The eight words from the paper. Left or covered, the fields are cleared. */
class RestoreWordsScreen(private val deviceName: String? = null) : Screen() {
    override val secret = true
    private val eight = EightWords()
    private var cleared = false

    override fun shown() {
        eight.load(this)
    }

    override fun event(name: String, params: JSONObject) {
        if (name == "app.background" && !eight.empty) {
            eight.clear()
            cleared = true
        }
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.restore_words.title"])
        page.body(words["screen.restore_words.why"])
        page.muted(words["screen.words_check.english"])
        if (cleared) page.warning(Sign.WARN, words["screen.restore_words.cleared"])
        var button: android.widget.Button? = null
        eight.render(this, page) { button }
        button = page.main(words["screen.common.continue"], eight.words() != null) {
            eight.words()?.let { nav.push(RestoreFromScreen(it, deviceName)) }
        }
    }
}

/** Where the records live: the keeper, a shared folder or a saved file. */
class RestoreFromScreen(private val eight: List<String>, private val deviceName: String?) : Screen() {
    override val secret = true
    private val line = Typed()
    private var typing = false
    private var failed: String? = null
    private var picking = false

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.restore_from.title"])
        failed?.let { page.warning(Sign.STOP, it) }
        if (typing) {
            var button: android.widget.Button? = null
            page.field(words["screen.restore_from.type_address"], line, lines = 3, secret = true) { text ->
                button?.let { page.enable(it, text.isNotBlank()) }
            }
            button = page.main(words["screen.common.continue"], line.text.isNotBlank()) {
                start("keeper", link = line.text.trim())
            }
            return
        }
        if (nav.canScan) {
            page.choice(words["screen.restore_from.scan_address"], "") {
                nav.scan(ScanKind.KEEPER) { start("keeper", link = it) }
            }
        }
        page.choice(words["screen.restore_from.type_address"], "") {
            typing = true
            line.focused = true
            nav.render()
        }
        page.choice(words["screen.restore_from.folder"], "") { folder() }
        page.choice(words["screen.restore_from.file"], words["screen.restore_from.one_at_a_time"], !picking) { file() }
        if (needsAccess) {
            page.body(words["screen.permission.files"])
            page.secondary(words["screen.permission.allow"]) { FolderAccess.ask(nav) }
        }
    }

    private var needsAccess = false

    private fun folder() {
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
            if (path == null) failed = words.error("file.not_allowed") else start("folder", path = path)
        }
    }

    private fun file() {
        val pick = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
        nav.pick(pick) { result, data ->
            val uri = data?.data ?: return@pick
            if (result != Activity.RESULT_OK) return@pick
            picking = true
            nav.render()
            thread {
                val copy = runCatching { keepCarried(nav.app, uri) }
                nav.activity?.runOnUiThread {
                    picking = false
                    val file = copy.getOrNull()
                    if (file == null) {
                        failed = words.error("file.not_found")
                        nav.render()
                    } else {
                        start("file", path = file.path, original = uri)
                    }
                }
            }
        }
    }

    private fun start(source: String, link: String? = null, path: String? = null, original: Uri? = null) {
        val params = JSONObject().put("words", JSONArray(eight)).put("source", source)
        link?.let { params.put("link", it) }
        path?.let { params.put("path", it) }
        deviceName?.let { params.put("device_name", it) }
        nav.reset(WelcomeScreen(), RestoreProgressScreen(params, original))
    }
}

/**
 * Getting the records back, step by step. It goes on if this screen is left, and takes over
 * from another phone only when a person says that one is gone.
 */
class RestoreProgressScreen(private val params: JSONObject, private val original: Uri?) : Screen() {
    private var busySince = 0L
    private var done = false
    private var returned: Boolean? = null

    private val task: Task get() = nav.restore

    override fun shown() {
        if (!task.running && task.result == null && task.error == null) start(false)
    }

    private fun start(takeOver: Boolean) {
        task.clear()
        if (takeOver) params.put("take_over", true) else params.remove("take_over")
        task.start("restore.start", params)
    }

    override fun closed() {
        if (!task.running) task.clear()
    }

    // Once records are back there is nothing to go back to.
    override fun back(): Boolean = task.result != null

    override fun render(page: Page) {
        val result = task.result
        val error = task.error
        when {
            result != null -> finished(page, result)
            error != null -> stopped(page, error)
            else -> {
                page.title(words["screen.restore_progress.title"])
                progressView(page, words, task.progress, words["step.connect"])
                page.muted(words["screen.common.safe_to_leave"])
            }
        }
    }

    private fun stopped(page: Page, error: org.kibiina.app.engine.EngineError) {
        page.title(words["screen.restore_progress.title"])
        when (error.code) {
            "restore.turn_taken" -> {
                if (busySince == 0L) {
                    busySince = System.currentTimeMillis()
                    nav.after(TAKE_OVER_AFTER_MS) { nav.render() }
                }
                page.state(Sign.WARN, words["screen.restore_progress.busy"])
                page.main(words["screen.restore_progress.busy_wait"]) { start(false) }
                if (System.currentTimeMillis() - busySince >= TAKE_OVER_AFTER_MS) {
                    page.quiet(words["screen.restore_progress.take_over"]) {
                        nav.confirm(
                            words["screen.restore_progress.take_over"],
                            words["screen.restore_progress.take_over_warning"],
                            words["screen.restore_progress.take_over"],
                        ) { start(true) }
                    }
                }
            }
            "restore.stopped", "cancelled" -> {
                page.state(Sign.WARN, words["screen.restore_progress.stopped"])
                page.main(words["screen.restore_progress.resume"]) { start(false) }
            }
            else -> {
                page.state(Sign.STOP, say(error))
                if (error.code == "network.none") page.body(words["screen.common.same_network"])
                page.main(words["screen.common.try_again"]) {
                    task.clear()
                    nav.pop()
                    // The words are asked for again: they are not kept once a restore has failed.
                    nav.push(RestoreWordsScreen(params.optString("device_name").ifEmpty { null }))
                }
            }
        }
    }

    private fun finished(page: Page, result: JSONObject) {
        if (!done) {
            done = true
            Setup.set(nav.app, Setup.PLACE)
            nav.refreshStatus()
            // The engine wrote this device into the file it read; put that back where it came from.
            val from = original
            val path = params.optString("path")
            if (from != null && path.isNotEmpty()) {
                thread {
                    val ok = runCatching { returnCarried(nav.app, java.io.File(path), from) }.isSuccess
                    nav.activity?.runOnUiThread {
                        returned = ok
                        nav.render()
                    }
                }
            }
        }
        page.state(Sign.OK, words["screen.restore_done.title"])
        page.body(words["screen.restore_done.count", "count" to result.optLong("records")])
        if (result.has("newest_ms")) {
            page.body(words["screen.restore_done.newest", "date" to nav.date(result.optLong("newest_ms"))])
            page.muted(words["screen.restore_done.older_warning"])
        }
        if (params.optString("source") == "file") page.muted(words["screen.restore_done.no_pictures"])
        if (returned == false) {
            page.warning(Sign.WARN, words["screen.restore_done.keep_file"])
        }
        val keeper = nav.status?.optJSONObject("keeper")
        if (keeper != null && keeper.optBoolean("linked") && !keeper.optBoolean("reachable")) {
            page.warning(Sign.WARN, words["screen.restore_done.keeper_unknown"])
        }
        page.main(words["screen.restore_done.remove_lost"]) {
            task.clear()
            nav.reset(HomeScreen(), LostScreen { Setup.go(nav, Setup.PLACE) })
        }
        page.quiet(words["screen.restore_done.later"]) {
            task.clear()
            Setup.go(nav, Setup.PLACE)
        }
    }

    private companion object {
        const val TAKE_OVER_AFTER_MS = 2 * 60_000L
    }
}
