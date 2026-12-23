package org.kibiina.app.logic

/**
 * The path of a folder chosen in the system's folder picker, or null when the app cannot give
 * the engine a path to it. The engine is a program that reads files by path, so only folders on
 * the phone's own storage or an SD card can be kept.
 */
fun folderPath(authority: String, documentId: String, primaryStorage: String): String? {
    if (authority != "com.android.externalstorage.documents") return null
    val volume = documentId.substringBefore(':', "")
    val path = documentId.substringAfter(':', "")
    val root = when {
        volume == "primary" -> primaryStorage
        Regex("[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}").matches(volume) -> "/storage/$volume"
        else -> return null
    }
    val parts = path.split('/').filter { it.isNotEmpty() }
    // The whole card or phone is too much to keep by mistake, and `..` would leave the folder.
    if (parts.isEmpty() || parts.any { it == ".." || it == "." }) return null
    return root + "/" + parts.joinToString("/")
}
