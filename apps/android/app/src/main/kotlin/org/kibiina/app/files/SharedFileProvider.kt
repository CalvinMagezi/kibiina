package org.kibiina.app.files

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import java.io.File
import java.io.FileNotFoundException

/** The one folder whose files may be handed to another app, and only `.circle` files in it. */
fun shareFolder(context: Context): File = File(context.cacheDir, "share")

private val SHAREABLE = Regex("[A-Za-z0-9_-]+(-[0-9]{4}-[0-9]{2}-[0-9]{2})?\\.circle")

fun shareUri(context: Context, file: File): Uri =
    Uri.Builder().scheme("content").authority("${context.packageName}.share").appendPath(file.name).build()

/**
 * Gives the app the person picks in the share sheet a read of one saved file, and nothing else.
 * Not exported: only an app that was handed the link, with a grant, can read it.
 */
class SharedFileProvider : ContentProvider() {
    private fun file(uri: Uri): File {
        val name = uri.pathSegments.singleOrNull() ?: throw FileNotFoundException()
        if (!SHAREABLE.matches(name)) throw FileNotFoundException()
        val file = File(shareFolder(context!!), name)
        if (!file.isFile) throw FileNotFoundException()
        return file
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r") throw FileNotFoundException("read only")
        return ParcelFileDescriptor.open(file(uri), ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun query(uri: Uri, projection: Array<out String>?, selection: String?, args: Array<out String>?, order: String?): Cursor {
        val file = file(uri)
        val columns = projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        val cursor = MatrixCursor(columns)
        cursor.addRow(
            columns.map {
                when (it) {
                    OpenableColumns.DISPLAY_NAME -> file.name
                    OpenableColumns.SIZE -> file.length()
                    else -> null
                }
            },
        )
        return cursor
    }

    override fun getType(uri: Uri): String = "application/octet-stream"

    override fun onCreate(): Boolean = true

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null

    override fun delete(uri: Uri, selection: String?, args: Array<out String>?): Int = 0

    override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<out String>?): Int = 0
}
