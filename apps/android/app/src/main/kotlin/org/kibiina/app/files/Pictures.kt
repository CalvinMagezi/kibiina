package org.kibiina.app.files

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.media.ExifInterface
import android.net.Uri
import org.kibiina.app.logic.MAX_THUMB_BYTES
import org.kibiina.app.logic.THUMB_SIDE
import org.kibiina.app.logic.sampleSize
import org.kibiina.app.logic.shrunk
import java.io.File
import java.io.IOException

private const val QUALITY = 80

/** Where a camera writes the one photo being taken. */
fun captureFile(context: Context): File = File(File(context.cacheDir, "capture").apply { mkdirs() }, "capture.jpg")

/** A picture read small enough for the screen, or null when it cannot be read. */
fun thumbnail(path: String, side: Int): Bitmap? = try {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(path, bounds)
    if (bounds.outWidth <= 0) {
        null
    } else {
        val options = BitmapFactory.Options().apply { inSampleSize = sampleSize(bounds.outWidth, bounds.outHeight, side) }
        BitmapFactory.decodeFile(path, options)
    }
} catch (_: OutOfMemoryError) {
    null
}

/**
 * A copy for a record: the longest side 1600 pixels, turned upright, written afresh so that
 * where it was taken goes no further. The original is not touched. Off the main thread.
 */
fun shrinkPicture(context: Context, from: Uri): File {
    val bytes = (context.contentResolver.openInputStream(from) ?: throw IOException("nothing there")).use { it.readBytes() }
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    if (bounds.outWidth <= 0) throw IOException("not a picture")
    val options = BitmapFactory.Options().apply { inSampleSize = sampleSize(bounds.outWidth, bounds.outHeight) }
    var bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) ?: throw IOException("not a picture")
    val degrees = when (
        ExifInterface(bytes.inputStream()).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)
    ) {
        ExifInterface.ORIENTATION_ROTATE_90 -> 90f
        ExifInterface.ORIENTATION_ROTATE_180 -> 180f
        ExifInterface.ORIENTATION_ROTATE_270 -> 270f
        else -> 0f
    }
    if (degrees != 0f) {
        bitmap = Bitmap.createBitmap(bitmap, 0, 0, bitmap.width, bitmap.height, Matrix().apply { postRotate(degrees) }, true)
    }
    val (w, h) = shrunk(bitmap.width, bitmap.height)
    if (w != bitmap.width) bitmap = Bitmap.createScaledBitmap(bitmap, w, h, true)
    val out = File(context.filesDir, "pictures").apply { mkdirs() }
    val to = File(out, "p-${System.currentTimeMillis()}.jpg")
    to.outputStream().use { bitmap.compress(Bitmap.CompressFormat.JPEG, QUALITY, it) }
    return to
}

/**
 * A tiny copy of a picture, which travels inside the record so that a list shows at once on a
 * slow line. Small enough whatever is in it. Off the main thread.
 */
fun tinyCopy(picture: File): File {
    val whole = thumbnail(picture.path, THUMB_SIDE) ?: throw IOException("not a picture")
    val (w, h) = shrunk(whole.width, whole.height, THUMB_SIDE)
    val small = if (w != whole.width) Bitmap.createScaledBitmap(whole, w, h, true) else whole
    val to = File(picture.parentFile, "tiny-" + picture.name)
    var quality = 70
    do {
        to.outputStream().use { small.compress(Bitmap.CompressFormat.JPEG, quality, it) }
        quality -= 20
    } while (to.length() > MAX_THUMB_BYTES && quality > 0)
    return to
}
