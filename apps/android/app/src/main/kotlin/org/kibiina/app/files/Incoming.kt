package org.kibiina.app.files

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import org.kibiina.app.freeBytes
import org.kibiina.app.logic.looksLikeApp
import java.io.File
import java.io.IOException

/** The engine reads no `.circle` file larger than this (`api/transfer.rs`). */
private const val MOST = 512L shl 20

/** Room left free on the phone whatever a file holds. */
private const val SPARE = 50_000_000L

class TooBig : IOException()

/**
 * The file another app handed over, if the intent carries one. Only `content:` links are taken:
 * a `file:` link could name one of the app's own private files.
 */
fun incomingFile(intent: Intent): Uri? {
    val uri = when (intent.action) {
        Intent.ACTION_VIEW -> intent.data
        Intent.ACTION_SEND -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
        } else {
            @Suppress("DEPRECATION")
            intent.getParcelableExtra(Intent.EXTRA_STREAM)
        }
        else -> null
    }
    return uri?.takeIf { it.scheme == ContentResolver.SCHEME_CONTENT }
}

/** The name the other app gave the file, when it says. */
fun incomingName(context: Context, from: Uri): String? = runCatching {
    context.contentResolver.query(from, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
        if (it.moveToFirst()) it.getString(0) else null
    }
}.getOrNull()

/** Copy it into the app's cache, so the engine can read it by path. Off the main thread. */
fun copyIncoming(context: Context, from: Uri, name: String = "in.circle"): File {
    val folder = File(context.cacheDir, "incoming")
    folder.mkdirs()
    val to = File(folder, name)
    val room = minOf(MOST, freeBytes(folder) - SPARE)
    var copied = 0L
    try {
        (context.contentResolver.openInputStream(from) ?: throw IOException("nothing there")).use { input ->
            to.outputStream().use { output ->
                val buffer = ByteArray(64 * 1024)
                while (true) {
                    val n = input.read(buffer)
                    if (n < 0) break
                    copied += n
                    if (copied > room) throw TooBig()
                    output.write(buffer, 0, n)
                }
            }
        }
    } catch (e: Exception) {
        to.delete()
        throw e as? IOException ?: IOException(e)
    }
    return to
}

/** Is it an app rather than records? The two are handed over the same way. */
fun holdsApp(file: File): Boolean = runCatching {
    file.inputStream().use { input ->
        val start = ByteArray(64)
        val n = input.read(start)
        n > 0 && looksLikeApp(start.copyOf(n))
    }
}.getOrDefault(false)

/**
 * A saved file to get records back from, copied where the engine can rewrite it (ADR-0065).
 * Kept outside the cache: it may be the newest copy until it is written back.
 */
fun keepCarried(context: Context, from: Uri): File {
    val folder = File(context.noBackupFilesDir, "carried")
    folder.mkdirs()
    val copy = copyIncoming(context, from)
    val to = File(folder, "restore.circle")
    copy.copyTo(to, overwrite = true)
    copy.delete()
    return to
}

/** Write what the engine made of [file] back over the file it came from. */
fun returnCarried(context: Context, file: File, to: Uri) {
    (context.contentResolver.openOutputStream(to, "wt") ?: throw IOException("cannot write there")).use { out ->
        file.inputStream().use { it.copyTo(out) }
    }
    file.delete()
}
