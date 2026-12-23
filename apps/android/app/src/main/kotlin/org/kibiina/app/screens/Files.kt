package org.kibiina.app.screens

import android.app.Activity
import org.json.JSONObject
import org.kibiina.app.engine.Reply
import org.kibiina.app.files.FolderAccess
import org.kibiina.app.logic.Task
import org.kibiina.app.logic.Words
import org.kibiina.app.logic.longOrNull
import org.kibiina.app.logic.objects
import org.kibiina.app.logic.strings
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import org.kibiina.app.ui.Sign
import org.kibiina.app.ui.TabScreen
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

private fun skipped(screen: Screen, page: Page, result: JSONObject) {
    val left = result.optJSONArray("skipped").objects()
    if (left.isEmpty()) return
    page.warning(Sign.WARN, screen.words["screen.files.skipped", "count" to left.size])
    for (one in left.take(20)) page.muted("${one.optString("path")}: ${screen.words["skip.${one.optString("why")}"]}")
}

/** Kept folders, the files in them and what else the circle holds. */
class FilesScreen : TabScreen(2) {
    override val route = "files"
    private var folders: List<String> = emptyList()
    private var files: List<JSONObject> = emptyList()
    private var loaded = false
    private var failed: String? = null
    private var needsAccess = false

    private val task: Task get() = nav.job

    private val mine: Boolean get() = nav.jobOwner == OWNER

    override fun shown() = load()

    override fun event(name: String, params: JSONObject) {
        if (name == "files.changed") load()
    }

    private fun load() {
        ask("files.list") { r ->
            when (r) {
                is Reply.Ok -> {
                    folders = r.result.optJSONArray("folders").strings()
                    files = r.result.optJSONArray("files").objects()
                    loaded = true
                    failed = null
                }
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }

    override fun render(page: Page) {
        page.title(words["screen.nav.files"])
        failed?.let { page.warning(Sign.STOP, it) }
        if (mine) {
            val result = task.result
            val error = task.error
            if (task.running) progressView(page, words, task.progress, words["step.write"])
            if (result != null) {
                page.warning(Sign.OK, words["screen.add_note.saved"])
                skipped(this, page, result)
            }
            if (error != null) page.warning(Sign.STOP, say(error))
        }
        if (!loaded) {
            page.muted(words["screen.common.checking"])
            return
        }
        if (folders.isEmpty() && files.isEmpty()) {
            page.body(words["screen.files.empty"])
            page.muted(words["screen.files.empty_about"])
        }
        for (folder in folders) {
            if (File(folder).isDirectory) {
                page.item(folder.substringAfterLast('/'), folder, Sign.OK) { keep(folder) }
            } else {
                page.item(folder.substringAfterLast('/'), words["screen.files.folder_gone"], Sign.WARN) { choose() }
            }
        }
        for (file in files.take(200)) {
            val state = file.optString("state")
            val bytes = Words.size(file.optLong("bytes"))
            val about = when (state) {
                "not_sent" -> words["screen.files.waiting", "size" to bytes]
                "changed_twice" -> words["screen.versions.two_changes"]
                else -> words["screen.files.kept", "time" to nav.time(file.optLong("ms"))] + ", " + bytes
            }
            val sign = when (state) {
                "not_sent" -> Sign.WAIT
                "changed_twice" -> Sign.WARN
                else -> null
            }
            page.item(file.optString("path"), about, sign) { nav.push(VersionsScreen(file.optString("path"), folders)) }
        }
        if (files.isNotEmpty()) {
            page.secondary(words["screen.fetch.title"]) { nav.push(FetchScreen()) }
            page.link(words["screen.free_space.title"]) { nav.push(FreeSpaceScreen()) }
            page.link(words["screen.sweep.title"]) { nav.push(SweepScreen()) }
        }
        if (needsAccess) {
            page.body(words["screen.permission.files"])
            page.secondary(words["screen.permission.allow"]) { FolderAccess.ask(nav) }
        }
        if (nav.canWrite) page.main(words["screen.files.keep_folder"], !task.running) { choose() }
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
            if (path == null) failed = words.error("file.not_allowed") else keep(path)
        }
    }

    private fun keep(folder: String) {
        if (task.running) return
        nav.jobOwner = OWNER
        task.clear()
        task.start("files.keep", JSONObject().put("folder", folder)) { load() }
    }

    private companion object {
        const val OWNER = "files.keep"
    }
}

/** Write kept files into a folder, after saying what it costs. */
class FetchScreen : Screen() {
    private var folder: String? = null
    private var plan: JSONObject? = null
    private var failed: String? = null
    private var needsAccess = false

