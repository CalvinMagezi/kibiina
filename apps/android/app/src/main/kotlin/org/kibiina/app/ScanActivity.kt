package org.kibiina.app

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.RectF
import android.graphics.SurfaceTexture
import android.graphics.drawable.GradientDrawable
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.ImageReader
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.provider.Settings
import android.util.Size
import android.view.Gravity
import android.view.Surface
import android.view.TextureView
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import org.kibiina.app.logic.QrRead
import org.kibiina.app.logic.ScanKind
import org.kibiina.app.logic.ScanWatch
import org.kibiina.app.logic.Words
import org.kibiina.app.logic.light

private const val ASK_CAMERA = 1

/** What to scan for, a [ScanKind] by name. */
const val EXTRA_SCAN_KIND = "kind"

/** The text that was read, in the result. */
const val EXTRA_SCANNED = "text"

/**
 * The camera, a square to aim with, and nothing else (`apps/design/screens/02-adding.md`, scan).
 * It answers with the text of the first code of the wanted kind. No picture is kept, and going
 * back ("Cannot scan?") returns to the screen that takes a pasted code or a file.
 */
class ScanActivity : Activity() {
    private lateinit var words: Words
    private lateinit var watch: ScanWatch
    private lateinit var preview: TextureView
    private lateinit var frame: FrameLayout
    private lateinit var say: TextView
    private lateinit var torchButton: Button
    private lateinit var settingsButton: Button
    private lateinit var guide: View
    private val read = QrRead()

    private var thread: HandlerThread? = null
    private var camera: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var request: CaptureRequest.Builder? = null
    private var images: ImageReader? = null
    private var grey = ByteArray(0)
    private var torch = false
    private var asked = false
    private var resumed = false

    @Volatile private var done = false

