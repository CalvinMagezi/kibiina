package org.kibiina.app.files

import android.app.Activity
import android.content.ClipData
import android.content.Intent
import android.net.Uri
import org.kibiina.app.ui.Nav
import java.io.File
import java.io.IOException
import kotlin.concurrent.thread

/** A code is at most a few thousand characters; anything much larger is not one. */
private const val MOST_TEXT = 64 * 1024

/** Pick a file and read it as text, off the main thread. Null when it cannot be read. */
fun readText(nav: Nav, done: (String?) -> Unit) {
    val pick = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
    nav.pick(pick) { result, data ->
        val uri = data?.data
        if (result != Activity.RESULT_OK || uri == null) return@pick
        thread {
            val text = runCatching { readCapped(nav, uri) }.getOrNull()
            nav.activity?.runOnUiThread { done(text) }
        }
    }
}

private fun readCapped(nav: Nav, uri: Uri): String {
    val input = nav.app.contentResolver.openInputStream(uri) ?: throw IOException("nothing there")
    input.use {
        val buffer = ByteArray(MOST_TEXT + 1)
        var n = 0
        while (n < buffer.size) {
            val got = it.read(buffer, n, buffer.size - n)
            if (got < 0) break
            n += got
        }
        if (n > MOST_TEXT) throw TooBig()
        return String(buffer, 0, n, Charsets.UTF_8)
    }
}

/** Hand a text file to the app the person picks. It stays in the cache only. */
fun shareText(nav: Nav, name: String, text: String, title: String) {
    val folder = shareFolder(nav.app)
    folder.mkdirs()
    val file = File(folder, name)
    try {
        file.writeText(text)
    } catch (_: IOException) {
        nav.said = nav.words.error("disk.full")
        nav.render()
        return
    }
    shareFile(nav, file, "text/plain", title)
}

/** The system's share sheet for one of our own files in the share folder. */
fun shareFile(nav: Nav, file: File, type: String, title: String) {
    val uri: Uri = shareUri(nav.app, file)
    val send = Intent(Intent.ACTION_SEND)
        .setType(type)
        .putExtra(Intent.EXTRA_STREAM, uri)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    send.clipData = ClipData.newRawUri(file.name, uri)
    nav.leave(Intent.createChooser(send, title))
}
