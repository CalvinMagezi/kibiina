package org.kibiina.app.screens

import android.content.Context
import org.kibiina.app.SHORTCUT
import org.kibiina.app.logic.isAppName
import org.kibiina.app.KibiinaApp
import org.kibiina.app.R
import org.kibiina.app.ui.Nav
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import org.kibiina.app.ui.Sign
import org.kibiina.app.ui.Tab

/** The first run, remembered step by step so that closing the app resumes it. */
object Setup {
    const val WORDS = "words"
    const val CHECK = "check"
    const val PLACE = "place"
    const val KEEP = "keep"
    const val DONE = "done"
    private const val KEY = "setup"

    fun step(app: KibiinaApp): String = app.prefs.getString(KEY, DONE) ?: DONE

    fun done(app: KibiinaApp): Boolean = step(app) == DONE

    fun set(app: KibiinaApp, step: String) {
        app.prefs.edit().putString(KEY, step).apply()
    }

    /** Move to a step and show its screen, with nothing behind it. */
    fun go(nav: Nav, step: String) {
        set(nav.app, step)
        nav.reset(screenFor(nav, step))
    }

    fun screenFor(nav: Nav, step: String): Screen = when (step) {
        WORDS -> WordsShowScreen { go(nav, CHECK) }
        CHECK -> WordsCheckScreen(onBack = { go(nav, WORDS) }) { go(nav, PLACE) }
        PLACE -> PlaceScreen(null) { go(nav, KEEP) }
        KEEP -> KeepRunningScreen { go(nav, DONE) }
        else -> HomeScreen()
    }
}

/** The first screen when the stack is empty. */
fun rootScreen(nav: Nav): Screen = when {
    nav.hasCircle -> Setup.screenFor(nav, Setup.step(nav.app))
    nav.join.stage != org.kibiina.app.logic.JoinFlow.Stage.IDLE -> JoinProgressScreen()
    else -> WelcomeScreen()
}

/** A screen by its name, for a notification or after the system ended the app. */
fun screenFor(route: String): Screen? = when (route) {
    "home" -> HomeScreen()
    "records" -> RecordsScreen()
    "files" -> FilesScreen()
    "people" -> PeopleScreen()
    "more" -> MoreScreen()
    "words" -> WordsScreen()
    "updates" -> UpdatesScreen()
    "keeper" -> KeeperScreen()
    "carry" -> CarryScreen()
    "apps" -> AppsScreen()
    "data" -> DataScreen()
    "doctor" -> DoctorScreen()
    "invite" -> InviteScreen()
    else -> appScreen(route)
}

/** `app:<name>` shows one circle app; `open-app:<name>`, from a shortcut, also starts it. */
private fun appScreen(route: String): Screen? {
    val openNow = route.startsWith(SHORTCUT)
    val name = route.removePrefix(if (openNow) SHORTCUT else "app:")
    return if ((openNow || route.startsWith("app:")) && isAppName(name)) AppScreen(name, openNow) else null
}

/** The bar at the bottom: always with words under the pictures. */
object Tabs {
    fun open(index: Int): Screen = when (index) {
        1 -> RecordsScreen()
        2 -> FilesScreen()
        3 -> PeopleScreen()
        4 -> MoreScreen()
        else -> HomeScreen()
    }

    fun bar(nav: Nav, selected: Int): List<Tab> = listOf(
        R.drawable.ic_tab_home to "screen.nav.home",
        R.drawable.ic_tab_records to "screen.nav.records",
        R.drawable.ic_tab_files to "screen.nav.files",
        R.drawable.ic_tab_people to "screen.nav.people",
        R.drawable.ic_tab_more to "screen.nav.more",
    ).mapIndexed { index, (icon, key) -> Tab(icon, nav.words[key], index == selected) { nav.tab(index) } }
}

/** Each language is named in its own words, so that a person can find theirs. */
class LanguageScreen(private val fromMore: Boolean = false) : Screen() {
    override fun render(page: Page) {
        if (fromMore) page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.language.title"])
        val chosen = if (nav.app.languageChosen) nav.app.language else systemLanguage(nav.app)
        for ((code, name) in listOf("en" to "English", "lg" to "Oluganda")) {
            page.radio(name, "", code == chosen) { choose(code) }
        }
        if (!fromMore) page.main(words["screen.common.continue"]) { choose(chosen) }
    }

    private fun choose(code: String) {
        nav.app.chooseLanguage(code)
        if (fromMore) nav.pop() else nav.reset()
    }

    private fun systemLanguage(context: Context): String =
        if (context.resources.configuration.locales[0].language == "lg") "lg" else "en"
}

/** The records cannot be read. Nothing here deletes anything. */
class DamagedScreen : Screen() {
    override fun render(page: Page) {
        page.state(Sign.STOP, words["attention.storage_damaged"])
        page.main(words["screen.damaged.export"]) { nav.push(ExportScreen()) }
        page.quiet(words["screen.damaged.restore"]) {
            // Getting records back needs a blank phone, so what is damaged goes first, said plainly.
            nav.confirm(words["screen.delete.title"], words["screen.delete.last_copy"], words["screen.delete.do"]) {
                ask("circle.delete_local", org.json.JSONObject().put("confirm", true)) { r ->
                    if (r is org.kibiina.app.engine.Reply.Failed) {
                        nav.said = say(r.error)
                    } else {
                        nav.app.forgetCircle()
                        nav.restoreFresh()
                    }
                }
            }
        }
        page.quiet(words["screen.damaged.help"]) { nav.push(ReportScreen()) }
    }
}
