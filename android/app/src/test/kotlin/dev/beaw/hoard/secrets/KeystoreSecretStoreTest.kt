package dev.beaw.hoard.secrets

import dev.beaw.hoard.core.SecretStoreException
import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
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
        val store = KeystoreSecretStore(file, cipher, syncDirectory = {})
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
        KeystoreSecretStore(file, cipher, syncDirectory = {}).apply {
            set("device-token http://a", "secret-token")
            set("gone", "x")
            remove("gone")
        }
        assertFalse(file.readText().contains("secret-token"))

        val again = KeystoreSecretStore(file, cipher, syncDirectory = {})
        assertEquals("secret-token", again.get("device-token http://a"))
        assertNull(again.get("gone"))
    }

    @Test
    fun a_damaged_file_is_moved_aside_and_read_as_empty() {
        file.writeText("not a line of the store\n")
        val store = KeystoreSecretStore(file, cipher, syncDirectory = {})

        assertNull(store.get("device-token http://a"))
        assertEquals("not a line of the store\n", File(dir, "device-tokens.damaged").readText())
        assertFalse(file.exists())

        store.set("device-token http://a", "tok")
        assertEquals("tok", KeystoreSecretStore(file, cipher, syncDirectory = {}).get("device-token http://a"))
    }

    @Test
    fun an_entry_that_fails_to_decrypt_reads_as_null() {
        KeystoreSecretStore(file, cipher, syncDirectory = {}).set("device-token http://a", "tok")

        // Another key, as after the Keystore's key is lost.
        val store = KeystoreSecretStore(file, SoftwareCipher(), syncDirectory = {})
        assertNull(store.get("device-token http://a"))
        assertNull(store.get("device-token http://a"))

        // The store goes on working with the key it has.
        store.set("device-token http://b", "tok-b")
        assertEquals("tok-b", store.get("device-token http://b"))
    }

    @Test
    fun a_write_leaves_no_temporary_file() {
        val store = KeystoreSecretStore(file, cipher, syncDirectory = {})
        store.set("device-token http://a", "tok")
        store.remove("device-token http://a")
        store.set("device-token http://b", "tok")

        assertEquals(listOf("device-tokens"), dir.list()!!.sorted())
        assertTrue(file.length() > 0)
    }

    @Test
    fun a_failed_write_leaves_the_store_and_the_file_agreeing_on_the_old_entries() {
        val store = KeystoreSecretStore(file, cipher, syncDirectory = {})
        store.set("device-token http://a", "tok-a")
        val before = file.readText()

        dir.setWritable(false)
        try {
            // A user the permission does not bind (root) can still write.
            assumeTrue(runCatching { File(dir, "probe").createNewFile() }.isFailure)
            assertThrows(SecretStoreException.Failed::class.java) { store.set("device-token http://b", "tok-b") }
            assertThrows(SecretStoreException.Failed::class.java) { store.remove("device-token http://a") }
        } finally {
            dir.setWritable(true)
        }

        assertEquals("tok-a", store.get("device-token http://a"))
        assertNull(store.get("device-token http://b"))
        assertEquals(before, file.readText())
        assertEquals("tok-a", KeystoreSecretStore(file, cipher, syncDirectory = {}).get("device-token http://a"))
    }

    @Test
    fun an_empty_key_round_trips() {
        KeystoreSecretStore(file, cipher, syncDirectory = {}).set("", "tok")
        assertEquals("tok", KeystoreSecretStore(file, cipher, syncDirectory = {}).get(""))
    }

    @Test
    fun a_truncated_last_line_that_still_decodes_reads_as_none_never_a_wrong_token() {
        KeystoreSecretStore(file, cipher, syncDirectory = {}).set("device-token http://a", "tok-a")
        val text = file.readText()
        val sealedStart = text.indexOf(' ') + 1
        // Cut inside the sealed token's Base64, on a length that still decodes.
        var cut = text.length - 1 - 6
        while ((cut - sealedStart) % 4 == 1) cut--
        file.writeText(text.substring(0, cut))

        val store = KeystoreSecretStore(file, cipher, syncDirectory = {})
        assertNull(store.get("device-token http://a"))
        // Parsed as a file of the store, so the cipher's tag is what failed.
        assertFalse(File(dir, "device-tokens.damaged").exists())
    }

    @Test
    fun the_directory_is_synced_once_per_write_after_the_move() {
        val calls = ArrayList<String>()
        val store = KeystoreSecretStore(file, cipher) {
            calls += "sync ${it.name} fileExists=${file.exists()} tmpExists=${File(dir, "device-tokens.tmp").exists()}"
        }
        store.set("device-token http://a", "tok")
        assertEquals(listOf("sync ${dir.name} fileExists=true tmpExists=false"), calls)
        store.remove("device-token http://a")
        assertEquals(2, calls.size)
    }
}
