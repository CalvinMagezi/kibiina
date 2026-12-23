package org.kibiina.app.files

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.Settings
import org.kibiina.app.logic.folderPath

/**
 * Keeping a folder: the engine reads files by path, so Android must let the app read them that
 * way. Asked only when a person first keeps a folder, after our own words say why (ADR-0054).
 */
object FolderAccess {
    fun granted(activity: Activity): Boolean = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
        Environment.isExternalStorageManager()
    } else {
        activity.checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED
    }

    fun ask(activity: Activity, requestCode: Int) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val own = Uri.fromParts("package", activity.packageName, null)
            activity.startActivity(Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, own))
        } else {
            activity.requestPermissions(
                arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE, Manifest.permission.WRITE_EXTERNAL_STORAGE),
                requestCode,
            )
        }
    }

    /** The system's folder picker. */
    fun pick(): Intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)

    /** The path of the folder the picker answered with, or null if it cannot be kept. */
    fun path(tree: Uri): String? = folderPath(
        tree.authority.orEmpty(),
        DocumentsContract.getTreeDocumentId(tree),
        @Suppress("DEPRECATION") Environment.getExternalStorageDirectory().path,
    )
}
