package org.kibiina.app.screens

import android.app.Activity
import android.content.Intent
import org.json.JSONObject
import org.kibiina.app.engine.Reply
import org.kibiina.app.files.readText
import org.kibiina.app.files.shareText
import org.kibiina.app.logic.Devices
import org.kibiina.app.logic.InviteFlow
import org.kibiina.app.logic.JoinFlow
import org.kibiina.app.logic.MOST_ADMINS
import org.kibiina.app.logic.OFFERED_ROLES
import org.kibiina.app.logic.ScanKind
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import org.kibiina.app.ui.Sign
import org.kibiina.app.ui.Typed

/** A new phone: a code pasted or scanned, or files carried between the two. */
class JoinScreen(private val deviceName: String) : Screen() {
    override val secret = true
    private val code = Typed()

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.welcome.join"])
        page.body(words["screen.welcome.join_about"])
        var button: android.widget.Button? = null
        if ("pairing" in nav.features) {
            page.field(words["screen.scan.paste"], code, lines = 3, secret = true) { text ->
                button?.let { page.enable(it, text.isNotBlank()) }
            }
        }
        val byFile = if ("pairing" in nav.features) "screen.invite.by_file" else "screen.join_file.title"
        page.secondary(words[byFile]) { nav.push(JoinFileScreen(deviceName)) }
        if ("pairing" !in nav.features) return
        if (nav.canScan) {
            // Scanning is the way in; a pasted code is for a phone that cannot.
            button = page.secondary(words["screen.common.continue"], code.text.isNotBlank()) { join(code.text) }
            page.main(words["screen.scan.title"]) { nav.scan(ScanKind.PAIR) { join(it) } }
        } else {
            button = page.main(words["screen.common.continue"], code.text.isNotBlank()) { join(code.text) }
        }
    }

    private fun join(ticket: String) {
        nav.join.start(ticket.trim(), deviceName)
        nav.reset(JoinProgressScreen())
    }
}

/** Everything after a code was given: the number to compare, waiting, the first copy, the end. */
class JoinProgressScreen : Screen() {
    override val secret: Boolean get() = nav.join.stage == JoinFlow.Stage.NUMBER
    private var waitingSince = 0L
    private var long = false

    override fun shown() {
        nav.join.resume()
    }

    override fun back(): Boolean {
        if (nav.join.stage == JoinFlow.Stage.DONE) return true
        nav.confirm(words["screen.waiting.cancel"], words["screen.common.lost_midway"], words["screen.waiting.cancel"]) {
            nav.join.cancel()
            nav.reset()
        }
        return true
    }

    override fun render(page: Page) {
        val join = nav.join
        when (join.stage) {
            JoinFlow.Stage.IDLE -> page.state(Sign.WAIT, words["screen.common.checking"])
            JoinFlow.Stage.CONNECTING -> {
                progressView(page, words, join.progress, words["step.connect"])
                page.quiet(words["screen.waiting.cancel"]) { stop() }
            }
            JoinFlow.Stage.NUMBER -> {
                page.title(words["screen.check_number.title"])
                page.body(words["screen.check_number.joiner"])
                checkNumber(page, join.checkNumber.orEmpty())
                page.pair(
                    words["screen.check_number.match"], { join.confirm(true) },
                    words["screen.check_number.differ"], { join.confirm(false) },
                )
            }
            JoinFlow.Stage.WAITING -> waiting(page)
            JoinFlow.Stage.COPYING -> {
                page.title(words["screen.joined.first_copy"])
                progressView(page, words, join.progress, words["screen.joined.first_copy"])
                page.muted(words["screen.common.safe_to_leave"])
            }
            JoinFlow.Stage.DONE -> {
                // Kept now, so that a phone that restarts here comes back to the next step.
                Setup.set(nav.app, Setup.PLACE)
                page.state(Sign.OK, words["screen.joined.title", "circle" to join.circleName.orEmpty()])
                val role = nav.status?.optString("role").orEmpty()
                if (role.isNotEmpty()) page.body(words["screen.joined.role", "role" to words["screen.role.$role"]])
                page.body(words["screen.joined.done"])
                page.main(words["screen.common.continue"]) {
                    join.clear()
                    nav.refreshStatus()
                    Setup.go(nav, Setup.PLACE)
                }
            }
            JoinFlow.Stage.FAILED -> {
                val error = join.error
                page.state(Sign.STOP, error?.let(::say) ?: words.error("internal"))
                if (error?.code == "network.none") page.body(words["screen.common.same_network"])
                page.main(words["screen.common.try_again"]) {
                    join.clear()
                    nav.reset()
                }
            }
        }
    }

