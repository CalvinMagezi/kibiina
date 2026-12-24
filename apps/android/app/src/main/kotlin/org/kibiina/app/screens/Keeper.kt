package org.kibiina.app.screens

import org.json.JSONObject
import org.kibiina.app.engine.Reply
import org.kibiina.app.logic.Words
import org.kibiina.app.logic.longOrNull
import org.kibiina.app.logic.objects
import org.kibiina.app.logic.strings
import org.kibiina.app.logic.stringOrNull
import org.kibiina.app.logic.ScanKind
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import org.kibiina.app.ui.Sign
import org.kibiina.app.ui.Typed

/** This phone as the one that stays on. */
class KeeperScreen : Screen() {
    override val route = "keeper"
    private var status: JSONObject? = null
    private var starting = false
    private var failed: String? = null
    private var gone = false

    override fun shown() {
        load()
    }

    override fun closed() {
        gone = true
    }

    override fun event(name: String, params: JSONObject) {
        if (name == "status.changed" || name == "peer.seen") load()
    }

    private fun load() {
        ask("keeper.status") { r ->
            when (r) {
                is Reply.Ok -> status = r.result
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }

    /** Space and callers change while the screen is open. */
    private fun again() {
        nav.after(30_000) {
            if (!gone && this in nav.stack) {
                load()
                again()
            }
        }
    }

    private var ticking = false

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.keeper.title"])
        page.muted(words["screen.keeper.far_away"])
        failed?.let { page.warning(Sign.STOP, it) }
        if (!nav.isAdmin) {
            page.body(words["screen.keeper.admins_only"])
            page.main(words["screen.link.title"]) { nav.push(LinkScreen()) }
            return
        }
        val s = status
        when {
            starting -> page.state(Sign.WAIT, words["screen.keeper.starting"])
            s == null -> page.muted(words["screen.common.checking"])
            !s.optBoolean("on") -> {
                page.body(words["screen.keeper.about"])
                page.main(words["screen.keeper.turn_on"]) { start() }
                page.quiet(words["screen.link.title"]) { nav.push(LinkScreen()) }
            }
            else -> {
                if (!ticking) {
                    ticking = true
                    again()
                }
                on(page, s)
            }
        }
    }

    private fun on(page: Page, s: JSONObject) {
        page.state(Sign.OK, words["screen.keeper.on"])
        s.stringOrNull("address")?.let { page.fact(words["screen.keeper.address"], it) }
        for (w in s.optJSONArray("warnings").objects()) {
            val key = when (w.optString("code")) {
                "sleep" -> "screen.keeper.warn_sleep"
                "unplugged" -> "screen.keeper.warn_unplugged"
                "battery" -> "screen.keeper.warn_battery"
                "disk_low" -> "screen.keeper.warn_disk"
                else -> null
            }
            if (key != null) page.warning(Sign.WARN, words[key])
        }
        val used = s.optLong("used_bytes")
        val limit = s.optLong("limit_bytes")
        page.fact(words["screen.keeper.seen"], s.optLong("devices_seen").toString())
        page.body(words["screen.keeper.space", "size" to Words.size(used)])
        if (limit > 0) {
            page.muted(words["screen.keeper.limit", "size" to Words.size(limit)])
            if (used >= limit) {
                page.warning(Sign.STOP, words.error("keeper.full"))
            } else if (used * 10 >= limit * 9) {
                page.warning(Sign.WARN, words["screen.keeper.nearly_full"])
            }
        }
        val devices = s.optJSONArray("devices").objects()
        if (devices.isEmpty()) page.muted(words["screen.keeper.nobody"])
        for (d in devices) {
            val share = d.longOrNull("share_bytes")
            val about = buildList {
                if (share != null) {
                    add(words["screen.keeper.share", "name" to d.optString("name"), "used" to Words.size(d.optLong("used_bytes")), "size" to Words.size(share)])
                } else {
                    add(Words.size(d.optLong("used_bytes")))
                }
                d.longOrNull("last_seen_ms")?.let { add(words["screen.people.last_seen", "time" to nav.time(it)]) }
            }.joinToString("\n")
            page.item(d.optString("name"), about)
        }
        page.secondary(words["screen.more.carry"]) { nav.push(CarryScreen()) }
        page.main(words["screen.keeper.show_code"]) { nav.push(KeeperCodeScreen()) }
        page.quiet(words["screen.keeper.turn_off"]) {
            nav.confirm(words["screen.keeper.off_title"], words["screen.keeper.off_body"], words["screen.keeper.turn_off"]) {
                ask("keeper.stop") { r -> if (r is Reply.Failed) failed = say(r.error) else load() }
            }
        }
    }

    private fun start() {
        starting = true
        failed = null
        nav.render()
        ask("keeper.start", JSONObject().put("lan", true)) { r ->
            starting = false
            when (r) {
                is Reply.Ok -> load()
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }
}

/** The keeper's line, to scan or to paste on another phone. Secret. */
class KeeperCodeScreen : Screen() {
    override val secret = true
    override val bright = true
    private var link: String? = null
    private var rows: List<String> = emptyList()
    private var failed: String? = null

    override fun shown() {
        // Starting a keeper that is on answers with its line and changes nothing.
        ask("keeper.start") { r ->
            when (r) {
                is Reply.Ok -> {
                    link = r.result.optString("link")
                    rows = r.result.optJSONArray("qr_rows").strings()
                }
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.keeper.show_code"])
        page.body(words["screen.keeper.code_about"])
        page.muted(words["screen.keeper.code_secret"])
        failed?.let { page.warning(Sign.STOP, it) }
        val line = link
        if (line == null) {
            if (failed == null) page.muted(words["screen.common.checking"])
            return
        }
        page.qr(rows, words["screen.keeper.code_about"])
        page.code(line)
        page.secondary(words["screen.carry.share"]) {
            org.kibiina.app.files.shareText(nav, "kibiina-invite.txt", line, words["screen.keeper.show_code"])
        }
    }
}

/** Point this phone at the circle's keeper. */
class LinkScreen : Screen() {
    override val secret = true
    private val line = Typed()
    private var working = false
    private var said: String? = null
    private var failed: String? = null

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.link.title"])
        page.body(words["screen.link.about"])
        said?.let { page.warning(Sign.OK, it) }
        failed?.let { page.warning(Sign.STOP, it) }
        if (working) page.state(Sign.WAIT, words["screen.link.checking"])
        var button: android.widget.Button? = null
        page.field(words["screen.link.paste"], line, lines = 3, secret = true) { text ->
            button?.let { page.enable(it, text.isNotBlank() && !working) }
        }
        val linked = nav.status?.optJSONObject("keeper")?.optBoolean("linked") == true
        if (linked) {
            page.secondary(words["screen.doctor.ask_keeper"], !working) { check() }
        }
        button = page.main(words["screen.common.continue"], line.text.isNotBlank() && !working) { set() }
        if (nav.canScan) {
            page.secondary(words["screen.link.scan"], !working) {
                nav.scan(ScanKind.KEEPER) {
                    line.text = it
                    set()
                }
            }
        }
    }

    private fun set() {
        working = true
        said = null
        failed = null
        nav.render()
        ask("link.set", JSONObject().put("link", line.text.trim())) { r ->
            working = false
            when (r) {
                is Reply.Ok -> {
                    said = if (r.result.optBoolean("reachable")) {
                        words["screen.link.done", "name" to words["screen.keeper.title"]]
                    } else {
                        words["screen.link.saved_later"]
                    }
                    line.text = ""
                    nav.refreshStatus()
                }
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }

    private fun check() {
        working = true
        ask("link.check") { r ->
            working = false
            when (r) {
                is Reply.Ok -> {
                    if (r.result.optBoolean("reachable")) said = words["screen.link.done", "name" to words["screen.keeper.title"]]
                    else failed = words.error("keeper.unreachable")
                }
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }
}