    private val task: Task get() = nav.job
    private val mine: Boolean get() = nav.jobOwner == this

    override fun back(): Boolean = false

    override fun closed() {
        if (mine && !task.running) task.clear()
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.fetch.title"])
        failed?.let { page.warning(Sign.STOP, it) }
        if (needsAccess) {
            page.body(words["screen.permission.files"])
            page.secondary(words["screen.permission.allow"]) { FolderAccess.ask(nav) }
        }
        val result = if (mine) task.result else null
        val error = if (mine) task.error else null
        val into = folder
        when {
            mine && task.running -> {
                progressView(page, words, task.progress, words["step.fetch"])
                page.muted(words["screen.common.safe_to_leave"])
                page.quiet(words["screen.common.cancel"]) { task.cancel() }
            }
            result != null -> {
                page.state(Sign.OK, words["screen.fetch.done", "count" to result.optLong("files")])
                skipped(this, page, result)
                page.main(words["screen.common.close"]) { nav.pop() }
            }
            error != null && error.code == "confirm.needed" -> {
                val bytes = error.params.optLong("bytes")
                page.body(words["screen.joined.big", "size" to Words.size(bytes)])
                page.main(words["screen.joined.big_now"]) { fetch(bytes) }
                page.quiet(words["screen.joined.big_wifi"]) { nav.pop() }
            }
            else -> {
                if (error != null) page.warning(Sign.STOP, say(error))
                if (into != null) page.fact(words["screen.fetch.into"], into) { choose() }
                val p = plan
                if (p != null) {
                    page.body(words["screen.fetch.size", "size" to Words.size(p.optLong("bytes"))])
                    val free = p.longOrNull("free_bytes")
                    if (free != null) page.muted(words["screen.fetch.free", "size" to Words.size(free)])
                    if (free != null && free < p.optLong("bytes")) page.warning(Sign.WARN, words["screen.fetch.no_room"])
                    page.main(words["screen.fetch.title"]) { fetch(p.optLong("bytes")) }
                } else {
                    page.main(words["screen.fetch.into"]) { choose() }
                }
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
            folder = path
            plan = null
            failed = null
            if (mine) task.clear()
            ask("files.fetch_plan", JSONObject().put("folder", path)) { r ->
                when (r) {
                    is Reply.Ok -> plan = r.result
                    is Reply.Failed -> failed = say(r.error)
                }
            }
        }
    }

    private fun fetch(agreed: Long) {
        val into = folder ?: return
        if (task.running) return
        nav.jobOwner = this
        task.clear()
        task.start("files.fetch", JSONObject().put("folder", into).put("agreed_bytes", agreed))
    }
}

/** One file's versions, newest first. Bringing one back writes a new file beside the current one. */
class VersionsScreen(private val path: String, private val folders: List<String>) : Screen() {
    private var versions: List<JSONObject> = emptyList()
    private var loaded = false
    private var said: String? = null
    private var failed: String? = null
    private var working = false

