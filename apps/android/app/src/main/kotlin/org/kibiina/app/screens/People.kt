package org.kibiina.app.screens

import org.json.JSONObject
import org.kibiina.app.engine.Reply
import org.kibiina.app.logic.Device
import org.kibiina.app.logic.Devices
import org.kibiina.app.logic.MOST_ADMINS
import org.kibiina.app.logic.OFFERED_ROLES
import org.kibiina.app.logic.Seen14
import org.kibiina.app.logic.admins
import org.kibiina.app.logic.daysAgo
import org.kibiina.app.logic.freshness
import org.kibiina.app.logic.lastAdmin
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import org.kibiina.app.ui.Sign
import org.kibiina.app.ui.TabScreen

private fun roleWords(screen: Screen, role: String) = screen.words["screen.role.$role"]

private fun seenWords(screen: Screen, d: Device): String {
    val now = System.currentTimeMillis()
    return when (freshness(d, now)) {
        Seen14.NEVER -> screen.words["screen.people.never_seen"]
        Seen14.STALE -> screen.words["screen.people.not_seen", "days" to daysAgo(d.lastSeenMs ?: now, now)]
        Seen14.FRESH -> d.lastSeenMs?.let { screen.words["screen.people.last_seen", "time" to screen.nav.time(it)] }.orEmpty()
    }
}

/** Screens that show `devices.list`. */
abstract class DeviceListScreen(tab: Int) : TabScreen(tab) {
    var devices: List<Device> = emptyList()
    var loaded = false
    var failed: String? = null

    override fun shown() = load()

    override fun event(name: String, params: JSONObject) {
        if (name == "status.changed" || name == "peer.seen") load()
    }

