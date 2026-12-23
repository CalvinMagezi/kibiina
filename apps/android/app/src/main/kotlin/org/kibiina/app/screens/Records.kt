package org.kibiina.app.screens

import org.json.JSONObject
import org.kibiina.app.engine.Reply
import org.kibiina.app.files.thumbnail
import org.kibiina.app.logic.Device
import org.kibiina.app.logic.Devices
import org.kibiina.app.logic.Record
import org.kibiina.app.logic.closed
import org.kibiina.app.logic.correction
import org.kibiina.app.logic.notSent
import org.kibiina.app.logic.objects
import org.kibiina.app.logic.oddDate
import org.kibiina.app.logic.stringOrNull
import org.kibiina.app.logic.tooLong
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import org.kibiina.app.ui.Sign
import org.kibiina.app.ui.Slot
import org.kibiina.app.ui.TabScreen
import org.kibiina.app.ui.Typed

/** A page of records, small enough for a phone with little memory. */
private const val PAGE = 50

fun recordOf(o: JSONObject) = Record(
    id = o.optString("id"),
    authorId = o.optString("author_id"),
    author = o.optString("author_name"),
    ms = o.optLong("ms"),
    kind = o.optString("kind"),
    text = o.optString("text"),
    photoPath = o.stringOrNull("photo_path"),
)

class RecordsScreen : TabScreen(1) {
    override val route = "records"
    private val query = Typed()
    private var author: Device? = null
    private var records = mutableListOf<Record>()
    private var next: String? = null
    private var total = 0L
    private var loaded = false
    private var failed: String? = null
    private var people: List<Device> = emptyList()
    private var run = 0
    private var list: Slot? = null

    override fun shown() {
        ask("devices.list") { r -> if (r is Reply.Ok) people = Devices.of(r.result) }
        load(null)
    }

    override fun event(name: String, params: JSONObject) {
        if (name == "records.changed") load(null)
    }

    private fun load(before: String?) {
        val mine = ++run
        val params = JSONObject().put("limit", PAGE)
        before?.let { params.put("before", it) }
        query.text.trim().takeIf { it.isNotEmpty() }?.let { params.put("query", it) }
        author?.let { params.put("author_id", it.id) }
        nav.app.engine.request("records.list", params) { r ->
            if (mine != run || this !in nav.stack) return@request
            when (r) {
                is Reply.Ok -> {
                    val page = r.result.optJSONArray("records").objects().map(::recordOf)
                    if (before == null) records = page.toMutableList() else records.addAll(page)
                    next = r.result.stringOrNull("next")
                    total = r.result.optLong("total")
                    loaded = true
                    failed = null
                }
                is Reply.Failed -> failed = say(r.error)
            }
            list?.fill { rows(this) }
        }
    }

    override fun render(page: Page) {
        page.title(words["screen.nav.records"])
        nav.said?.let { page.warning(Sign.OK, it) }
        page.field(words["screen.records.search"], query) { load(null) }
        val who = author?.name ?: words["screen.records.everyone"]
        page.secondary(words["screen.records.filter_person"] + ": " + who) {
            nav.push(PersonFilterScreen(people, author) { picked ->
                author = picked
                nav.pop()
            })
        }
        if (!nav.canWrite) page.muted(words["screen.records.look_only"])
        list = page.slot()
        list?.fill { rows(this) }
        if (nav.canWrite) {
            page.main(words["screen.records.add_note"]) { nav.push(AddNoteScreen(null)) }
            if ("photos" in nav.features) page.quiet(words["screen.records.add_photo"]) { nav.push(AddPhotoScreen()) }
        }
    }

    private fun rows(page: Page) {
        failed?.let { page.warning(Sign.STOP, it) }
        if (!loaded) {
            page.muted(words["screen.common.checking"])
            return
        }
        if (records.isEmpty()) {
            if (query.text.isBlank() && author == null) {
                page.body(words["screen.records.empty"])
                page.muted(words["screen.records.empty_about"])
            } else {
                page.body(words["screen.records.nothing_found"])
                page.secondary(words["screen.records.clear_search"]) {
                    query.text = ""
                    query.cursor = -1
                    author = null
                    load(null)
                    nav.render()
                }
            }
            return
        }
        val me = nav.status?.optString("device_id").orEmpty()
        val waiting = notSent(records, me, nav.status?.optLong("unsent") ?: 0)
        val now = System.currentTimeMillis()
        for (r in records) {
            val removed = people.firstOrNull { it.id == r.authorId }?.removed == true
            val who = if (removed) "${r.author} (${words["screen.records.removed_person"]})" else r.author
            val notes = buildList {
                add("$who, ${nav.time(r.ms)}")
                if (oddDate(r.ms, now)) add(words["screen.records.odd_date"])
                if (r.id in waiting) add(words["screen.records.not_sent"])
            }.joinToString("\n")
            val title = when {
                closed(r) -> words["screen.records.closed_one"]
                r.photoPath != null -> "▣  " + r.text.lineSequence().first().take(120)
                else -> r.text.lineSequence().first().take(120)
            }
            val sign = if (r.id in waiting) Sign.WAIT else if (closed(r)) Sign.WARN else null
            page.item(title, notes, sign, if (closed(r)) null else ({ nav.push(RecordScreen(r)) }))
        }
        next?.let { id -> page.secondary(words["screen.records.more"]) { load(id) } }
    }
}

