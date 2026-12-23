package org.kibiina.app.ui

import org.json.JSONObject
import org.kibiina.app.engine.EngineError
import org.kibiina.app.engine.Reply
import org.kibiina.app.logic.Words

/**
 * One screen of `apps/design`. It keeps what a person typed and what the engine answered, and is
 * drawn again from that: after a reply, an event or a turn of the phone.
 */
abstract class Screen {
    lateinit var nav: Nav

    /** Blocks screenshots and hides the app switcher's picture (words, codes, keeper lines). */
    open val secret: Boolean get() = false

    /** Which of the five tabs this screen sits under, or null to show no bar. */
    open val tab: Int? get() = null

    /** Enough to open this screen again after the system ended the app. */
    open val route: String? get() = null

    /** A code on screen that another camera must read. */
    open val bright: Boolean get() = false

    var scrollY = 0

    val words: Words get() = nav.words

    abstract fun render(page: Page)

    /** It became the top screen: ask the engine for what it shows. */
    open fun shown() {}

    open fun event(name: String, params: JSONObject) {}

    /** True when the screen dealt with back itself. */
    open fun back(): Boolean = false

    /** It left the stack for good. */
    open fun closed() {}

    /** Ask the engine. A reply for a screen that is gone is dropped; otherwise it redraws. */
    fun ask(
        cmd: String,
        params: JSONObject = JSONObject(),
        progress: ((JSONObject) -> Unit)? = null,
        reply: (Reply) -> Unit,
    ) {
        nav.app.engine.request(cmd, params, progress) { r ->
            if (this in nav.stack) {
                reply(r)
                nav.render()
            }
        }
    }

    fun say(error: EngineError): String = nav.errorText(error)
}

/** A screen under one of the five tabs. */
abstract class TabScreen(final override val tab: Int) : Screen()
