package org.kibiina.app.screens

import android.app.Activity
import android.content.Intent
import android.provider.Settings
import org.json.JSONObject
import org.kibiina.app.engine.Reply
import org.kibiina.app.files.TooBig
import org.kibiina.app.files.copyIncoming
import org.kibiina.app.files.shareFile
import org.kibiina.app.files.shareFolder
import org.kibiina.app.logic.Installed
import org.kibiina.app.logic.UpdateState
import org.kibiina.app.logic.Words
import org.kibiina.app.logic.updateState
import org.kibiina.app.system.Install
import org.kibiina.app.system.ourBuild
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import org.kibiina.app.ui.Sign
import java.io.File
import kotlin.concurrent.thread

private const val INSTALLING = "installing_build"

/**
 * Newer versions from the circle or a carried file, and giving the app to another phone
 * (`apps/design/screens/10-more.md`, ADR-0057). No store is asked.
 */
class UpdatesScreen(private var file: File? = null) : Screen() {
    override val route = "updates"
    private var state: UpdateState? = null
    private var busy = false
    private var passOn = false
    private var note: String? = null
    private var failed: String? = null

    /** A checked file waits for the person to allow installs. */
    private var waiting: Pair<File, Long>? = null

    override fun shown() {
        ask("update.status") { r ->
            when (r) {
                is Reply.Ok -> state = updateState(r.result)
                is Reply.Failed -> failed = say(r.error)
            }
        }
        file?.let {
            file = null
            open(it)
        }
        // Android closed the app to install it: say it worked, once.
        val expected = nav.app.prefs.getLong(INSTALLING, 0)
        if (expected > 0 && expected == ourBuild(nav.app)) {
            note = words["screen.updates.installed"]
            nav.app.prefs.edit().remove(INSTALLING).apply()
        }
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.more.updates"])
        page.body(words["screen.updates.version", "version" to versionName()])
        failed?.let { page.warning(Sign.WARN, it) }
        note?.let { page.body(it) }
        val s = state ?: return
        offer(page, s)
        if (s.state != "off") {
            if (nav.hasCircle) page.switch(words["screen.updates.pass_on"], passOn) { passOn = it }
            page.secondary(words["screen.updates.open_file"], !busy) { pick() }
        }
        page.heading(words["screen.updates.share_app"])
        page.muted(words["screen.updates.share_app_body"])
        page.secondary(words["screen.updates.share_app"]) { share() }
    }

    private fun offer(page: Page, s: UpdateState) {
        val outcome = nav.app.installOutcome
        when {
            outcome == Installed.ASK -> page.state(Sign.WAIT, words["screen.updates.installing"])
            busy -> page.state(Sign.WAIT, words["screen.updates.installing"])
            waiting != null && !Install.allowed(nav.app) -> {
                page.body(words["screen.updates.allow"])
                page.main(words["screen.permission.open_settings"]) {
                    nav.settings(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, own = true)
                }
            }
            waiting != null -> page.main(words["screen.updates.install"]) { install() }
            s.state == "off" -> page.muted(words["screen.updates.off"])
            s.newer -> {
                if (outcome != null && outcome != Installed.OK) page.warning(Sign.WARN, sentence(outcome))
                val size = Words.size(s.bytes)
                if (s.state == "found") {
                    page.body(words["screen.updates.found", "size" to size])
                    page.main(words["screen.updates.download", "size" to size]) { download(s) }
                } else {
                    page.body(words["screen.updates.ready", "size" to size])
                    page.main(words["screen.updates.install"]) { prepare() }
                }
            }
            else -> page.state(Sign.OK, words["screen.updates.current"])
        }
        if (s.failed > 0) page.warning(Sign.WARN, words["screen.updates.install_failed"])
    }

    private fun sentence(outcome: Installed): String = when (outcome) {
        Installed.SPACE -> words.error("disk.full")
        else -> words["screen.updates.install_failed"]
    }

    private fun versionName(): String = nav.app.packageManager.getPackageInfo(nav.app.packageName, 0).versionName.orEmpty()

    /** Choosing the line with its size on it is the yes to the download. */
    private fun download(s: UpdateState) {
        start()
        ask("update.download", JSONObject().put("agreed_bytes", s.bytes)) { r ->
            when (r) {
                is Reply.Ok -> prepare()
                is Reply.Failed -> end(say(r.error))
            }
        }
    }

    private fun open(from: File) {
        start()
        val params = JSONObject().put("path", from.path).put("pass_on", passOn)
        ask("update.open", params) { r ->
            from.delete()
            when (r) {
                is Reply.Ok -> {
                    if (r.result.optBoolean("passed_on")) note = words["screen.updates.passed_on"]
                    if (r.result.optBoolean("for_this_device")) {
                        prepare()
                    } else {
                        busy = false
                        if (note == null) note = words["screen.updates.other_device"]
                    }
                }
                is Reply.Failed -> end(say(r.error))
            }
        }
    }

    /** The engine writes the checked files out; only those are installed. */
    private fun prepare() {
        start()
        ask("update.prepare") { r ->
            when (r) {
                is Reply.Ok -> {
                    busy = false
                    waiting = File(r.result.optString("folder"), r.result.optString("file")) to r.result.optLong("version")
                    if (Install.allowed(nav.app)) install()
                }
                is Reply.Failed -> end(say(r.error))
            }
        }
    }

    private fun install() {
        val (apk, version) = waiting ?: return
        waiting = null
        start()
        nav.app.prefs.edit().putLong(INSTALLING, version).apply()
        Install.start(nav.app, apk, version) { outcome ->
            nav.app.installSaid(version, outcome)
        }
        busy = false
        nav.render()
    }

    private fun start() {
        busy = true
        failed = null
        nav.app.installOutcome = null
        nav.render()
    }

    private fun end(sentence: String) {
        busy = false
        failed = sentence
    }

    private fun pick() {
        val pick = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
        nav.pick(pick) { result, data ->
            val uri = data?.data
            if (result != Activity.RESULT_OK || uri == null) return@pick
            val context = nav.app
            thread {
                val copy = runCatching { copyIncoming(context, uri, "in.kibapp") }
                context.onMain {
                    val problem = copy.exceptionOrNull()
                    if (problem != null) {
                        failed = words.error(if (problem is TooBig) "file.too_large" else "file.not_found")
                        nav.render()
                    } else {
                        open(copy.getOrThrow())
                    }
                }
            }
        }
    }

    /** This app's own file, by Bluetooth or Nearby: no data spent. */
    private fun share() {
        val context = nav.app
        thread {
            val copy = runCatching {
                val folder = shareFolder(context)
                folder.mkdirs()
                File(context.applicationInfo.sourceDir).copyTo(File(folder, "kibiina.apk"), overwrite = true)
            }
            context.onMain {
                val apk = copy.getOrNull()
                if (apk == null) {
                    failed = words.error("disk.full")
                    nav.render()
                } else {
                    shareFile(nav, apk, "application/vnd.android.package-archive", words["screen.updates.share_app"])
                }
            }
        }
    }
}
