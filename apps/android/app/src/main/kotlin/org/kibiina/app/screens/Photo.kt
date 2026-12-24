package org.kibiina.app.screens

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.provider.MediaStore
import org.json.JSONObject
import org.kibiina.app.engine.Reply
import org.kibiina.app.files.captureFile
import org.kibiina.app.files.captureUri
import org.kibiina.app.files.shrinkPicture
import org.kibiina.app.files.thumbnail
import org.kibiina.app.files.tinyCopy
import org.kibiina.app.logic.Words
import org.kibiina.app.ui.Page
import org.kibiina.app.ui.Screen
import org.kibiina.app.ui.Sign
import org.kibiina.app.ui.Typed
import java.io.File
import kotlin.concurrent.thread

/** A picture for a record. Offered only when the engine can keep one. */
class AddPhotoScreen : Screen() {
    private var file: File? = null
    private var tiny: File? = null
    private var working = false
    private var saving = false
    private var failed: String? = null
    private val caption = Typed()

    override fun closed() {
        file?.delete()
        tiny?.delete()
        captureFile(nav.app).delete()
    }

    override fun render(page: Page) {
        page.back(words["screen.common.back"]) { nav.pop() }
        page.title(words["screen.records.add_photo"])
        failed?.let { page.warning(Sign.STOP, it) }
        val picture = file
        when {
            working -> page.state(Sign.WAIT, words["screen.add_photo.shrinking"])
            picture == null -> {
                // The app declares the camera (to scan), so Android lets it open the camera
                // app only once it has been allowed.
                page.choice(words["screen.add_photo.take"], "") { nav.permission(Manifest.permission.CAMERA) { take() } }
                page.choice(words["screen.add_photo.choose"], "") { choose() }
            }
            else -> {
                thumbnail(picture.path, 800)?.let { page.picture(it, words["screen.add_photo.size", "size" to Words.size(picture.length())]) }
                page.muted(words["screen.add_photo.size", "size" to Words.size(picture.length())])
                page.field(words["screen.add_photo.caption"], caption, lines = 2)
                page.muted(words["screen.add_photo.sends_later"])
                page.main(words["screen.add_note.save"], !saving) { save(picture) }
            }
        }
    }

    private fun take() {
        val into: Uri = captureUri(nav.app)
        val intent = Intent(MediaStore.ACTION_IMAGE_CAPTURE)
            .putExtra(MediaStore.EXTRA_OUTPUT, into)
            .addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
        intent.clipData = android.content.ClipData.newRawUri("photo", into)
        captureFile(nav.app).delete()
        nav.pick(intent) { result, _ -> if (result == Activity.RESULT_OK) shrink(Uri.fromFile(captureFile(nav.app))) }
    }

    private fun choose() {
        val pick = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("image/*")
        nav.pick(pick) { result, data ->
            val uri = data?.data
            if (result == Activity.RESULT_OK && uri != null) shrink(uri)
        }
    }

    private fun shrink(from: Uri) {
        working = true
        failed = null
        nav.render()
        thread {
            val made = runCatching {
                val picture = shrinkPicture(nav.app, from)
                picture to tinyCopy(picture)
            }
            nav.activity?.runOnUiThread {
                working = false
                file = made.getOrNull()?.first
                tiny = made.getOrNull()?.second
                if (file == null) failed = words["screen.add_photo.unreadable"]
                nav.render()
            }
        }
    }

    private fun save(picture: File) {
        if (saving) return
        saving = true
        val text = caption.text.trim().ifEmpty { words["screen.add_photo.untitled"] }
        val params = JSONObject().put("text", text).put("photo_path", picture.path)
        tiny?.let { params.put("thumb_path", it.path) }
        ask("records.add", params) { r ->
            saving = false
            when (r) {
                is Reply.Ok -> {
                    nav.said = words["screen.add_note.saved"]
                    nav.tab(1)
                }
                is Reply.Failed -> failed = say(r.error)
            }
        }
    }
}
