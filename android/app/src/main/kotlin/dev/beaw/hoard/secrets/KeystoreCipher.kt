package dev.beaw.hoard.secrets

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.GeneralSecurityException
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * AES-256-GCM with a key kept in the Android Keystore, which never leaves it; the key is
 * made on first use. Sealed: the IV's length in one byte, the IV, then the ciphertext
 * with its 128-bit tag (docs/design/android.md, "Platform pieces").
 *
 * A key that is there but cannot encrypt is deleted and made again: what it sealed could
 * not be opened anyway. A failure to decrypt leaves the key as it is.
 */
class KeystoreCipher(private val alias: String = "hoard-device-tokens") : TokenCipher {

    override fun encrypt(plain: ByteArray): ByteArray {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        try {
            cipher.init(Cipher.ENCRYPT_MODE, key())
        } catch (_: GeneralSecurityException) {
            // Unrecoverable, permanently invalidated or otherwise unusable.
            synchronized(lock) { keyStore().deleteEntry(alias) }
            cipher.init(Cipher.ENCRYPT_MODE, key())
        }
        val iv = cipher.iv
        return byteArrayOf(iv.size.toByte()) + iv + cipher.doFinal(plain)
    }

    override fun decrypt(sealed: ByteArray): ByteArray {
        require(sealed.isNotEmpty()) { "nothing sealed" }
        val ivLength = sealed[0].toInt() and 0xff
        require(sealed.size > 1 + ivLength) { "shorter than its IV" }
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(TAG_BITS, sealed, 1, ivLength))
        return cipher.doFinal(sealed, 1 + ivLength, sealed.size - 1 - ivLength)
    }

    /** The Keystore's key under [alias], made if there is none. */
    private fun key(): SecretKey = synchronized(lock) {
        (keyStore().getKey(alias, null) as SecretKey?)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(
                alias,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setKeySize(256)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setRandomizedEncryptionRequired(true)
                .setUserAuthenticationRequired(false)
                .build(),
        )
        generator.generateKey()
    }

    private fun keyStore(): KeyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val TAG_BITS = 128

        /** One key is made at a time in the process, so two instances do not race. */
        val lock = Any()
    }
}