/** Whose records to show. */
class PersonFilterScreen(private val people: List<Device>, private val now: Device?, private val pick: (Device?) -> Unit) : Screen() {
    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.records.filter_person"])
        page.radio(words["screen.records.everyone"], "", now == null) { pick(null) }
        for (person in people) {
            val about = if (person.removed) words["screen.records.removed_person"] else ""
            page.radio(person.name, about, now?.id == person.id) { pick(person) }
        }
    }
}

/** One record, whole. */
class RecordScreen(private val record: Record) : Screen() {
    private var full: String? = null
    private var fetching = false
    private var failed: String? = null

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.muted("${record.author}, ${nav.time(record.ms)}")
        if (oddDate(record.ms, System.currentTimeMillis())) page.warning(Sign.WARN, words["screen.records.odd_date"])
        page.body(record.text)
        val picture = full ?: record.photoPath
        if (picture != null) {
            val bitmap = thumbnail(picture, 1600)
            if (bitmap != null) page.picture(bitmap, record.text) else page.muted(words["screen.records.photo_later"])
            if (full == null) {
                failed?.let { page.warning(Sign.WARN, it) }
                page.secondary(words["screen.record.fetch_photo"], !fetching) { fetch() }
            }
        }
        if (nav.canWrite) page.main(words["screen.record.correct"]) { nav.push(AddNoteScreen(record)) }
    }

    private fun fetch() {
        fetching = true
        failed = null
        ask("records.photo", JSONObject().put("id", record.id)) { r ->
            fetching = false
            when (r) {
                is Reply.Ok -> full = r.result.optString("path")
                is Reply.Failed -> failed = if (r.error.code == "file.not_found") words["screen.records.photo_later"] else say(r.error)
            }
        }
    }
}

/**
 * Write a note, or one that corrects an older record. What is typed is kept on the phone until
 * it is saved, so that nothing is lost by leaving.
 */
class AddNoteScreen(private val correcting: Record?) : Screen() {
    private val key = "draft_" + (correcting?.id ?: "note")
    private val typed = Typed()
    private var saving = false
    private var restored = false
    private var failed: String? = null

    override fun shown() {
        if (typed.text.isEmpty()) {
            typed.text = nav.app.prefs.getString(key, "").orEmpty()
            restored = typed.text.isNotEmpty()
        }
        typed.focused = true
    }

    private fun keep(text: String) = nav.app.prefs.edit().apply { if (text.isBlank()) remove(key) else putString(key, text) }.apply()

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(if (correcting != null) words["screen.add_note.correcting"] else words["screen.records.add_note"])
        if (correcting != null) {
            page.muted(words["screen.add_note.correct_about"])
            page.item(correcting.text.take(200), "${correcting.author}, ${nav.time(correcting.ms)}")
        }
        if (restored) page.muted(words["screen.add_note.draft"])
        failed?.let { page.warning(Sign.STOP, it) }
        var note: Slot? = null
        var button: android.widget.Button? = null
        val check = {
            val long = tooLong(full())
            note?.fill { if (long) warning(Sign.WARN, words["screen.add_note.too_long"]) }
            button?.let { page.enable(it, typed.text.isNotBlank() && !long && !saving) }
        }
        page.field(words["screen.add_note.label"], typed, lines = 5) {
            keep(it)
            check()
        }
        note = page.slot()
        button = page.main(words["screen.add_note.save"]) { save() }
        check()
    }

    private fun full(): String {
        val old = correcting ?: return typed.text.trim()
        return correction(words["screen.record.correction"], old, nav.date(old.ms), typed.text.trim())
    }

    private fun save() {
        if (saving) return
        saving = true
        failed = null
        val params = JSONObject().put("text", full())
        correcting?.kind?.takeIf { it.isNotEmpty() }?.let { params.put("kind", it) }
        ask("records.add", params) { r ->
            saving = false
            when (r) {
                is Reply.Ok -> {
                    keep("")
                    typed.text = ""
                    val offline = nav.app.phone.state.network == "none"
                    nav.said = words["screen.add_note.saved"] + if (offline) ". " + words["screen.add_note.will_send"] else ""
                    nav.tab(1)
                }
                // The text stays in the field.
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }
}