    /** Frames looked at since the camera opened, so that a test can tell that it works. */
    @Volatile var frames = 0
        private set

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_SECURE or WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        words = KibiinaApp.of(this).words()
        val kind = ScanKind.entries.firstOrNull { it.name == intent.getStringExtra(EXTRA_SCAN_KIND) } ?: ScanKind.PAIR
        watch = ScanWatch(kind)
        asked = savedInstanceState?.getBoolean("asked") == true
        setContentView(build())
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean("asked", asked)
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        when {
            allowed() -> {
                settingsButton.visibility = View.GONE
                guide.visibility = View.VISIBLE
                say.text = words["screen.scan.hint"]
                if (preview.isAvailable) start()
            }
            !asked -> {
                asked = true
                requestPermissions(arrayOf(Manifest.permission.CAMERA), ASK_CAMERA)
            }
            else -> refused()
        }
    }

    override fun onPause() {
        resumed = false
        stop()
        super.onPause()
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, results: IntArray) {
        // A yes is picked up by onResume, which follows.
        if (!allowed()) refused()
    }

    private fun allowed() = checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

    private fun refused() {
        say.text = words["screen.permission.camera"]
        guide.visibility = View.GONE
        torchButton.visibility = View.GONE
        settingsButton.visibility = View.VISIBLE
    }

    // ---- the screen ----

    private fun build(): View {
        val root = FrameLayout(this)
        root.setBackgroundColor(Color.BLACK)
        frame = FrameLayout(this)
        preview = TextureView(this)
        preview.surfaceTextureListener = object : TextureView.SurfaceTextureListener {
            override fun onSurfaceTextureAvailable(surface: SurfaceTexture, width: Int, height: Int) {
                if (resumed && allowed()) start()
            }

            override fun onSurfaceTextureSizeChanged(surface: SurfaceTexture, width: Int, height: Int) {}

            override fun onSurfaceTextureDestroyed(surface: SurfaceTexture): Boolean = true

            override fun onSurfaceTextureUpdated(surface: SurfaceTexture) {}
        }
        frame.addView(preview, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT, Gravity.CENTER))
        root.addView(frame, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))

        guide = View(this)
        guide.background = GradientDrawable().apply {
            setStroke(dp(3), Color.WHITE)
            cornerRadius = dp(12).toFloat()
        }
        guide.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        val side = minOf(resources.displayMetrics.widthPixels - dp(48), dp(360))
        root.addView(guide, FrameLayout.LayoutParams(side, side, Gravity.CENTER))

        val top = panel()
        top.addView(text(words["screen.scan.title"], 24f))
        say = text(words["screen.scan.hint"], 18f)
        say.accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        top.addView(say)
        root.addView(top, FrameLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT, Gravity.TOP))

        val bottom = panel()
        torchButton = button(words["screen.scan.torch"]) { toggleTorch() }
        torchButton.visibility = View.GONE
        bottom.addView(torchButton)
        settingsButton = button(words["screen.permission.open_settings"]) {
            startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
        }
        settingsButton.visibility = View.GONE
        bottom.addView(settingsButton)
        bottom.addView(button(words["screen.scan.cannot"]) { finish() })
        root.addView(bottom, FrameLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT, Gravity.BOTTOM))

        // Android 15 draws under the system bars; keep words clear of them.
        root.setOnApplyWindowInsetsListener { _, insets ->
            @Suppress("DEPRECATION")
            run {
                top.setPadding(dp(24), dp(16) + insets.systemWindowInsetTop, dp(24), dp(16))
                bottom.setPadding(dp(24), dp(12), dp(24), dp(16) + insets.systemWindowInsetBottom)
            }
            insets
        }
        return root
    }

    private fun panel(): LinearLayout {
        val box = LinearLayout(this)
        box.orientation = LinearLayout.VERTICAL
        // Dark enough for white words over any picture.
        box.setBackgroundColor(Color.argb(190, 0, 0, 0))
        box.setPadding(dp(24), dp(16), dp(24), dp(16))
        return box
    }

    private fun text(value: String, sp: Float): TextView {
        val view = TextView(this)
        view.text = value
        view.textSize = sp
        view.setTextColor(Color.WHITE)
        return view
    }

    private fun button(value: String, tap: () -> Unit): Button {
        val button = Button(this)
        button.text = value
        button.isAllCaps = false
        button.textSize = 18f
        button.minHeight = dp(56)
        button.minimumHeight = dp(56)
        button.setTextColor(Color.WHITE)
        button.background = GradientDrawable().apply {
            setStroke(dp(2), Color.WHITE)
            cornerRadius = dp(12).toFloat()
        }
        button.stateListAnimator = null
        button.layoutParams = LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = dp(8) }
        button.setOnClickListener { tap() }
        return button
    }

    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()

    // ---- the camera ----

    /** Open the back camera, to the preview and to a reader of grey levels. */
    @SuppressLint("MissingPermission") // Every caller has checked [allowed].
    private fun start() {
        if (thread != null) return
        val manager = getSystemService(Context.CAMERA_SERVICE) as CameraManager
        val own = HandlerThread("scan").apply { start() }
        thread = own
        val handler = Handler(own.looper)
        try {
            val id = manager.cameraIdList.firstOrNull {
                manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) ==
                    CameraCharacteristics.LENS_FACING_BACK
            } ?: manager.cameraIdList.first()
            val facts = manager.getCameraCharacteristics(id)
            val size = frameSize(facts)
            fit(size, facts.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 90)
            val reader = ImageReader.newInstance(size.width, size.height, ImageFormat.YUV_420_888, 2)
            reader.setOnImageAvailableListener(::look, handler)
            images = reader
            torchButton.visibility =
                if (facts.get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true) View.VISIBLE else View.GONE
            manager.openCamera(
                id,
                object : CameraDevice.StateCallback() {
                    override fun onOpened(device: CameraDevice) {
                        runOnUiThread { opened(device, size, own, handler) }
                    }

                    override fun onDisconnected(device: CameraDevice) = broken(device)

                    override fun onError(device: CameraDevice, error: Int) = broken(device)
                },
                handler,
            )
        } catch (e: Exception) {
            // No camera, one that another app holds, or one that a policy turned off.
            failed(e)
        }
    }

    @Suppress("DEPRECATION") // The replacement needs API 28; we run on 26.
    private fun opened(device: CameraDevice, size: Size, own: HandlerThread, handler: Handler) {
        // Left the screen while the camera was opening.
        val texture = preview.surfaceTexture
        val reader = images
        if (thread !== own || texture == null || reader == null) {
            device.close()
            return
        }
        camera = device
        try {
            texture.setDefaultBufferSize(size.width, size.height)
            val surface = Surface(texture)
            val builder = device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW)
            builder.addTarget(surface)
            builder.addTarget(reader.surface)
            builder.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
            request = builder
            device.createCaptureSession(
                listOf(surface, reader.surface),
                object : CameraCaptureSession.StateCallback() {
                    override fun onConfigured(made: CameraCaptureSession) {
                        runOnUiThread {
                            if (camera === device) {
                                session = made
                                repeat(handler)
                            }
                        }
                    }

                    override fun onConfigureFailed(made: CameraCaptureSession) {
                        runOnUiThread { failed(null) }
                    }
                },
                handler,
            )
        } catch (e: Exception) {
            failed(e)
        }
    }

    private fun repeat(handler: Handler) {
        val builder = request ?: return
        builder.set(CaptureRequest.FLASH_MODE, if (torch) CaptureRequest.FLASH_MODE_TORCH else CaptureRequest.FLASH_MODE_OFF)
        try {
            session?.setRepeatingRequest(builder.build(), null, handler)
        } catch (e: Exception) {
            failed(e)
        }
    }

    private fun toggleTorch() {
        val own = thread ?: return
        torch = !torch
        torchButton.isSelected = torch
        repeat(Handler(own.looper))
    }

    private fun broken(device: CameraDevice) {
        device.close()
        // Not for a camera we have already let go of.
        runOnUiThread { if (camera == null || camera === device) failed(null) }
    }

    /** The camera cannot be used now. The person still has "Cannot scan?". */
    private fun failed(why: Exception?) {
        android.util.Log.w(KibiinaApp.TAG, "camera: ${why?.javaClass?.simpleName ?: "closed"}")
        stop()
        say.text = words["screen.scan.no_camera"]
        guide.visibility = View.GONE
        torchButton.visibility = View.GONE
    }

    private fun stop() {
        val own = thread ?: return
        thread = null
        session = null
        request = null
        camera?.close()
        camera = null
        // The reader is closed on its own thread, after any frame it is busy with.
        val reader = images
        images = null
        Handler(own.looper).post { reader?.close() }
        own.quitSafely()
        torch = false
    }

    /** On the camera's thread. Frames that arrive while one is read are dropped. */
    private fun look(reader: ImageReader) {
        val image = try {
            reader.acquireLatestImage() ?: return
        } catch (_: IllegalStateException) {
            return
        }
        val width = image.width
        val height = image.height
        val stride = image.planes[0].rowStride
        val length: Int
        try {
            val buffer = image.planes[0].buffer
            length = buffer.remaining()
            if (grey.size < length) grey = ByteArray(length)
            buffer.get(grey, 0, length)
        } finally {
            image.close()
        }
        if (done) return
        val code = read.read(grey, stride, width, height)
        val heard = watch.frame(code, light(grey, stride, width, height), SystemClock.elapsedRealtime())
        if (heard == ScanWatch.Say.FOUND) done = true
        frames++
        runOnUiThread { heard(heard, code) }
    }

    private fun heard(heard: ScanWatch.Say, code: String?) {
        if (isFinishing) return
        if (heard == ScanWatch.Say.FOUND) {
            setResult(RESULT_OK, Intent().putExtra(EXTRA_SCANNED, code))
            finish()
            return
        }
        val line = words[
            when (heard) {
                ScanWatch.Say.DARK -> "screen.scan.dark"
                ScanWatch.Say.WRONG -> "screen.scan.wrong_code"
                else -> "screen.scan.hint"
            },
        ]
        // Set only on a change, or a screen reader says it again with every frame.
        if (thread != null && say.text.toString() != line) say.text = line
    }

    /** A frame near 1280 by 720: enough for the codes we show, and light on a slow phone. */
    private fun frameSize(facts: CameraCharacteristics): Size {
        val all = facts.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
            ?.getOutputSizes(ImageFormat.YUV_420_888).orEmpty()
        val wanted = 1280L * 720
        return all.minByOrNull { kotlin.math.abs(it.width.toLong() * it.height - wanted) } ?: Size(640, 480)
    }

    /** Size the preview so that the picture is not stretched, and turn it on a sideways tablet. */
    private fun fit(size: Size, sensor: Int) {
        val width = frame.width
        val height = frame.height
        if (width == 0 || height == 0) return

        @Suppress("DEPRECATION")
        val turned = windowManager.defaultDisplay.rotation
        val sideways = turned == Surface.ROTATION_90 || turned == Surface.ROTATION_270
        // The picture's shape as it appears on this screen.
        val swaps = (sensor % 180 != 0) != sideways
        val across = if (swaps) size.height else size.width
        val down = if (swaps) size.width else size.height
        val scale = maxOf(width.toFloat() / across, height.toFloat() / down)
        preview.layoutParams =
            FrameLayout.LayoutParams((across * scale).toInt(), (down * scale).toInt(), Gravity.CENTER)
        val view = RectF(0f, 0f, across * scale, down * scale)
        val turn = Matrix()
        if (sideways) {
            val buffer = RectF(0f, 0f, view.height(), view.width())
            buffer.offset(view.centerX() - buffer.centerX(), view.centerY() - buffer.centerY())
            turn.setRectToRect(view, buffer, Matrix.ScaleToFit.FILL)
            turn.postRotate(90f * (turned - 2), view.centerX(), view.centerY())
        } else if (turned == Surface.ROTATION_180) {
            turn.postRotate(180f, view.centerX(), view.centerY())
        }
        preview.setTransform(turn)
    }
}
