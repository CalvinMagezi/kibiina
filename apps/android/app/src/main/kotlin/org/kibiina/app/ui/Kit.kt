package org.kibiina.app.ui

import android.app.Activity
import android.content.res.ColorStateList
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.graphics.drawable.StateListDrawable
import android.os.Build
import android.text.Editable
import android.text.InputFilter
import android.text.InputType
import android.text.TextWatcher
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowInsets
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.Button
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.Switch
import android.widget.TextView
import org.kibiina.app.R
import org.kibiina.app.logic.Level

/** The shape that goes with every state, so that colour is never the only sign. */
enum class Sign(val icon: Int, val colour: Int) {
    OK(R.drawable.ic_state_ok, R.color.kb_ok),
    WARN(R.drawable.ic_state_warn, R.color.kb_warn),
    STOP(R.drawable.ic_state_stop, R.color.kb_danger),
    WAIT(R.drawable.ic_state_wait, R.color.kb_text_muted),
    ;

    companion object {
        fun of(level: Level) = when (level) {
            Level.OK -> OK
            Level.WARN -> WARN
            Level.STOP -> STOP
            Level.WAIT -> WAIT
        }
    }
}

/** One of the five places in the bar at the bottom. */
data class Tab(val icon: Int, val label: String, val selected: Boolean, val tap: () -> Unit)

/** A field a person is typing in, kept across a redraw of its screen. */
class Typed(var text: String = "") {
    internal var cursor = -1
    internal var focused = false
}

/** A part of a screen that can be filled again while a person types, without redrawing it all. */
class Slot internal constructor(private val page: Page, private val box: LinearLayout) {
    fun fill(build: Page.() -> Unit) {
        box.removeAllViews()
        page.into(box) { page.build() }
    }
}

/**
 * One screen, built from top to bottom: words scroll, the one main button stays at the bottom in
 * thumb reach. Sizes follow `apps/design/tokens.json`; text follows the phone's font size.
 */
class Page(private val activity: Activity) {
    private val top = column()
    private var content = column()
    private val bottom = column()
    private var tabs: List<Tab> = emptyList()
    private var focus: Pair<EditText, Typed>? = null

    /** The scrolling part, so that where a person was is kept across a redraw. */
    var scroll: ScrollView? = null

    /** The state this page shows, for a screen reader to hear when it changes. */
    var spoken: String? = null
        private set
    private var root: View? = null
        private set

    internal fun into(box: LinearLayout, build: () -> Unit) {
        val before = content
        content = box
        build()
        content = before
    }

