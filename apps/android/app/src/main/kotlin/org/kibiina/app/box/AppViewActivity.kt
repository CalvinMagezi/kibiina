package org.kibiina.app.box

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowInsets
import android.view.WindowManager
import android.webkit.ConsoleMessage
import android.webkit.CookieManager
import android.webkit.GeolocationPermissions
import android.webkit.PermissionRequest
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import android.window.OnBackInvokedDispatcher
import org.kibiina.app.R
import org.kibiina.app.logic.boxOrigin
import org.kibiina.app.logic.mayLoad
import org.kibiina.app.logic.samePage
import java.io.ByteArrayInputStream

private const val URL = "url"
private const val TITLE = "title"
private const val CLOSE = "close"
private const val REOPEN = "reopen"
private const val LOCK = "lock"

/**
 * The box a circle app runs in (ADR-0058): a web view that can reach one address, the engine's
 * server for that app on this phone, and nothing else. No files, camera, place or cookies.
 *
 * It lives in its own process (`:apps`), so that the web view's memory is not part of the process
 * that keeps the records in step, and a page that crashes takes nothing else with it. This
 * process has no engine: everything it needs comes in the intent.
 */
class AppViewActivity : Activity() {
    private var web: WebView? = null
    private var lock = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        lock = intent.getBooleanExtra(LOCK, false)
        val url = intent.getStringExtra(URL)
        val origin = url?.let(::boxOrigin)
        // Made again after the system ended it: the one-time ticket in the address is spent.
        if (savedInstanceState != null || url == null || origin == null) {
            finish()
            return
        }
        // The page shows records: no screenshots, nothing in the app switcher.
        window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)

        val root = LinearLayout(this)
        root.orientation = LinearLayout.VERTICAL
        root.setBackgroundColor(getColor(R.color.kb_bg))
        root.addView(topBar(), LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        val view = try {
            box(origin)
        } catch (_: RuntimeException) {
            // No web view on this phone, or it is being updated.
            root.addView(sentence())
            null
        }
        if (view != null) root.addView(view, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
        root.setOnApplyWindowInsetsListener { v, insets ->
            pad(v, insets)
            insets
        }
        setContentView(root)
        web = view
        view?.loadUrl(url)

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT) { back() }
        }
    }

    private fun topBar(): View {
        val bar = LinearLayout(this)
        bar.orientation = LinearLayout.HORIZONTAL
        bar.gravity = Gravity.CENTER_VERTICAL
        bar.setBackgroundColor(getColor(R.color.kb_surface))
        bar.setPadding(dp(16), dp(4), dp(8), dp(4))
        val title = TextView(this)
        title.text = intent.getStringExtra(TITLE)
        title.textSize = 18f
        title.setTextColor(getColor(R.color.kb_text))
        bar.addView(title, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
        val close = Button(this)
        close.text = intent.getStringExtra(CLOSE)
        close.isAllCaps = false
        close.textSize = 18f
        close.background = null
        close.minHeight = dp(48)
        close.setTextColor(getColor(R.color.kb_link))
        close.setOnClickListener { done() }
        bar.addView(close, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT))
        return bar
    }

    private fun sentence(): TextView {
        val view = TextView(this)
        view.text = intent.getStringExtra(REOPEN)
        view.textSize = 18f
        view.setTextColor(getColor(R.color.kb_text))
        view.setPadding(dp(24), dp(24), dp(24), dp(24))
        return view
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun box(origin: String): WebView {
        val view = WebView(this)
        CookieManager.getInstance().setAcceptCookie(false)
        view.settings.apply {
            javaScriptEnabled = true
            // The page keeps its session key in the tab's own storage.
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            setGeolocationEnabled(false)
            javaScriptCanOpenWindowsAutomatically = false
            setSupportMultipleWindows(false)
            mediaPlaybackRequiresUserGesture = true
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            cacheMode = WebSettings.LOAD_NO_CACHE
            safeBrowsingEnabled = false
            textZoom = (resources.configuration.fontScale * 100).toInt()
        }
        view.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean =
                !samePage(origin, request.url.toString())

            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? =
                if (mayLoad(origin, request.url.toString())) {
                    null
                } else {
                    trace("refused ${request.url.scheme}://${request.url.authority}")
                    refused()
                }

            override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                trace("error ${error.errorCode} ${error.description} at ${request.url.path}")
                if (request.isForMainFrame) gone(view)
            }

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                gone(view)
                return true
            }
        }
        // Questions from the page (alert, confirm) use the system's dialogs. Everything it could
        // ask the phone for is refused.
        view.webChromeClient = object : WebChromeClient() {
            override fun onPermissionRequest(request: PermissionRequest) = request.deny()

            override fun onGeolocationPermissionsShowPrompt(origin: String, callback: GeolocationPermissions.Callback) {
                callback.invoke(origin, false, false)
            }

            // What a page writes to its console may hold records: keep it out of the phone's log.
            override fun onConsoleMessage(message: ConsoleMessage): Boolean {
                trace("console ${message.sourceId().substringAfterLast('/')}:${message.lineNumber()} ${message.message()}")
                return true
            }
        }
        return view
    }

    /** Only in a test build, which holds no one's records: why a page did not draw. */
    private fun trace(what: String) {
        if (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0) Log.w("kibiina-box", what)
    }

    private fun refused() = WebResourceResponse(
        "text/plain",
        "utf-8",
        403,
        "Refused",
        emptyMap(),
        ByteArrayInputStream(ByteArray(0)),
    )

    /** The page cannot go on: take it away and say what to do. */
    private fun gone(view: WebView) {
        val root = view.parent as? LinearLayout ?: return
        val at = root.indexOfChild(view)
        root.removeViewAt(at)
        root.addView(sentence(), at)
        view.destroy()
        if (web === view) web = null
    }

    private fun back() {
        val view = web
        if (view != null && view.canGoBack()) view.goBack() else done()
    }

    /** The person closed it: nothing to lock. */
    private fun done() {
        setResult(RESULT_OK)
        finish()
    }

    @Deprecated("Android 12 and older")
    override fun onBackPressed() = back()

    override fun onStop() {
        super.onStop()
        // With the app lock on, leaving closes the page; the app then asks for the screen lock.
        if (lock && !isChangingConfigurations && !isFinishing) finish()
    }

    override fun onDestroy() {
        web?.destroy()
        web = null
        super.onDestroy()
    }

    private fun pad(view: View, insets: WindowInsets) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.ime())
            view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
        } else {
            @Suppress("DEPRECATION")
            view.setPadding(
                insets.systemWindowInsetLeft,
                insets.systemWindowInsetTop,
                insets.systemWindowInsetRight,
                insets.systemWindowInsetBottom,
            )
        }
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()

    companion object {
        fun intent(
            context: Context,
            url: String,
            title: String,
            close: String,
            reopen: String,
            lock: Boolean,
        ): Intent = Intent(context, AppViewActivity::class.java)
            .putExtra(URL, url)
            .putExtra(TITLE, title)
            .putExtra(CLOSE, close)
            .putExtra(REOPEN, reopen)
            .putExtra(LOCK, lock)
    }
}
