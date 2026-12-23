package org.kibiina.app.screens

import android.widget.Button
import org.kibiina.app.engine.Reply
import org.kibiina.app.logic.WordList
import org.kibiina.app.logic.strings
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import org.kibiina.app.ui.Slot
import org.kibiina.app.ui.Typed

/** Eight fields with suggestions, for getting records back and for testing the words. */
class EightWords {
    private val typed = List(8) { Typed() }
    private var list: WordList? = null

    /** The engine's word list, asked once. */
    fun load(screen: Screen) {
        if (list != null) return
        screen.ask("words.list") { r -> if (r is Reply.Ok) list = WordList(r.result.optJSONArray("words").strings()) }
    }

    val empty: Boolean get() = typed.all { it.text.isEmpty() }

    fun clear() = typed.forEach {
        it.text = ""
        it.cursor = -1
    }

    /** The eight words, or null until every field holds one. */
    fun words(): List<String>? {
        val l = list ?: return null
        val all = typed.map { l.resolve(it.text) ?: return null }
        return all
    }

    fun render(screen: Screen, page: Page, button: () -> Button?) {
        for (i in 0 until 8) {
            var slot: Slot? = null
            val show = { text: String ->
                slot?.fill { suggestions(screen, this, text, typed[i]) }
                button()?.let { page.enable(it, words() != null) }
            }
            page.field(screen.words["screen.restore_words.word_n", "number" to i + 1], typed[i], secret = true, next = i < 7) { show(it) }
            slot = page.slot()
            if (typed[i].focused) show(typed[i].text)
        }
    }

    private fun suggestions(screen: Screen, page: Page, text: String, into: Typed) {
        val l = list ?: return
        if (text.isBlank() || l.resolve(text) == text.trim().lowercase()) return
        val offer = l.suggest(text)
        val words = if (offer.isEmpty()) {
            page.muted(screen.words["screen.words_check.not_a_word"])
            l.nearest(text)
        } else {
            offer
        }
        page.chips(words) { word ->
            into.text = word
            into.cursor = -1
            screen.nav.render()
        }
    }
}
