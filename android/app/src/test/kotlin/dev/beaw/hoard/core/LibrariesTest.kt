package dev.beaw.hoard.core

import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.DEVICE_TOKEN
import dev.beaw.hoard.testing.MemorySecrets
import dev.beaw.hoard.testing.PAIRING_LINK
import dev.beaw.hoard.testing.libraryId
import java.nio.file.Files
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The paired-libraries view-model across the real binding layer, on the host's JVM:
 * Kotlin implements the core's [HttpClient] with canned answers and its [SecretStore] in
 * memory, and the core pairs through them (docs/design/core.md, "Bindings").
 */
class LibrariesTest {

    private class Recording : LibrariesListener {
        val states = CopyOnWriteArrayList<LibrariesState>()
        override fun onChange(state: LibrariesState) {
            states.add(state)
        }
    }

    private class Throwing : LibrariesListener {
        @Volatile var calls = 0
        override fun onChange(state: LibrariesState) {
            calls++
            throw IllegalStateException("a listener that throws")
        }
    }

    private fun waitUntil(timeoutMillis: Long = 10_000, condition: () -> Boolean) {
        val deadline = System.currentTimeMillis() + timeoutMillis
        while (!condition()) {
            check(System.currentTimeMillis() < deadline) { "timed out waiting for the listener" }
            Thread.sleep(10)
        }
    }

    @Test
    fun looks_pairs_and_tells_listeners_and_a_throwing_one_is_dropped() = runBlocking {
        val http = CannedHttp()
        val secrets = MemorySecrets()
        val dir = Files.createTempDirectory("hoard-libraries-test")
        val core = HoardCore(http, secrets, dir.toString(), null)
        val throwing = Throwing()
        val recording = Recording()
        core.watchLibraries(throwing)
        core.watchLibraries(recording)

        val link = PAIRING_LINK
        val look = core.look(link)
        assertEquals("lounge", look.libraryName)
        assertEquals("http://10.0.0.5:4673", look.address)
        assertEquals("ann", look.userName)
        assertEquals(LibraryRole.EDITOR, look.role)
        assertEquals(CodeKind.DEVICE, look.kind)
        assertTrue(core.state().libraries.isEmpty())

        val entry = core.pair(link, "Phone")
        assertEquals(libraryId("10.0.0.5"), entry.id)
        assertEquals(listOf("http://10.0.0.5:4673"), entry.addresses)
        assertEquals("Phone", entry.deviceName)
        assertEquals(DEVICE_TOKEN, secrets.kept["device-token ${entry.id}"])
        assertEquals(listOf(entry), core.state().libraries)
        assertEquals(entry.id, core.state().active)

        // A second change reaches the listener that still works, not the one that threw.
        // The core tells listeners from its own thread, so wait for it.
        core.pair(link, "Phone")
        waitUntil { recording.states.lastOrNull() == core.state() && recording.states.size >= 2 }
        assertEquals(1, throwing.calls)
        Unit
    }
}
