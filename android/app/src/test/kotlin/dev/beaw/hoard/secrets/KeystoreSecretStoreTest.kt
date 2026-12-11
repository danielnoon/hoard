package dev.beaw.hoard.secrets

import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The token store's file handling on the host's JVM, with a software cipher in place of
 * the Keystore's (docs/design/android.md, "Platform pieces").
 */
class KeystoreSecretStoreTest {

    private val dir: File = Files.createTempDirectory("hoard-secrets-test").toFile()
    private val file = File(dir, "device-tokens")
    private val cipher = SoftwareCipher()

    @Test
    fun sets_gets_and_removes() {
        val store = KeystoreSecretStore(file, cipher)
        assertNull(store.get("device-token http://a"))

        store.set("device-token http://a", "tok-a")
        store.set("device-token http://b", "tok-b")
        assertEquals("tok-a", store.get("device-token http://a"))
        assertEquals("tok-b", store.get("device-token http://b"))

        store.set("device-token http://a", "tok-a2")
        assertEquals("tok-a2", store.get("device-token http://a"))

        store.remove("device-token http://a")
        assertNull(store.get("device-token http://a"))
        store.remove("device-token http://a")
        assertEquals("tok-b", store.get("device-token http://b"))
    }

    @Test
    fun entries_are_kept_across_a_new_instance_and_never_in_plain_text() {
        KeystoreSecretStore(file, cipher).apply {
            set("device-token http://a", "secret-token")
            set("gone", "x")
            remove("gone")
        }
        assertFalse(file.readText().contains("secret-token"))

        val again = KeystoreSecretStore(file, cipher)
        assertEquals("secret-token", again.get("device-token http://a"))
        assertNull(again.get("gone"))
    }

    @Test
    fun a_damaged_file_is_moved_aside_and_read_as_empty() {
        file.writeText("not a line of the store\n")
        val store = KeystoreSecretStore(file, cipher)

        assertNull(store.get("device-token http://a"))
        assertEquals("not a line of the store\n", File(dir, "device-tokens.damaged").readText())
        assertFalse(file.exists())

        store.set("device-token http://a", "tok")
        assertEquals("tok", KeystoreSecretStore(file, cipher).get("device-token http://a"))
    }

    @Test
    fun an_entry_that_fails_to_decrypt_reads_as_null() {
        KeystoreSecretStore(file, cipher).set("device-token http://a", "tok")

        // Another key, as after the Keystore's key is lost.
        val store = KeystoreSecretStore(file, SoftwareCipher())
        assertNull(store.get("device-token http://a"))
        assertNull(store.get("device-token http://a"))

        // The store goes on working with the key it has.
        store.set("device-token http://b", "tok-b")
        assertEquals("tok-b", store.get("device-token http://b"))
    }

    @Test
    fun a_write_leaves_no_temporary_file() {
        val store = KeystoreSecretStore(file, cipher)
        store.set("device-token http://a", "tok")
        store.remove("device-token http://a")
        store.set("device-token http://b", "tok")

        assertEquals(listOf("device-tokens"), dir.list()!!.sorted())
        assertTrue(file.length() > 0)
    }
}