    private fun waiting(page: Page) {
        val join = nav.join
        if (waitingSince == 0L) {
            waitingSince = System.currentTimeMillis()
            nav.after(10 * 60_000L) {
                long = true
                nav.render()
            }
        }
        page.title(words["screen.waiting.title"])
        page.state(Sign.WAIT, words["screen.waiting.ask"])
        join.checkNumber?.let {
            page.muted(words["screen.waiting.same_number"])
            checkNumber(page, it)
        }
        if (long) page.warning(Sign.WARN, words["screen.waiting.long"])
        page.quiet(words["screen.waiting.cancel"]) { stop() }
    }

    private fun stop() {
        nav.join.cancel()
        nav.reset()
    }
}

/** The check number in groups of four, spoken digit by digit. */
fun checkNumber(page: Page, number: String) {
    val digits = number.filter { it.isDigit() }
    val groups = if (number.contains(' ')) number.split(' ').filter { it.isNotEmpty() } else digits.chunked(4)
    page.number(groups, digits.toList().joinToString(" "))
}

fun progressView(page: Page, words: org.kibiina.app.logic.Words, p: org.kibiina.app.logic.Progress, fallback: String) {
    page.body(p.step?.let { words["step.$it"] } ?: fallback)
    page.progress(p.done, p.total)
    if (p.done != null && p.total != null) page.muted(words["screen.common.progress", "done" to p.done, "total" to p.total])
    if (p.bytes > 0) page.muted(words["screen.common.data_used", "size" to org.kibiina.app.logic.Words.size(p.bytes)])
}

