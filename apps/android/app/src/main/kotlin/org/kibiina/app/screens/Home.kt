package org.kibiina.app.screens

import android.provider.Settings
import org.json.JSONObject
import org.kibiina.app.engine.Reply
import org.kibiina.app.logic.Fix
import org.kibiina.app.logic.HomeState
import org.kibiina.app.logic.Sentence
import org.kibiina.app.logic.Words
import org.kibiina.app.logic.longOrNull
import org.kibiina.app.logic.problems
import org.kibiina.app.logic.sentence
import org.kibiina.app.logic.strings
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import org.kibiina.app.ui.Sign
import org.kibiina.app.ui.TabScreen

/** What `circle.status` and the app's own memory say about safety. */
fun homeState(screen: Screen): HomeState? {
    val nav = screen.nav
    val s = nav.status ?: return null
    return HomeState(
        safe = s.optBoolean("safe"),
        reasons = s.optJSONArray("reasons").strings().toSet(),
        unsent = s.optLong("unsent"),
        copies = s.optLong("copies"),
        admin = s.optString("role") == "admin",
        damaged = nav.damaged,
        unsentSinceMs = nav.app.prefs.getLong("unsent_since", 0),
        wordsTestedMs = s.longOrNull("words_tested_ms"),
        circleSinceMs = nav.app.prefs.getLong("circle_since", 0),
    )
}

/** Where a sentence's one button leads. */
fun fix(screen: Screen, fix: Fix, send: () -> Unit) {
    val nav = screen.nav
    when (fix) {
        Fix.CHECK_DEVICE -> nav.push(DoctorScreen())
        Fix.FREE_SPACE -> nav.push(FreeSpaceScreen())
        Fix.ADD_DEVICE -> if (nav.isAdmin) nav.push(InviteScreen()) else nav.tab(3)
        Fix.SEND_NOW -> send()
        Fix.HOW -> nav.settings(Settings.ACTION_DATE_SETTINGS)
        Fix.SAY_PLACES -> nav.tab(3)
        Fix.CHECK_WORDS -> nav.push(WordsScreen())
        Fix.NONE -> {}
    }
}

/** Are my records safe? One sentence, one button to fix it, then the facts. */
class HomeScreen : TabScreen(0) {
    override val route = "home"
    private var sending = false
    private var failed: String? = null
    private var keeperName: String? = null
    private var paused = false

    override fun shown() {
        nav.refreshStatus()
    }

    override fun event(name: String, params: JSONObject) {
        if (name == "sync.done") failed = null
    }

    override fun render(page: Page) {
        val s = nav.status ?: return
        paused = s.optBoolean("paused")
        if (paused) {
            page.bar(words["screen.home.paused"], words["screen.home.resume"]) {
                ask("sync.resume") { r -> if (r is Reply.Failed) failed = say(r.error) else nav.refreshStatus() }
            }
        }
        page.title(s.optString("circle_name"))
        val state = homeState(this) ?: return
        val now = System.currentTimeMillis()
        val first = sentence(state, now)
        page.state(Sign.of(first.level), words[first.key])
        nav.said?.let { page.body(it) }
        failed?.let { page.warning(Sign.WARN, it) }
        val all = problems(state, now)
        if (all.size > 1) page.link(words["screen.home.more_problems"]) { nav.push(ProblemsScreen()) }
        // One tap to each circle app (ADR-0058).
        for (app in nav.app.addedApps) {
            page.secondary(words["screen.apps.open_named", "name" to app]) { nav.push(AppScreen(app, openNow = true)) }
        }
        facts(page, s)
        val button = first.button
        if (button != null) {
            page.main(words[button], !sending) { fix(this, first.fix) { send() } }
        }
        if (first.fix != Fix.SEND_NOW) page.quiet(words["screen.home.send_now"]) { send() }
    }

    private fun facts(page: Page, s: JSONObject) {
        val last = s.optLong("last_sync_ms")
        page.fact(words["screen.home.last_sent"], if (last > 0) nav.time(last) else words["screen.common.never"])
        val unsent = s.optLong("unsent")
        page.fact(words["screen.home.waiting_count"], if (unsent > 0) "$unsent" else words["screen.home.none_waiting"])
        page.fact(words["screen.home.copies"], words["screen.home.copies_value", "copies" to s.optLong("copies"), "places" to s.optLong("places")]) {
            nav.tab(3)
        }
        if (s.optString("role") == "admin") {
            val tested = s.optLong("words_tested_ms")
            page.fact(words["screen.home.words_tested"], if (tested > 0) nav.date(tested) else words["screen.common.never"]) {
                nav.push(WordsScreen())
            }
        }
        val keeper = s.optJSONObject("keeper") ?: JSONObject()
        val name = keeperName ?: words["screen.keeper.title"]
        val value = when {
            !keeper.optBoolean("linked") -> words["screen.home.keeper_none"]
            keeper.optBoolean("reachable") -> words["screen.home.keeper_ok", "name" to name]
            else -> words["screen.home.keeper_away", "name" to name]
        }
        page.fact(words["screen.home.keeper"], value) { nav.push(if (nav.isAdmin) KeeperScreen() else LinkScreen()) }
        page.fact(words["screen.home.data_today"], Words.size(s.optLong("data_today_bytes"))) { nav.push(DataScreen()) }
        if (sending) page.muted(words["screen.common.checking"])
    }

    private fun send() {
        if (sending) return
        sending = true
        failed = null
        nav.render()
        ask("sync.now") { r ->
            sending = false
            // Said once: the next try says it again only if it fails again.
            failed = (r as? Reply.Failed)?.let { say(it.error) }
            nav.refreshStatus()
        }
    }
}

/** Every problem that holds now, the worst first. */
class ProblemsScreen : Screen() {
    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.doctor.problems"])
        val state = homeState(this) ?: return
        val all: List<Sentence> = problems(state, System.currentTimeMillis())
        if (all.isEmpty()) page.state(Sign.OK, words["screen.home.safe"])
        for (problem in all) {
            page.warning(Sign.of(problem.level), words[problem.key])
            val button = problem.button ?: continue
            page.secondary(words[button]) {
                fix(this, problem.fix) { ask("sync.now") { r -> if (r is Reply.Failed) nav.said = say(r.error) } }
            }
        }
    }
}
