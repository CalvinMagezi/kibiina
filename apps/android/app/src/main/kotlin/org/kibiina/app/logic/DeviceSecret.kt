package org.kibiina.app.logic

import org.kibiina.app.engine.Secret
import java.io.File
import java.io.FileOutputStream
import java.io.IOException

/** What a key store can do: seal bytes with a key that never leaves it, and open them again. */
interface Sealer {
    fun seal(plain: ByteArray): ByteArray

    fun open(blob: ByteArray): ByteArray
}

/** The start of a `device.key` the engine sealed (`kibiina-node/src/keyseal.rs`). */
private const val SEALED_KEY_FILE = "kibiina-sealed-key-1"

/**
 * The secret the engine seals `device.key` with: 32 random bytes, kept on disk sealed by the
 * phone's key store. The one rule that matters: once `device.key` is sealed, a new secret is
 * never made in place of a lost one, and a secret is never handed to the engine before it is
 * safely on disk and reads back. Otherwise a crash could seal the records with a key that is gone.
 */
class DeviceSecret(
    private val blob: File,
    private val deviceKey: File,
    private val sealer: Sealer,
    private val random: (ByteArray) -> Unit,
) {
    fun get(): Secret {
        val sealed = keyFileSealed()
        if (blob.exists()) {
            try {
                return Secret.Key(hex(open()))
            } catch (_: Exception) {
                if (sealed) return Secret.Lost
                // Nothing is sealed with it yet, so it can be made again.
                blob.delete()
            }
        } else if (sealed) {
            return Secret.Lost
        }
        return try {
            val fresh = ByteArray(32).also(random)
            write(sealer.seal(fresh))
            val back = open()
            check(back.contentEquals(fresh)) { "the key store gave back something else" }
            Secret.Key(hex(back))
        } catch (_: Exception) {
            // Some phones have a broken key store. Nothing is sealed, so the engine keeps its
            // secrets in the app's private files, as the command does.
            blob.delete()
            Secret.Unsealed
        }
    }

    private fun keyFileSealed(): Boolean = try {
        deviceKey.isFile && deviceKey.inputStream().use { input ->
            val head = ByteArray(SEALED_KEY_FILE.length)
            var n = 0
            while (n < head.size) {
                val got = input.read(head, n, head.size - n)
                if (got < 0) break
                n += got
            }
            String(head, 0, n, Charsets.US_ASCII) == SEALED_KEY_FILE
        }
    } catch (_: IOException) {
        // Unreadable is treated as sealed: never make a new secret on a guess.
        true
    }

    private fun open(): ByteArray {
        val plain = sealer.open(blob.readBytes())
        check(plain.size == 32) { "wrong length" }
        return plain
    }

    /** Beside, synced, renamed: a stop half way leaves no half a secret. */
    private fun write(bytes: ByteArray) {
        blob.parentFile?.mkdirs()
        val tmp = File(blob.path + ".new")
        FileOutputStream(tmp).use {
            it.write(bytes)
            it.fd.sync()
        }
        if (!tmp.renameTo(blob)) throw IOException("could not keep the secret")
    }

    private fun hex(bytes: ByteArray): String = bytes.joinToString("") { "%02x".format(it.toInt() and 0xff) }
}
