package org.kibiina.app.ui

import android.app.Activity
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.os.Build
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowInsets
import android.widget.Button
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.kibiina.app.R

/** The shape that goes with every state, so that colour is never the only sign. */
enum class Sign(val icon: Int, val colour: Int) {
    OK(R.drawable.ic_state_ok, R.color.kb_ok),
    WARN(R.drawable.ic_state_warn, R.color.kb_warn),
    STOP(R.drawable.ic_state_stop, R.color.kb_danger),
    WAIT(R.drawable.ic_state_wait, R.color.kb_text_muted),
}

/**
 * One screen, built from top to bottom: words scroll, the one main button stays at the bottom in
 * thumb reach. Sizes follow `apps/design/tokens.json`; text follows the phone's font size.
 */
class Page(private val activity: Activity) {
    private val content = column()
    private val bottom = column()

    fun title(text: String) {
        val view = text(text, 24f, bold = true)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) view.isAccessibilityHeading = true
    }

    fun body(text: String) = text(text, 18f)

    fun muted(text: String) = text(text, 16f, colour = R.color.kb_text_muted)

    /** A state: its shape, then one sentence. */
    fun state(sign: Sign, sentence: String) {
        val icon = ImageView(activity)
        icon.setImageResource(sign.icon)
        icon.imageTintList = ColorStateList.valueOf(colour(sign.colour))
        icon.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        content.addView(icon, LinearLayout.LayoutParams(dp(48), dp(48)).apply { topMargin = dp(16) })
        text(sentence, 20f, bold = true)
    }

    /** A large choice with a short line under it. */
    fun choice(title: String, about: String, tap: () -> Unit) {
        val row = column()
        row.setPadding(dp(16), dp(12), dp(16), dp(12))
        row.background = shape(R.color.kb_surface, R.color.kb_line)
        row.minimumHeight = dp(56)
        row.isClickable = true
        row.isFocusable = true
        row.setOnClickListener { tap() }
        row.addView(label(title, 20f, true, R.color.kb_text))
        if (about.isNotEmpty()) row.addView(label(about, 16f, false, R.color.kb_text_muted))
        content.addView(row, spaced())
    }

    fun main(text: String, tap: () -> Unit): Button {
        val button = button(text, tap)
        button.background = shape(R.color.kb_primary, R.color.kb_primary_border)
        button.setTextColor(colour(R.color.kb_on_primary))
        bottom.addView(button, spaced())
        return button
    }

    fun quiet(text: String, tap: () -> Unit) {
        val button = button(text, tap)
        button.background = shape(R.color.kb_bg, R.color.kb_bg)
        button.setTextColor(colour(R.color.kb_link))
        bottom.addView(button, spaced())
    }

    fun show() {
        val root = column()
        root.setBackgroundColor(colour(R.color.kb_bg))
        content.setPadding(dp(24), dp(24), dp(24), dp(12))
        bottom.setPadding(dp(24), 0, dp(24), dp(16))
        val scroll = ScrollView(activity)
        scroll.addView(content)
        root.addView(scroll, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
        root.addView(bottom, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        // Android 15 draws under the system bars; keep words clear of them.
        root.setOnApplyWindowInsetsListener { view, insets ->
            applyInsets(view, insets)
            insets
        }
        activity.setContentView(root)
        root.requestApplyInsets()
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

    private fun column(): LinearLayout = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }

    private fun spaced(): ViewGroup.MarginLayoutParams =
        LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = dp(12) }

    private fun colour(id: Int) = activity.getColor(id)

    private fun dp(n: Int) = (n * activity.resources.displayMetrics.density).toInt()
}