    /** A back button above the words. */
    fun back(label: String, tap: () -> Unit) {
        val button = button("‹  $label", tap)
        button.background = shape(R.color.kb_bg, R.color.kb_bg)
        button.setTextColor(colour(R.color.kb_link))
        button.gravity = Gravity.CENTER_VERTICAL or Gravity.START
        button.setPadding(0, 0, dp(16), 0)
        content.addView(button, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT))
    }

    /** A thin bar above everything: no connection, or sending is paused. */
    fun bar(text: String, action: String? = null, tap: () -> Unit = {}) {
        val row = LinearLayout(activity)
        row.orientation = LinearLayout.HORIZONTAL
        row.gravity = Gravity.CENTER_VERTICAL
        row.setPadding(dp(24), dp(6), dp(16), dp(6))
        row.setBackgroundColor(colour(R.color.kb_surface))
        row.addView(label(text, 16f, false, R.color.kb_text), LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
        if (action != null) {
            val button = button(action, tap)
            button.background = shape(R.color.kb_surface, R.color.kb_surface)
            button.setTextColor(colour(R.color.kb_link))
            row.addView(button, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT))
        }
        top.addView(row, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
    }

    fun title(text: String) {
        val view = text(text, 24f, bold = true)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) view.isAccessibilityHeading = true
    }

    fun heading(text: String) {
        val view = text(text, 16f, bold = true, colour = R.color.kb_text_muted)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) view.isAccessibilityHeading = true
    }

    fun body(text: String) = text(text, 18f)

    fun muted(text: String) = text(text, 16f, colour = R.color.kb_text_muted)

    /** A warning in words, beside its shape. */
    fun warning(sign: Sign, sentence: String) {
        val row = LinearLayout(activity)
        row.orientation = LinearLayout.HORIZONTAL
        val icon = icon(sign, 24)
        row.addView(icon, LinearLayout.LayoutParams(dp(24), dp(24)).apply { marginEnd = dp(12) })
        row.addView(label(sentence, 18f, false, R.color.kb_text), LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
        content.addView(row, spaced())
    }

    /** A state: its shape, then one sentence. */
    fun state(sign: Sign, sentence: String) {
        content.addView(icon(sign, 48), LinearLayout.LayoutParams(dp(48), dp(48)).apply { topMargin = dp(16) })
        text(sentence, 20f, bold = true)
        spoken = sentence
    }

    /** A large choice with a short line under it. */
    fun choice(title: String, about: String, enabled: Boolean = true, tap: () -> Unit) {
        row(listOf(title to 20f), about, null, false, enabled, tap)
    }

    /** One of several; the chosen one is marked with a shape and a word for screen readers. */
    fun radio(title: String, about: String, selected: Boolean, enabled: Boolean = true, tap: () -> Unit) {
        val mark = if (selected) "●  " else "○  "
        row(listOf(mark + title to 20f), about, null, selected, enabled, tap, said = title)
    }

    /** A thing in a list: its name, a line about it, and a shape when it needs a look. */
    fun item(title: String, about: String, sign: Sign? = null, tap: (() -> Unit)? = null) {
        row(listOf(title to 18f), about, sign, false, tap != null, tap ?: {})
    }

    /** A label and its value, as on the Home screen. */
    fun fact(label: String, value: String, tap: (() -> Unit)? = null) {
        val row = column()
        row.setPadding(0, dp(10), 0, dp(10))
        row.minimumHeight = dp(56)
        row.addView(this.label(label, 16f, false, R.color.kb_text_muted))
        row.addView(this.label(value, 18f, false, R.color.kb_text))
        if (tap != null) {
            row.background = RippleDrawable(ColorStateList.valueOf(colour(R.color.kb_hairline)), null, rippleMask())
            row.isClickable = true
            row.isFocusable = true
            row.setOnClickListener { tap() }
        }
        content.addView(row, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        line()
    }

    private fun row(
        titles: List<Pair<String, Float>>,
        about: String,
        sign: Sign?,
        selected: Boolean,
        enabled: Boolean,
        tap: () -> Unit,
        said: String? = null,
    ) {
        val row = LinearLayout(activity)
        row.orientation = LinearLayout.HORIZONTAL
        row.setPadding(dp(16), dp(12), dp(16), dp(12))
        row.background = shape(R.color.kb_surface, if (selected) R.color.kb_primary_border else R.color.kb_line)
        row.minimumHeight = dp(56)
        row.gravity = Gravity.CENTER_VERTICAL
        if (sign != null) {
            row.addView(icon(sign, 24), LinearLayout.LayoutParams(dp(24), dp(24)).apply { marginEnd = dp(12) })
        }
        val words = column()
        for ((title, sp) in titles) {
            val view = label(title, sp, true, R.color.kb_text)
            // Without the mark, which a screen reader would read as "black circle".
            view.contentDescription = said
            words.addView(view)
        }
        if (about.isNotEmpty()) words.addView(label(about, 16f, false, R.color.kb_text_muted))
        row.addView(words, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
        row.isClickable = enabled
        row.isFocusable = enabled
        row.isSelected = selected
        // A screen reader says "disabled", not only that it looks faint.
        row.isEnabled = enabled
        row.alpha = if (enabled) 1f else 0.5f
        if (enabled) row.setOnClickListener { tap() }
        content.addView(row, spaced())
    }

    /** A link in the words. */
    fun link(text: String, tap: () -> Unit) {
        val button = button(text, tap)
        button.background = shape(R.color.kb_bg, R.color.kb_bg)
        button.setTextColor(colour(R.color.kb_link))
        content.addView(button, spaced())
    }

    /** A quiet button among the words. */
    fun secondary(text: String, enabled: Boolean = true, tap: () -> Unit): Button {
        val button = button(text, tap)
        button.background = shape(R.color.kb_surface, R.color.kb_line)
        button.setTextColor(colour(R.color.kb_text))
        button.isEnabled = enabled
        button.alpha = if (enabled) 1f else 0.5f
        content.addView(button, spaced())
        return button
    }

    /** Two buttons side by side and equal, with no default: a choice that must be made. */
    fun pair(first: String, onFirst: () -> Unit, second: String, onSecond: () -> Unit) {
        val row = LinearLayout(activity)
        row.orientation = LinearLayout.HORIZONTAL
        for ((text, tap) in listOf(first to onFirst, second to onSecond)) {
            val button = button(text, tap)
            button.background = shape(R.color.kb_surface, R.color.kb_line)
            button.setTextColor(colour(R.color.kb_text))
            row.addView(button, LinearLayout.LayoutParams(0, MATCH_PARENT, 1f).apply { marginStart = dp(4); marginEnd = dp(4) })
        }
        bottom.addView(row, spaced())
    }

    fun main(text: String, enabled: Boolean = true, tap: () -> Unit): Button {
        val button = button(text, tap)
        button.background = shape(R.color.kb_primary, R.color.kb_primary_border)
        button.setTextColor(colour(R.color.kb_on_primary))
        enable(button, enabled)
        bottom.addView(button, spaced())
        return button
    }

    fun enable(button: Button, on: Boolean) {
        button.isEnabled = on
        button.alpha = if (on) 1f else 0.5f
    }

    fun quiet(text: String, tap: () -> Unit): Button {
        val button = button(text, tap)
        button.background = shape(R.color.kb_bg, R.color.kb_bg)
        button.setTextColor(colour(R.color.kb_link))
        bottom.addView(button, spaced())
        return button
    }

    /**
     * A field with its name above it. [typed] holds what is in it, so a redraw keeps it.
     * [secret] stops the keyboard learning or suggesting the words.
     */
    fun field(
        name: String,
        typed: Typed,
        lines: Int = 1,
        most: Int = 0,
        secret: Boolean = false,
        next: Boolean = false,
        changed: (String) -> Unit = {},
    ): EditText {
        val field = EditText(activity)
        // Tied to its label, so a screen reader reads the name and then what was typed. A
        // description on the field itself would be read instead of the typing (G-684).
        field.id = View.generateViewId()
        if (name.isNotEmpty()) {
            val title = label(name, 16f, false, R.color.kb_text_muted)
            title.labelFor = field.id
            content.addView(title, spaced())
        }
        field.textSize = 18f
        field.setTextColor(colour(R.color.kb_text))
        field.background = fieldShape()
        field.setPadding(dp(16), dp(12), dp(16), dp(12))
        field.minHeight = dp(56)
        var type = InputType.TYPE_CLASS_TEXT
        if (secret) type = type or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
        if (lines > 1) {
            type = type or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
            field.gravity = Gravity.TOP or Gravity.START
        }
        field.inputType = type
        if (lines > 1) {
            field.minLines = lines
        } else {
            field.setSingleLine()
            field.imeOptions = (if (next) EditorInfo.IME_ACTION_NEXT else EditorInfo.IME_ACTION_DONE) or
                EditorInfo.IME_FLAG_NO_EXTRACT_UI
        }
        // What is typed here is a person's records, names or words: no autofill service sees
        // it and the keyboard is asked not to learn it (G-682).
        field.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        field.imeOptions = field.imeOptions or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
        if (most > 0) field.filters = arrayOf(InputFilter.LengthFilter(most))
        field.setText(typed.text)
        field.setSelection(field.text.length.coerceAtMost(if (typed.cursor < 0) field.text.length else typed.cursor))
        if (typed.focused) focus = field to typed
        field.setOnFocusChangeListener { _, has -> typed.focused = has }
        field.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}

            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}

            override fun afterTextChanged(s: Editable?) {
                typed.text = s?.toString().orEmpty()
                typed.cursor = field.selectionStart
                changed(typed.text)
            }
        })
        content.addView(field, spaced())
        return field
    }

    fun slot(): Slot {
        val box = column()
        content.addView(box, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        return Slot(this, box)
    }

    /** Words to tap, wrapped in a row. */
    fun chips(words: List<String>, tap: (String) -> Unit) {
        val row = LinearLayout(activity)
        row.orientation = LinearLayout.HORIZONTAL
        for (word in words) {
            val button = button(word) { tap(word) }
            button.background = shape(R.color.kb_surface, R.color.kb_line)
            button.setTextColor(colour(R.color.kb_text))
            button.minimumWidth = dp(56)
            button.minWidth = dp(56)
            button.maxLines = 1
            row.addView(button, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f).apply { marginEnd = dp(6) })
        }
        content.addView(row, spaced())
    }

    fun switch(text: String, on: Boolean, toggle: (Boolean) -> Unit) {
        @Suppress("UseSwitchCompatOrMaterialCode")
        val view = Switch(activity)
        view.text = text
        view.textSize = 18f
        view.setTextColor(colour(R.color.kb_text))
        view.minHeight = dp(56)
        view.isChecked = on
        view.setOnCheckedChangeListener { _, value -> toggle(value) }
        content.addView(view, spaced())
    }

    /** A bar for progress whose end is known, or a moving one when it is not. */
    fun progress(done: Long?, total: Long?) {
        val bar = ProgressBar(activity, null, android.R.attr.progressBarStyleHorizontal)
        bar.progressTintList = ColorStateList.valueOf(colour(R.color.kb_primary))
        bar.indeterminateTintList = ColorStateList.valueOf(colour(R.color.kb_primary))
        if (done != null && total != null && total > 0) {
            bar.max = 1000
            bar.progress = (done.coerceAtMost(total) * 1000 / total).toInt()
        } else {
            bar.isIndeterminate = true
        }
        content.addView(bar, spaced())
    }

    /** Very large digits, such as the check number, in groups. */
    fun number(groups: List<String>, spoken: String) {
        val box = column()
        box.contentDescription = spoken
        box.isFocusable = true
        for (pair in groups.chunked(2)) {
            val view = label(pair.joinToString("  "), 40f, true, R.color.kb_text)
            view.typeface = Typeface.create(Typeface.MONOSPACE, Typeface.BOLD)
            view.gravity = Gravity.CENTER
            view.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            box.addView(view, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        }
        content.addView(box, spaced())
    }

    /** A list of numbered words in large type. */
    fun numbered(words: List<String>, hidden: Boolean) {
        val box = column()
        if (hidden) box.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        words.forEachIndexed { i, word ->
            val view = label("${i + 1}.  $word", 24f, true, R.color.kb_text)
            view.setTextIsSelectable(false)
            box.addView(view, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = dp(6) })
        }
        content.addView(box, spaced())
    }

    /** A picture already read into memory. */
    fun picture(bitmap: Bitmap, describe: String, tap: (() -> Unit)? = null) {
        val view = ImageView(activity)
        view.setImageBitmap(bitmap)
        view.adjustViewBounds = true
        view.scaleType = ImageView.ScaleType.FIT_CENTER
        view.maxHeight = dp(360)
        view.contentDescription = describe
        if (tap != null) view.setOnClickListener { tap() }
        content.addView(view, spaced())
    }

    /**
     * A code to scan, from the engine's rows of `1` and `0`, with the four light squares around
     * it that a camera needs. Always dark on white, whatever the phone's theme.
     */
    fun qr(rows: List<String>, describe: String) {
        if (rows.isEmpty()) return
        val size = rows.size + 8
        val bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        canvas.drawColor(Color.WHITE)
        val dark = Paint().apply { color = Color.BLACK }
        rows.forEachIndexed { y, row ->
            row.forEachIndexed { x, c ->
                if (c == '1') canvas.drawRect((x + 4).toFloat(), (y + 4).toFloat(), (x + 5).toFloat(), (y + 5).toFloat(), dark)
            }
        }
        val view = ImageView(activity)
        view.setImageBitmap(bitmap)
        view.drawable.isFilterBitmap = false
        view.scaleType = ImageView.ScaleType.FIT_CENTER
        view.adjustViewBounds = true
        view.contentDescription = describe
        val side = minOf(activity.resources.displayMetrics.widthPixels - dp(48), dp(360))
        content.addView(view, LinearLayout.LayoutParams(side, side).apply { gravity = Gravity.CENTER_HORIZONTAL; topMargin = dp(12) })
    }

    /** Text that can be read but not copied, such as a keeper's line. */
    fun code(text: String) {
        val view = label(text, 16f, false, R.color.kb_text)
        view.typeface = Typeface.MONOSPACE
        view.setTextIsSelectable(false)
        content.addView(view, spaced())
    }

    /**
     * Where a screen reader is, so that drawing the screen again does not throw it back to the
     * top: the path to the view and what it reads.
     */
    fun readerAt(): Pair<List<Int>, String>? {
        fun find(view: View, path: List<Int>): Pair<List<Int>, String>? {
            if (view.isAccessibilityFocused) return path to reads(view)
            if (view !is ViewGroup) return null
            for (i in 0 until view.childCount) find(view.getChildAt(i), path + i)?.let { return it }
            return null
        }
        return root?.let { find(it, emptyList()) }
    }

    /** Put the screen reader back on the same thing, or on the same place. */
    fun putReaderAt(where: Pair<List<Int>, String>) {
        val (path, said) = where
        val top = root ?: return
        var there: View? = top
        for (i in path) there = (there as? ViewGroup)?.getChildAt(i)
        fun search(view: View): View? {
            if (said.isNotEmpty() && reads(view) == said) return view
            if (view !is ViewGroup) return null
            for (i in 0 until view.childCount) search(view.getChildAt(i))?.let { return it }
            return null
        }
        val target = there?.takeIf { reads(it) == said } ?: search(top) ?: there ?: return
        target.post { target.performAccessibilityAction(AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS, null) }
    }

    private fun reads(view: View): String =
        (view.contentDescription ?: (view as? TextView)?.text)?.toString().orEmpty()

    /** Read [sentence] aloud once, when the state of the screen changed. */
    fun announce(sentence: String) {
        val top = root ?: return
        top.post {
            @Suppress("DEPRECATION")
            top.announceForAccessibility(sentence)
        }
    }

    fun tabs(all: List<Tab>) {
        tabs = all
    }

    fun show() {
        val root = column()
        root.setBackgroundColor(colour(R.color.kb_bg))
        content.setPadding(dp(24), dp(16), dp(24), dp(12))
        bottom.setPadding(dp(24), 0, dp(24), dp(12))
        root.addView(top, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        val scroll = ScrollView(activity)
        scroll.addView(content)
        this.scroll = scroll
        root.addView(scroll, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
        root.addView(bottom, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        if (tabs.isNotEmpty()) root.addView(tabBar(), LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        // Android 15 draws under the system bars; keep words clear of them.
        root.setOnApplyWindowInsetsListener { view, insets ->
            applyInsets(view, insets)
            insets
        }
        activity.setContentView(root)
        this.root = root
        root.requestApplyInsets()
        focus?.let { (field, _) ->
            field.requestFocus()
            field.post { activity.getSystemService(InputMethodManager::class.java).showSoftInput(field, 0) }
        }
    }

    private fun tabBar(): View {
        val bar = LinearLayout(activity)
        bar.orientation = LinearLayout.HORIZONTAL
        bar.setBackgroundColor(colour(R.color.kb_surface))
        for (tab in tabs) {
            val item = column()
            item.gravity = Gravity.CENTER
            item.setPadding(0, dp(8), 0, dp(8))
            item.minimumHeight = dp(64)
            val colour = if (tab.selected) R.color.kb_link else R.color.kb_text_muted
            val icon = ImageView(activity)
            icon.setImageResource(tab.icon)
            icon.imageTintList = ColorStateList.valueOf(colour(colour))
            icon.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            item.addView(icon, LinearLayout.LayoutParams(dp(24), dp(24)).apply { gravity = Gravity.CENTER_HORIZONTAL })
            val words = label(tab.label, 13f, tab.selected, colour)
            words.gravity = Gravity.CENTER
            words.maxLines = 2
            item.addView(words, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
            item.isSelected = tab.selected
            item.isClickable = true
            item.isFocusable = true
            item.background = RippleDrawable(ColorStateList.valueOf(colour(R.color.kb_hairline)), null, rippleMask())
            item.setOnClickListener { tab.tap() }
            bar.addView(item, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
        }
        return bar
    }

    @Suppress("DEPRECATION")
    private fun applyInsets(view: View, insets: WindowInsets) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.ime())
            view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
        } else {
            view.setPadding(
                insets.systemWindowInsetLeft,
                insets.systemWindowInsetTop,
                insets.systemWindowInsetRight,
                insets.systemWindowInsetBottom,
            )
        }
    }

    private fun icon(sign: Sign, side: Int): ImageView {
        val icon = ImageView(activity)
        icon.setImageResource(sign.icon)
        icon.imageTintList = ColorStateList.valueOf(colour(sign.colour))
        icon.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        return icon
    }

    private fun line() {
        val line = View(activity)
        line.setBackgroundColor(colour(R.color.kb_hairline))
        content.addView(line, LinearLayout.LayoutParams(MATCH_PARENT, dp(1)))
    }

    private fun text(text: String, sp: Float, bold: Boolean = false, colour: Int = R.color.kb_text): TextView {
        val view = label(text, sp, bold, colour)
        content.addView(view, spaced())
        return view
    }

    private fun label(text: String, sp: Float, bold: Boolean, colour: Int): TextView {
        val view = TextView(activity)
        view.text = text
        view.textSize = sp
        view.setTextColor(colour(colour))
        if (bold) view.setTypeface(view.typeface, Typeface.BOLD)
        return view
    }

    private fun button(text: String, tap: () -> Unit): Button {
        val button = Button(activity)
        button.text = text
        button.isAllCaps = false
        button.textSize = 18f
        button.minHeight = dp(56)
        button.minimumHeight = dp(56)
        button.gravity = Gravity.CENTER
        button.stateListAnimator = null
        button.setPadding(dp(16), dp(8), dp(16), dp(8))
        button.setOnClickListener { tap() }
        return button
    }

    private fun shape(fill: Int, stroke: Int): RippleDrawable {
        val box = GradientDrawable()
        box.setColor(colour(fill))
        box.setStroke(dp(2), colour(stroke))
        box.cornerRadius = dp(12).toFloat()
        return RippleDrawable(ColorStateList.valueOf(colour(R.color.kb_hairline)), box, null)
    }

    /** A place to type: no ripple, which would turn it grey while it has the cursor. */
    private fun fieldShape() = StateListDrawable().apply {
        fun box(line: Int) = GradientDrawable().apply {
            setColor(colour(R.color.kb_surface))
            setStroke(dp(2), colour(line))
            cornerRadius = dp(12).toFloat()
        }
        addState(intArrayOf(android.R.attr.state_focused), box(R.color.kb_focus))
        addState(intArrayOf(), box(R.color.kb_line))
    }

    /** The mask of a ripple on something with no box of its own. */
    private fun rippleMask() = GradientDrawable().apply { setColor(Color.WHITE) }

    private fun column(): LinearLayout = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }

    private fun spaced(): ViewGroup.MarginLayoutParams =
        LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = dp(12) }

    private fun colour(id: Int) = activity.getColor(id)

    private fun dp(n: Int) = (n * activity.resources.displayMetrics.density).toInt()
}
