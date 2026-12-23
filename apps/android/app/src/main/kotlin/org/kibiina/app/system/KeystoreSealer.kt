package org.kibiina.app.system

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import org.kibiina.app.logic.Sealer
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private const val STORE = "AndroidKeyStore"
private const val ALIAS = "kibiina.device"
private const val CIPHER = "AES/GCM/NoPadding"

/**
 * AES-256-GCM with a key that lives in the phone's key store and cannot be copied out. At this
 * size a quantum computer does not help an attacker. No lock screen is asked for: the engine has
 * to run while the phone is in a pocket.
 */
class KeystoreSealer : Sealer {
    override fun seal(plain: ByteArray): ByteArray {
        val cipher = Cipher.getInstance(CIPHER)
        cipher.init(Cipher.ENCRYPT_MODE, existing() ?: make())
        val iv = cipher.iv
        return byteArrayOf(iv.size.toByte()) + iv + cipher.doFinal(plain)
    }

    override fun open(blob: ByteArray): ByteArray {
        val n = blob[0].toInt()
        require(n in 12..16 && blob.size > n + 1) { "not a sealed secret" }
        val cipher = Cipher.getInstance(CIPHER)
        cipher.init(Cipher.DECRYPT_MODE, existing() ?: error("the key is gone"), GCMParameterSpec(128, blob, 1, n))
        return cipher.doFinal(blob, n + 1, blob.size - n - 1)
    }

    private fun existing(): SecretKey? =
        KeyStore.getInstance(STORE).apply { load(null) }.getKey(ALIAS, null) as SecretKey?

    private fun make(): SecretKey {
        val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE).run {
            init(spec)
            generateKey()
        }
    }
}
