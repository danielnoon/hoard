package dev.beaw.hoard.secrets

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyStore
import javax.crypto.KeyGenerator
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** [KeystoreCipher] through the device's real Android Keystore. */
class KeystoreCipherTest {

    private val alias = "hoard-keystore-cipher-test"

    @After
    fun deleteKey() {
        KeyStore.getInstance("AndroidKeyStore").apply { load(null) }.deleteEntry(alias)
    }

    @Test
    fun seals_and_opens_through_the_keystore() {
        val cipher = KeystoreCipher(alias)
        val plain = "a device token".toByteArray()

        val sealed = cipher.encrypt(plain)
        assertFalse(sealed.toList().windowed(plain.size).any { it == plain.toList() })
        assertArrayEquals(plain, cipher.decrypt(sealed))
        // Each sealing has its own IV.
        assertFalse(sealed.contentEquals(cipher.encrypt(plain)))
    }

    @Test
    fun a_second_instance_opens_what_the_first_sealed() {
        val plain = "kept across instances".toByteArray()
        val sealed = KeystoreCipher(alias).encrypt(plain)

        assertArrayEquals(plain, KeystoreCipher(alias).decrypt(sealed))
    }

    @Test
    fun a_key_that_cannot_encrypt_is_replaced() {
        // A key under the alias that may only decrypt: encrypting with it is refused.
        KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").apply {
            init(
                KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_DECRYPT)
                    .setKeySize(256)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .build(),
            )
            generateKey()
        }
        val plain = "sealed after the key is remade".toByteArray()

        val sealed = KeystoreCipher(alias).encrypt(plain)

        assertArrayEquals(plain, KeystoreCipher(alias).decrypt(sealed))
    }

    @Test
    fun failing_to_decrypt_keeps_the_key() {
        val cipher = KeystoreCipher(alias)
        val plain = "still readable".toByteArray()
        val sealed = cipher.encrypt(plain)
        val damaged = sealed.copyOf().also { it[it.size - 1] = (it[it.size - 1] + 1).toByte() }

        assertTrue(runCatching { cipher.decrypt(damaged) }.isFailure)

        assertNotNull(KeyStore.getInstance("AndroidKeyStore").apply { load(null) }.getKey(alias, null))
        assertArrayEquals(plain, cipher.decrypt(sealed))
    }
}