    fun load() {
        ask("devices.list") { r ->
            when (r) {
                is Reply.Ok -> {
                    devices = Devices.of(r.result)
                    loaded = true
                    failed = null
                }
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }
}

class PeopleScreen : DeviceListScreen(3) {
    override val route = "people"
    private var showRemoved = false

    override fun render(page: Page) {
        page.title(words["screen.nav.people"])
        failed?.let { page.warning(Sign.STOP, it) }
        nav.said?.let { page.warning(Sign.OK, it) }
        if (!loaded) {
            page.muted(words["screen.common.checking"])
            return
        }
        val now = System.currentTimeMillis()
        val here = devices.filter { !it.removed }
        if (here.size <= 1) page.body(words["screen.people.alone"])
        for (d in here) {
            val about = buildList {
                add(roleWords(this@PeopleScreen, d.role))
                add(d.place?.let { placeWords(this@PeopleScreen, it) } ?: words["screen.people.no_place"])
                if (d.me) add(words["screen.people.this_device"]) else add(seenWords(this@PeopleScreen, d))
            }.filter { it.isNotEmpty() }.joinToString("\n")
            val sign = if (freshness(d, now) == Seen14.FRESH) null else Sign.WARN
            page.item(d.name, about, sign) { nav.push(DeviceScreen(d.id)) }
        }
        val gone = devices.filter { it.removed }
        if (gone.isNotEmpty()) {
            page.link(words["screen.people.removed"] + " (${gone.size})") {
                showRemoved = !showRemoved
                nav.render()
            }
            if (showRemoved) for (d in gone) page.item(d.name, words["screen.people.removed"])
        }
        if (here.size > 1) page.link(words["screen.lost.title"]) { nav.push(LostScreen { nav.pop() }) }
        if (nav.isAdmin) {
            page.main(words["screen.people.add"]) { nav.push(InviteScreen()) }
        } else {
            page.muted(words["screen.people.ask_admin"])
        }
    }
}

/** One device: its role, where it lives and what may be done to it. */
class DeviceScreen(private val id: String) : DeviceListScreen(3) {
    private var changing = false
    private var said: String? = null

    private val device: Device? get() = devices.firstOrNull { it.id == id }

    override fun back(): Boolean {
        if (!changing) return false
        changing = false
        return true
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { if (!back()) nav.pop() else nav.render() }
        failed?.let { page.warning(Sign.STOP, it) }
        said?.let { page.warning(Sign.OK, it) }
        val d = device ?: run {
            if (loaded) page.muted(words.error("device.unknown"))
            return
        }
        page.title(d.name)
        page.body(roleWords(this, d.role))
        page.muted(words["screen.role.${d.role}_about"])
        if (changing) {
            roles(page, d)
            return
        }
        page.fact(words["screen.device.place"], d.place?.let { placeWords(this, it) } ?: words["screen.people.no_place"]) {
            nav.push(PlaceScreen(d.id) { nav.pop() })
        }
        page.muted(words["screen.device.place_local"])
        if (!d.me) page.muted(seenWords(this, d))
        page.muted(words["screen.name_device.fixed"])
        if (d.removed) return
        if (nav.isAdmin) {
            if (lastAdmin(devices, d)) {
                page.muted(words["screen.device.last_admin"])
            } else {
                page.secondary(words["screen.device.change_role"]) {
                    changing = true
                    nav.render()
                }
            }
        }
        if (d.me) {
            page.secondary(words["screen.device.leave"]) { nav.push(LeaveScreen()) }
        } else if (nav.isAdmin) {
            page.secondary(words["screen.device.remove"]) { confirmRemove(this, d) }
        }
    }

    private fun roles(page: Page, d: Device) {
        val full = admins(devices) >= MOST_ADMINS
        for (role in OFFERED_ROLES) {
            val blocked = role == "admin" && d.role != "admin" && full
            val about = if (blocked) words["screen.invite.admins_full"] else words["screen.role.${role}_about"]
            page.radio(words["screen.role.$role"], about, d.role == role, !blocked) {
                if (role == d.role) return@radio
                nav.confirm(
                    words["screen.device.change_role"],
                    words["screen.device.role_confirm", "name" to d.name, "role" to words["screen.role.$role"]],
                    words["screen.device.change_role"],
                ) {
                    ask("devices.set_role", JSONObject().put("device_id", d.id).put("role", role)) { r ->
                        changing = false
                        if (r is Reply.Failed) failed = say(r.error) else load()
                    }
                }
            }
        }
    }
}

/** Say what removing does and does not do, then do it. */
fun confirmRemove(screen: Screen, d: Device) {
    val words = screen.words
    screen.nav.confirm(
        words["screen.remove.title", "name" to d.name],
        words["screen.remove.will"] + " " + words["screen.remove.will_not"],
        words["screen.remove.do"],
    ) { screen.nav.push(RemoveScreen(d)) }
}

/** The removal as it happens, and what is left to do. */
class RemoveScreen(private val device: Device) : Screen() {
    private var keyChange: String? = null
    private var failed: String? = null
    private var started = false

    override fun shown() {
        if (started) return
        started = true
        ask("devices.remove", JSONObject().put("device_id", device.id).put("confirm", true)) { r ->
            when (r) {
                is Reply.Ok -> keyChange = r.result.optString("key_change")
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }

    override fun render(page: Page) {
        page.title(words["screen.remove.title", "name" to device.name])
        val change = keyChange
        when {
            failed != null -> {
                page.state(Sign.STOP, failed.orEmpty())
                page.main(words["screen.common.close"]) { nav.pop() }
            }
            change == null -> page.state(Sign.WAIT, words["screen.remove.working"])
            else -> {
                val done = change == "done"
                page.state(if (done) Sign.OK else Sign.WAIT, words[if (done) "screen.remove.done" else "screen.remove.send_soon"])
                val linked = nav.status?.optJSONObject("keeper")?.optBoolean("linked") == true
                if (linked) page.body(words["screen.remove.keeper_secret"])
                if (!done) page.secondary(words["screen.home.send_now"]) { ask("sync.now") { r -> if (r is Reply.Ok) keyChange = "done" } }
                page.main(words["screen.common.close"]) { nav.pop() }
            }
        }
    }
}

/** A guided path when a phone is lost, one step a screen. */
class LostScreen(private val done: () -> Unit) : DeviceListScreen(3) {
    private var step = 1
    private var picked: Device? = null

    override fun back(): Boolean {
        if (step == 1) return false
        step--
        return true
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { if (back()) nav.render() else done() }
        page.title(words["screen.lost.title"])
        failed?.let { page.warning(Sign.STOP, it) }
        if (!nav.isAdmin) {
            page.body(words["screen.lost.ask_admin"])
            page.main(words["screen.common.close"]) { done() }
            return
        }
        val d = picked
        when {
            step == 1 -> {
                val others = devices.filter { !it.me && !it.removed }
                page.body(words[if (others.isEmpty()) "screen.people.alone" else "screen.lost.which"])
                for (other in others) {
                    page.item(other.name, seenWords(this, other)) {
                        picked = other
                        confirmLost(other)
                    }
                }
            }
            step == 2 -> {
                page.body(words["screen.lost.keeps"])
                page.main(words["screen.common.continue"]) { next() }
            }
            step == 3 -> {
                page.body(words["screen.lost.words_question"])
                page.secondary(words["screen.lost.new_words"]) { nav.push(WordsScreen(startNew = true)) }
                page.main(words["screen.common.continue"]) { next() }
            }
            else -> {
                if (d != null) page.state(Sign.OK, words["screen.remove.done"])
                if (devices.count { !it.removed } < 3) page.body(words["screen.lost.add_new"])
                page.main(words["screen.common.close"]) { done() }
            }
        }
    }

    private fun next() {
        step++
        nav.render()
    }

    private fun confirmLost(d: Device) {
        nav.confirm(
            words["screen.remove.title", "name" to d.name],
            words["screen.remove.will"] + " " + words["screen.remove.will_not"],
            words["screen.remove.do"],
        ) {
            ask("devices.remove", JSONObject().put("device_id", d.id).put("confirm", true)) { r ->
                when (r) {
                    is Reply.Ok -> {
                        step = 2
                        load()
                    }
                    is Reply.Failed -> failed = say(r.error)
                }
            }
        }
    }
}