    override fun shown() {
        ask("files.versions", JSONObject().put("path", path)) { r ->
            when (r) {
                is Reply.Ok -> {
                    versions = r.result.optJSONArray("versions").objects()
                    loaded = true
                }
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.versions.title"])
        page.muted(path)
        said?.let { page.warning(Sign.OK, it) }
        failed?.let { page.warning(Sign.STOP, it) }
        if (!loaded && failed == null) page.muted(words["screen.common.checking"])
        versions.forEachIndexed { i, v ->
            val about = "${nav.time(v.optLong("ms"))}, ${v.optString("device_name")}, ${Words.size(v.optLong("bytes"))}"
            if (i == 0) {
                page.item(words["screen.versions.current"], about)
            } else {
                page.item(about, words["screen.versions.bring_back"], tap = { bringBack(v) })
            }
        }
    }

    /** Beside the file where it is kept, or in a folder the person picks. */
    private fun bringBack(version: JSONObject) {
        val kept = folders.firstOrNull { File(it, path).exists() }
        if (kept != null) {
            write(version, File(kept, path))
            return
        }
        if (!FolderAccess.granted(nav)) {
            failed = words["screen.permission.files"]
            FolderAccess.ask(nav)
            return
        }
        nav.pick(FolderAccess.pick()) { result, data ->
            val tree = data?.data ?: return@pick
            if (result != Activity.RESULT_OK) return@pick
            val into = FolderAccess.path(tree)
            if (into == null) failed = words.error("file.not_allowed") else write(version, File(into, path.substringAfterLast('/')))
        }
    }

    private fun write(version: JSONObject, current: File) {
        if (working) return
        working = true
        failed = null
        val day = SimpleDateFormat("yyyy-MM-dd-HHmm", Locale.ROOT).format(Date(version.optLong("ms")))
        val name = current.name
        val dot = name.lastIndexOf('.')
        val fresh = if (dot > 0) "${name.take(dot)}-$day${name.drop(dot)}" else "$name-$day"
        val to = File(current.parentFile, fresh)
        val params = JSONObject().put("path", path).put("version", version.optString("version")).put("to", to.path)
        ask("files.bring_back", params) { r ->
            working = false
            when (r) {
                is Reply.Ok -> said = words["screen.versions.saved_as", "name" to fresh]
                is Reply.Failed -> failed = if (r.error.code == "file.not_found") words["screen.fetch.not_yet"] else say(r.error)
            }
        }
    }
}

/** Give back room by dropping sealed copies the keeper already has. */
class FreeSpaceScreen : Screen() {
    private var plan: JSONObject? = null
    private var done: Long? = null
    private var failed: String? = null
    private var working = false

    override fun shown() {
        ask("files.tidy_plan") { r ->
            when (r) {
                is Reply.Ok -> plan = r.result
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.free_space.title"])
        page.body(words["screen.free_space.about"])
        failed?.let { page.warning(Sign.STOP, it) }
        val freed = done
        val p = plan
        when {
            freed != null -> {
                page.state(Sign.OK, words["screen.free_space.done", "size" to Words.size(freed)])
                page.main(words["screen.common.close"]) { nav.pop() }
            }
            p == null -> if (failed == null) page.muted(words["screen.common.checking"])
            p.optLong("bytes") <= 0 -> {
                page.body(words["screen.free_space.nothing"])
                if (p.optLong("unsent") > 0) page.muted(words["screen.free_space.not_sent", "size" to Words.size(p.optLong("unsent"))])
            }
            else -> {
                page.body(words["screen.free_space.can_free", "size" to Words.size(p.optLong("bytes"))])
                if (p.optLong("unsent") > 0) page.muted(words["screen.free_space.not_sent", "size" to Words.size(p.optLong("unsent"))])
                page.main(words["screen.free_space.do"], !working) { tidy() }
            }
        }
    }

    private fun tidy() {
        working = true
        ask("files.tidy") { r ->
            working = false
            when (r) {
                is Reply.Ok -> done = r.result.optLong("freed_bytes")
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }
}

/** Remove old versions for good: choose, see what goes, then confirm. */
class SweepScreen : Screen() {
    private var keep = 3
    private var days = 30
    private var plan: JSONObject? = null
    private var done: Long? = null
    private var failed: String? = null
    private var working = false

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.sweep.title"])
        page.body(words["screen.sweep.about"])
        failed?.let { page.warning(Sign.STOP, it) }
        val freed = done
        val p = plan
        if (freed != null) {
            page.state(Sign.OK, words["screen.sweep.done", "size" to Words.size(freed)])
            page.main(words["screen.common.close"]) { nav.pop() }
            return
        }
        for (n in listOf(1, 3, 10)) {
            page.radio(words["screen.sweep.keep_n", "count" to n], "", keep == n) { change { keep = n } }
        }
        for (d in listOf(7, 30, 180)) {
            page.radio(words["screen.sweep.older_than", "days" to d], "", days == d) { change { days = d } }
        }
        if (p != null) {
            page.body(words["screen.sweep.preview", "count" to p.optLong("versions"), "size" to Words.size(p.optLong("bytes"))])
            page.main(words["screen.sweep.confirm"], !working && p.optLong("versions") > 0) {
                nav.confirm(words["screen.sweep.confirm_title"], words["screen.sweep.confirm_body"], words["screen.sweep.confirm"]) { sweep(p) }
            }
        } else {
            page.main(words["screen.common.continue"], !working) { preview() }
        }
    }

    private fun change(set: () -> Unit) {
        set()
        plan = null
        nav.render()
    }

    private fun preview() {
        working = true
        failed = null
        ask("files.sweep_plan", JSONObject().put("keep", keep).put("days", days)) { r ->
            working = false
            when (r) {
                is Reply.Ok -> plan = r.result
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }

    private fun sweep(p: JSONObject) {
        working = true
        ask("files.sweep", JSONObject().put("plan_id", p.optString("plan_id")).put("confirm", true)) { r ->
            working = false
            when (r) {
                is Reply.Ok -> done = r.result.optLong("freed_bytes")
                is Reply.Failed -> {
                    failed = say(r.error)
                    plan = null
                }
            }
        }
    }
}
