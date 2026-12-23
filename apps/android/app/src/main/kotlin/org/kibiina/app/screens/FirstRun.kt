package org.kibiina.app.screens

import android.Manifest
import android.accessibilityservice.AccessibilityServiceInfo
import android.content.pm.PackageManager
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import android.view.accessibility.AccessibilityManager
import org.json.JSONArray
import org.json.JSONObject
import org.kibiina.app.engine.Reply
import org.kibiina.app.logic.Maker
import org.kibiina.app.logic.WordList
import org.kibiina.app.logic.strings
import org.kibiina.app.logic.wordsToAsk
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import org.kibiina.app.ui.Sign
import org.kibiina.app.ui.Slot
import org.kibiina.app.ui.Typed
import java.security.SecureRandom

private const val NAME_MOST = 40

class WelcomeScreen : Screen() {
    override fun render(page: Page) {
        page.title(words["screen.welcome.line"])
        nav.said?.let { page.body(it) }
        page.choice(words["screen.welcome.new"], words["screen.welcome.new_about"]) {
            nav.push(NameDeviceScreen { name -> nav.push(NameCircleScreen(name)) })
        }
        page.choice(words["screen.welcome.join"], words["screen.welcome.join_about"]) {
            nav.push(NameDeviceScreen { name -> nav.push(JoinScreen(name)) })
        }
        page.choice(words["screen.welcome.restore"], words["screen.welcome.restore_about"]) {
            nav.push(NameDeviceScreen { name -> nav.push(RestoreWordsScreen(name)) })
        }
    }
}

/** The name others see. It cannot be changed after the device joins. */
class NameDeviceScreen(private val next: (String) -> Unit) : Screen() {
    // The phone's model, never "this device" (G-290).
    private val typed = Typed(Build.MODEL.orEmpty().take(NAME_MOST).ifBlank { "" })

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.name_device.title"])
        page.body(words["screen.name_device.why"])
        var note: Slot? = null
        var button: android.widget.Button? = null
        val update = {
            val name = typed.text.trim()
            note?.fill {
                if (name.isEmpty()) muted(words["screen.name_device.empty"])
                if (typed.text.length >= NAME_MOST) muted(words["screen.name_device.too_long"])
            }
            button?.let { page.enable(it, name.isNotEmpty()) }
        }
        page.field(words["screen.name_device.label"], typed, most = NAME_MOST) { update() }
        note = page.slot()
        page.muted(words["screen.name_device.fixed"])
        button = page.main(words["screen.common.continue"]) { next(typed.text.trim()) }
        update()
    }
}

class NameCircleScreen(private val deviceName: String) : Screen() {
    private val typed = Typed()
    private var making = false
    private var failed: String? = null

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.name_circle.title"])
        var button: android.widget.Button? = null
        page.field(words["screen.name_circle.label"], typed, most = NAME_MOST) { text ->
            button?.let { page.enable(it, text.isNotBlank() && !making) }
        }
        for (key in listOf("screen.name_circle.example_farm", "screen.name_circle.example_family", "screen.name_circle.example_business")) {
            page.secondary(words[key]) {
                typed.text = words[key]
                typed.cursor = -1
                nav.render()
            }
        }
        failed?.let { page.warning(Sign.STOP, it) }
        if (making) page.muted(words["screen.name_circle.making"])
        button = page.main(words["screen.common.continue"], typed.text.isNotBlank() && !making) { create() }
    }

    private fun create() {
        if (making) return
        making = true
        failed = null
        nav.render()
        val params = JSONObject().put("device_name", deviceName).put("circle_name", typed.text.trim())
        nav.app.engine.request("circle.create", params) { r ->
            making = false
            when (r) {
                is Reply.Ok -> {
                    nav.eightWords = r.result.optJSONArray("words").strings()
                    nav.app.noteCircle(true)
                    nav.refreshStatus()
                    Setup.go(nav, Setup.WORDS)
                }
                is Reply.Failed -> {
                    failed = say(r.error)
                    nav.render()
                }
            }
        }
    }
}

/** The eight words, shown once, to be written on paper. No copy, no file, no log. */
class WordsShowScreen(private val next: () -> Unit) : Screen() {
    override val secret = true
    private var gone = false
    private var failed: String? = null
    private var heard = false

