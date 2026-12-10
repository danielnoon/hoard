package dev.beaw.hoard.secrets

import java.security.KeyStore
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertFalse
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
}