/** The long road for a new phone: make a request, send it, open what comes back. */
class JoinFileScreen(private val deviceName: String) : Screen() {
    override val secret = true
    private var request: String? = null
    private var number: String? = null
    private var failed: String? = null
    private var asked = false
    private val paste = Typed()

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.join_file.title"])
        page.body(words["screen.join_file.step_request"])
        failed?.let { page.warning(Sign.STOP, it) }
        val code = request
        if (code == null) {
            page.secondary(words["screen.join_file.share_request"], !asked) { make() }
        } else {
            page.secondary(words["screen.join_file.share_request"]) { share(code) }
            number?.let {
                page.muted(words["screen.join_file.your_number"])
                checkNumber(page, it)
            }
        }
        page.body(words["screen.join_file.step_invite"])
        page.secondary(words["screen.join_file.open_invite"], code != null) {
            readText(nav) { text -> accept(text) }
        }
        var button: android.widget.Button? = null
        if (code != null) {
            page.field(words["screen.join_file.paste"], paste, lines = 3, secret = true) { text ->
                button?.let { page.enable(it, text.isNotBlank()) }
            }
            button = page.main(words["screen.common.continue"], paste.text.isNotBlank()) { accept(paste.text) }
        }
    }

    private fun make() {
        asked = true
        ask("join.request_code", JSONObject().put("device_name", deviceName)) { r ->
            asked = false
            when (r) {
                is Reply.Ok -> {
                    request = r.result.optString("join_code")
                    number = r.result.optString("check_number")
                    failed = null
                    share(r.result.optString("join_code"))
                }
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }

    private fun share(code: String) = shareText(nav, "kibiina-request.txt", code, words["screen.join_file.share_request"])

    private fun accept(text: String?) {
        if (text.isNullOrBlank()) {
            failed = words.error("code.damaged")
            nav.render()
            return
        }
        nav.join.withInvite(text.trim())
        nav.reset(JoinProgressScreen())
    }
}

/** Choose what a new person or device may do, then show the code. */
class InviteScreen : Screen() {
    override val secret: Boolean get() = nav.invite.stage == InviteFlow.Stage.SHOWING
    override val bright: Boolean get() = nav.invite.stage == InviteFlow.Stage.SHOWING
    override val route = "invite"
    private var admins = 0
    private var gone = false

    override fun shown() {
        ask("devices.list") { r -> if (r is Reply.Ok) admins = org.kibiina.app.logic.admins(Devices.of(r.result)) }
        tick()
    }

    /** The code's time left is drawn again every ten seconds. */
    private fun tick() {
        nav.after(10_000) {
            if (gone) return@after
            if (nav.invite.stage == InviteFlow.Stage.SHOWING) nav.render()
            tick()
        }
    }

    override fun closed() {
        gone = true
        nav.invite.cancel()
    }

    override fun back(): Boolean = false

    override fun render(page: Page) {
        val invite = nav.invite
        page.back(words["screen.common.back"]) { nav.pop() }
        if (nav.hasCircle && !nav.isAdmin) {
            page.state(Sign.STOP, words.error("role.not_allowed"))
            return
        }
        when (invite.stage) {
            InviteFlow.Stage.IDLE, InviteFlow.Stage.STARTING -> choose(page)
            InviteFlow.Stage.SHOWING -> showing(page)
            InviteFlow.Stage.ASKED -> asked(page)
            InviteFlow.Stage.APPROVING -> {
                page.state(Sign.WAIT, words["screen.check_number.waiting_other"])
                progressView(page, words, invite.progress, words["step.send"])
            }
            InviteFlow.Stage.DONE -> {
                page.state(Sign.OK, words["attention.device_added"])
                page.main(words["screen.common.close"]) { nav.pop() }
            }
            InviteFlow.Stage.ENDED -> ended(page)
            InviteFlow.Stage.FAILED -> {
                page.state(Sign.STOP, invite.error?.let(::say) ?: words.error("internal"))
                page.main(words["screen.invite.new_code"]) { invite.start() }
            }
        }
    }

    private fun choose(page: Page) {
        val invite = nav.invite
        page.title(words["screen.invite.title"])
        page.body(words["screen.invite.role"])
        val full = admins >= MOST_ADMINS
        for (role in OFFERED_ROLES) {
            val blocked = role == "admin" && full
            val about = if (blocked) words["screen.invite.admins_full"] else words["screen.role.${role}_about"]
            page.radio(words["screen.role.$role"], about, invite.role == role, !blocked) {
                invite.role = role
                nav.render()
            }
        }
        val starting = invite.stage == InviteFlow.Stage.STARTING
        if ("pairing" in nav.features) {
            page.main(words["screen.invite.show"], !starting) { invite.start() }
            page.quiet(words["screen.invite.by_file"]) { nav.push(InviteFileScreen(invite.role)) }
        } else {
            // No code to scan yet, so do not speak of a scan that cannot work.
            page.main(words["screen.join_file.inviter_title"]) { nav.push(InviteFileScreen(invite.role)) }
        }
    }

    private fun showing(page: Page) {
        val invite = nav.invite
        val left = (invite.expiresMs - System.currentTimeMillis()).coerceAtLeast(0)
        page.title(words["screen.invite.title"])
        page.body(words["screen.invite.scan_this"])
        page.qr(invite.qrRows, words["screen.invite.scan_this"])
        val minutes = left / 60_000
        val seconds = left / 1000 % 60
        page.muted(words["screen.invite.time_left", "time" to "$minutes:${seconds.toString().padStart(2, '0')}"])
        page.muted(words["screen.invite.same_network"])
        page.secondary(words["screen.invite.by_file"]) {
            val role = invite.role
            invite.cancel()
            nav.push(InviteFileScreen(role))
        }
        page.quiet(words["screen.invite.cancel"]) {
            invite.cancel()
            nav.pop()
        }
    }

    private fun asked(page: Page) {
        val invite = nav.invite
        val request = invite.asked ?: return
        page.title(words["screen.check_number.title"])
        page.body(words["screen.check_number.asking", "name" to request.name])
        page.body(words["screen.check_number.inviter"])
        checkNumber(page, request.checkNumber)
        page.pair(
            words["screen.check_number.match"], { invite.approve() },
            words["screen.check_number.differ"], {
                invite.refuse()
                nav.said = words.error("code.wrong_number")
                nav.pop()
            },
        )
    }

    private fun ended(page: Page) {
        val invite = nav.invite
        val sentence = when (invite.endedWhy) {
            "too_many" -> words["screen.invite.too_many"]
            "wrong_number" -> words.error("code.wrong_number")
            "refused" -> words.error("code.refused")
            else -> words["screen.invite.expired"]
        }
        page.state(Sign.WARN, sentence)
        page.main(words["screen.invite.new_code"]) { invite.start() }
    }
}

/** The long road for the person letting someone in: read their request, send the invite back. */
class InviteFileScreen(private val role: String) : Screen() {
    private var request: String? = null
    private var number: String? = null
    private var name: String? = null
    private var invite: String? = null
    private var failed: String? = null
    private var working = false
    private val paste = Typed()

    override val secret = true

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.join_file.inviter_title"])
        failed?.let { page.warning(Sign.STOP, it) }
        val code = invite
        when {
            code != null -> {
                page.state(Sign.OK, words["attention.device_added"])
                page.body(words["screen.join_file.to_them_only"])
                page.main(words["screen.join_file.share_invite"]) {
                    shareText(nav, "kibiina-invite.txt", code, words["screen.join_file.share_invite"])
                }
            }
            number != null -> {
                page.body(words["screen.check_number.asking", "name" to name.orEmpty()])
                page.body(words["screen.check_number.inviter"])
                checkNumber(page, number.orEmpty())
                page.pair(
                    words["screen.check_number.match"], { approve() },
                    words["screen.check_number.differ"], {
                        number = null
                        failed = words.error("code.wrong_number")
                        nav.render()
                    },
                )
            }
            else -> {
                page.secondary(words["screen.join_file.open_request"], !working) { readText(nav) { check(it) } }
                var button: android.widget.Button? = null
                page.field(words["screen.join_file.paste"], paste, lines = 3, secret = true) { text ->
                    button?.let { page.enable(it, text.isNotBlank() && !working) }
                }
                button = page.main(words["screen.common.continue"], paste.text.isNotBlank() && !working) { check(paste.text) }
            }
        }
    }

    private fun check(text: String?) {
        if (text.isNullOrBlank()) {
            failed = words.error("code.damaged")
            nav.render()
            return
        }
        working = true
        ask("invite.check_code", JSONObject().put("join_code", text.trim())) { r ->
            working = false
            when (r) {
                is Reply.Ok -> {
                    request = text.trim()
                    number = r.result.optString("check_number")
                    name = r.result.optString("device_name")
                    failed = null
                }
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }

    private fun approve() {
        val code = request ?: return
        if (working) return
        working = true
        val params = JSONObject().put("join_code", code).put("role", role).put("check_number", number)
        ask("invite.with_code", params) { r ->
            working = false
            when (r) {
                is Reply.Ok -> invite = r.result.optString("invite_code")
                is Reply.Failed -> {
                    failed = say(r.error)
                    number = null
                }
            }
        }
    }
}
