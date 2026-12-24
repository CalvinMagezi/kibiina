package org.kibiina.app.screens

import android.app.Activity
import android.content.Intent
import org.json.JSONObject
import org.kibiina.app.engine.Reply
import org.kibiina.app.files.incomingFile
import org.kibiina.app.files.shareFile
import org.kibiina.app.files.shareFolder
import org.kibiina.app.logic.Task
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import org.kibiina.app.ui.Sign
import org.kibiina.app.ui.TabScreen
import java.io.File
import java.io.IOException
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlin.concurrent.thread

/** Chat apps often refuse files over this. */
private const val LARGE = 16L * 1024 * 1024

/** The name a saved file is given: the circle's plain letters and the day. */
fun carryName(circle: String, ms: Long): String {
    val name = circle.filter { it.code < 128 && (it.isLetterOrDigit() || it == '-') }
    val day = SimpleDateFormat("yyyy-MM-dd", Locale.ROOT).format(Date(ms))
    return "${name.ifEmpty { "kibiina" }}-$day.circle"
}

/** Save or open a file that carries the records, with no network at all. */
class CarryScreen : Screen() {
    override val route = "carry"
    private var said: String? = null
    private var failed: String? = null
    private var made: File? = null
    private var large = false
    private var working = false

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.carry.title"])
        page.body(words["screen.carry.about"])
        said?.let { page.warning(Sign.OK, it) }
        failed?.let { page.warning(Sign.STOP, it) }
        if (large) page.warning(Sign.WARN, words["screen.carry.large"])
        if (working) page.state(Sign.WAIT, words["screen.common.checking"])
        page.secondary(words["screen.carry.save"], !working) { export { save(it) } }
        page.secondary(words["screen.scan.file"], !working) { open() }
        page.main(words["screen.carry.share"], !working) {
            export { shareFile(nav, it, "application/octet-stream", words["screen.carry.share"]) }
        }
        // Pictures are what makes it big.
        if (large && !working && "photos" in nav.features) {
            page.quiet(words["screen.carry.without_pictures"]) {
                export(pictures = false) {
                    shareFile(nav, it, "application/octet-stream", words["screen.carry.share"])
                }
            }
        }
    }

    private fun export(pictures: Boolean = true, then: (File) -> Unit) {
        if (working) return
        working = true
        said = null
        failed = null
        nav.render()
        val folder = shareFolder(nav.app)
        folder.deleteRecursively()
        folder.mkdirs()
        val to = File(folder, carryName(nav.status?.optString("circle_name").orEmpty(), System.currentTimeMillis()))
        ask("transfer.export", JSONObject().put("to", to.path).put("pictures", pictures)) { r ->
            working = false
            when (r) {
                is Reply.Ok -> {
                    large = r.result.optLong("bytes") > LARGE
                    made = to
                    then(to)
                }
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }

    /** Let the person choose where the file goes. */
    private fun save(file: File) {
        val create = Intent(Intent.ACTION_CREATE_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType("application/octet-stream")
            .putExtra(Intent.EXTRA_TITLE, file.name)
        nav.pick(create) { result, data ->
            val uri = data?.data
            if (result != Activity.RESULT_OK || uri == null) return@pick
            thread {
                val ok = runCatching {
                    (nav.app.contentResolver.openOutputStream(uri, "wt") ?: throw IOException("cannot write")).use { out ->
                        file.inputStream().use { it.copyTo(out) }
                    }
                }.isSuccess
                nav.activity?.runOnUiThread {
                    if (ok) said = words["screen.carry.saved", "name" to file.name] else failed = words.error("disk.full")
                    nav.render()
                }
            }
        }
    }

    private fun open() {
        val pick = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
        nav.pick(pick) { result, data ->
            val uri = data?.data
            if (result != Activity.RESULT_OK || uri == null) return@pick
            val intent = Intent(Intent.ACTION_VIEW).setData(uri)
            incomingFile(intent)?.let { nav.activity?.takeFile(intent) }
        }
    }
}

/**
 * A file another app handed over. Nothing is read into the circle without a yes, since any app
 * can hand one over.
 */
class CarryInScreen(private val file: File?, private val problem: String?) : Screen() {
    private var reading = false
    private var said: String? = null

    override fun closed() {
        file?.delete()
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.carry.title"])
        val path = file
        val done = said
        when {
            done != null -> {
                page.state(Sign.OK, done)
                page.main(words["screen.common.close"]) { nav.pop() }
            }
            problem != null -> {
                page.state(Sign.STOP, problem)
                page.main(words["screen.common.close"]) { nav.pop() }
            }
            path == null || reading || nav.status == null -> page.state(Sign.WAIT, words["screen.carry.reading"])
            !nav.hasCircle -> {
                page.body(words["screen.carry.join_first"])
                page.main(words["screen.welcome.join"]) { nav.reset(WelcomeScreen()) }
                page.quiet(words["screen.welcome.restore"]) {
                    nav.reset(WelcomeScreen(), NameDeviceScreen { name -> nav.push(RestoreWordsScreen(name)) })
                }
            }
            else -> {
                page.body(words["screen.carry.confirm"])
                page.main(words["screen.common.continue"]) { import(path) }
                page.quiet(words["screen.common.cancel"]) { nav.pop() }
            }
        }
    }

    private fun import(path: File) {
        reading = true
        nav.render()
        ask("transfer.import", JSONObject().put("from", path.path)) { r ->
            reading = false
            said = when (r) {
                is Reply.Ok -> r.result.optLong("new_records").let { n ->
                    if (n > 0) words["screen.carry.got", "count" to n] else words["screen.carry.nothing_new"]
                }
                is Reply.Failed -> if (r.error.code == "code.damaged") words["screen.carry.damaged"] else say(r.error)
            }
        }
    }
}