    override fun shown() {
        if (nav.eightWords != null) return
        // The app was closed before they were written down: a new set, and the old one stops working.
        gone = true
        ask("words.new") { r ->
            when (r) {
                is Reply.Ok -> nav.eightWords = r.result.optJSONArray("words").strings()
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }

    override fun render(page: Page) {
        page.title(words["screen.words_show.title"])
        page.body(words["screen.words_show.why"])
        if (gone) page.warning(Sign.WARN, words["screen.words_show.gone"])
        failed?.let { page.warning(Sign.STOP, it) }
        val eight = nav.eightWords
        if (eight == null) {
            if (failed == null) page.state(Sign.WAIT, words["screen.common.checking"])
            else page.main(words["screen.common.try_again"]) {
                failed = null
                shown()
                nav.render()
            }
            return
        }
        page.body(words["screen.words_show.write"])
        // With a screen reader on, the words are spoken only when asked for.
        val reader = screenReaderOn()
        page.numbered(eight, hidden = reader)
        if (reader) {
            if (!heard) page.muted(words["screen.words_show.read_aloud_warning"])
            page.secondary(words["screen.words_show.read_aloud"]) {
                heard = true
                @Suppress("DEPRECATION")
                nav.activity?.window?.decorView?.announceForAccessibility(
                    eight.mapIndexed { i, w -> "${i + 1} $w" }.joinToString(", "),
                )
                nav.render()
            }
        }
        page.body(words["screen.words_show.keep_apart"])
        page.main(words["screen.words_show.done"]) { next() }
    }

    private fun screenReaderOn(): Boolean {
        val manager = nav.app.getSystemService(AccessibilityManager::class.java)
        return manager.isTouchExplorationEnabled ||
            manager.getEnabledAccessibilityServiceList(AccessibilityServiceInfo.FEEDBACK_SPOKEN).isNotEmpty()
    }
}

/** Three of the eight words, typed from the paper. */
class WordsCheckScreen(private val onBack: () -> Unit, private val done: () -> Unit) : Screen() {
    override val secret = true
    private val random = SecureRandom()
    private val asked = wordsToAsk { random.nextInt(it) }
    private val typed = List(asked.size) { Typed() }
    private var list: WordList? = null
    private var wrong = false
    private var right = false

    override fun shown() {
        ask("words.list") { r -> if (r is Reply.Ok) list = WordList(r.result.optJSONArray("words").strings()) }
    }

    override fun back(): Boolean {
        onBack()
        return true
    }

    override fun render(page: Page) {
        page.title(words["screen.words_check.title"])
        page.body(words["screen.words_check.why"])
        page.muted(words["screen.words_check.english"])
        var button: android.widget.Button? = null
        val ready = { list?.let { l -> typed.all { l.resolve(it.text) != null } } == true }
        asked.forEachIndexed { i, number ->
            var slot: Slot? = null
            val show = { text: String ->
                slot?.fill { suggestions(this, text, typed[i]) }
                button?.let { page.enable(it, ready()) }
            }
            page.field(words["screen.words_check.word_n", "number" to number], typed[i], secret = true, next = i < 2) {
                wrong = false
                show(it)
            }
            slot = page.slot()
            show(typed[i].text)
        }
        if (wrong) {
            page.warning(Sign.WARN, words["screen.words_check.wrong"])
            page.secondary(words["screen.common.back"]) { onBack() }
        }
        if (right) page.warning(Sign.OK, words["screen.words_check.right"])
        button = page.main(words["screen.common.continue"], ready()) { check() }
        page.quiet(words["screen.words_check.skip"]) {
            nav.confirm(
                words["screen.words_check.skip_title"],
                words["screen.words_check.skip_body"],
                words["screen.words_check.skip_confirm"],
            ) { done() }
        }
    }

    private fun suggestions(page: Page, text: String, into: Typed) {
        val l = list ?: return
        if (text.isBlank() || l.resolve(text) != null) return
        val offer = l.suggest(text)
        if (offer.isEmpty()) {
            page.muted(words["screen.words_check.not_a_word"])
            page.chips(l.nearest(text)) { pick(into, it) }
        } else {
            page.chips(offer) { pick(into, it) }
        }
    }

    private fun pick(into: Typed, word: String) {
        into.text = word
        into.cursor = -1
        nav.render()
    }

    private fun check() {
        if (right) return
        val l = list ?: return
        val eight = nav.eightWords ?: return onBack()
        if (asked.indices.any { l.resolve(typed[it].text) != eight[asked[it] - 1] }) {
            wrong = true
            nav.render()
            return
        }
        right = true
        nav.render()
        ask("words.confirmed") { r ->
            if (r is Reply.Failed) nav.said = say(r.error)
            nav.eightWords = null
            done()
        }
    }
}

private val PLACES = listOf("home" to "screen.place.home", "farm" to "screen.place.farm", "work" to "screen.place.work")

/** The words for a place note: the three usual ones, or what was typed. */
fun placeWords(screen: Screen, place: String): String =
    PLACES.firstOrNull { it.first == place }?.let { screen.words[it.second] } ?: place

/** Where a device lives. Copies in one place are not safe. */
class PlaceScreen(private val deviceId: String?, private val done: () -> Unit) : Screen() {
    private var choice: String? = null
    private val other = Typed()
    private var saving = false

    override fun render(page: Page) {
        if (deviceId != null) page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.place.title"])
        page.body(words["screen.place.why"])
        nav.said?.let { page.warning(Sign.STOP, it) }
        for ((note, key) in PLACES) {
            page.radio(words[key], "", choice == note) {
                choice = note
                nav.render()
            }
        }
        page.radio(words["screen.place.other"], "", choice == "other") {
            choice = "other"
            other.focused = true
            nav.render()
        }
        var button: android.widget.Button? = null
        if (choice == "other") {
            page.field(words["screen.place.other_label"], other, most = NAME_MOST) {
                button?.let { b -> page.enable(b, it.isNotBlank()) }
            }
        }
        val ready = choice != null && (choice != "other" || other.text.isNotBlank()) && !saving
        button = page.main(words["screen.common.continue"], ready) { save() }
        page.quiet(words["screen.place.not_now"]) { done() }
    }

    private fun save() {
        val place = if (choice == "other") other.text.trim() else choice ?: return
        val id = deviceId ?: nav.status?.optString("device_id") ?: return
        saving = true
        ask("devices.set_place", JSONObject().put("device_id", id).put("place", place)) { r ->
            saving = false
            if (r is Reply.Failed) nav.said = say(r.error) else done()
        }
    }
}

/** Ask to be left running, with the steps for phone makers that close apps. */
class KeepRunningScreen(private val done: () -> Unit) : Screen() {
    private var refused = false

    private fun allowed(): Boolean =
        nav.app.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(nav.app.packageName)

    override fun render(page: Page) {
        page.title(words["screen.keep_running.title"])
        page.body(words["screen.keep_running.why"])
        val ok = allowed()
        if (!ok) page.body(words["screen.keep_running.battery"])
        Maker.of(Build.MANUFACTURER, Build.BRAND)?.let { maker ->
            page.body(words["screen.keep_running.maker", "maker" to maker.label])
            for (n in 1..maker.steps) {
                page.muted(words["screen.keep_running.maker_step", "number" to n, "total" to maker.steps])
                page.body(words["screen.keep_running.${maker.key}_$n"])
            }
            page.secondary(words["screen.permission.open_settings"]) {
                nav.settings(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, own = true)
            }
        }
        if (needsNotifications()) {
            page.body(words["screen.permission.notifications"])
            page.secondary(words["screen.permission.allow"]) { askNotifications() }
        }
        if (ok) {
            page.main(words["screen.common.continue"]) { done() }
        } else {
            if (refused) page.muted(words["screen.keep_running.refused"])
            page.main(words["screen.keep_running.allow"]) { askBattery() }
            page.quiet(words["screen.keep_running.not_now"]) {
                nav.said = words["screen.keep_running.refused"]
                done()
            }
        }
    }

    private fun needsNotifications() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
        nav.app.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED

    private fun askNotifications() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) nav.permissions(Manifest.permission.POST_NOTIFICATIONS)
    }

    /** The system's own question. It is the reason this app is not in a store (ADR-0054). */
    @android.annotation.SuppressLint("BatteryLife")
    private fun askBattery() {
        refused = true
        nav.settings(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, own = true)
    }
}
