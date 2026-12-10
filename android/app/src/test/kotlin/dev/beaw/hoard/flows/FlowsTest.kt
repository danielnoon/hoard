package dev.beaw.hoard.flows

import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.LibrariesState
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.MemorySecrets
import dev.beaw.hoard.testing.PAIRING_LINK
import java.nio.file.Files
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The core's listeners as Flows, across the real binding layer on the host's JVM, with
 * canned HTTP and secrets in memory as in `LibrariesTest`.
 */
class FlowsTest {

    private val core = HoardCore(
        CannedHttp(),
        MemorySecrets(),
        Files.createTempDirectory("hoard-flows-test").toString(),
        null,
    )

    @Test
    fun each_flow_gives_the_current_state_first() = runBlocking {
        withTimeout(TIMEOUT) {
            assertEquals(core.state(), core.libraries().first())
            assertEquals(core.shell().state(), core.shell().states().first())
            assertEquals(core.uploads().state(), core.uploads().states().first())
        }
    }

    @Test
    fun the_libraries_flow_gives_the_new_state_after_a_pairing() = runBlocking {
        val states = Channel<LibrariesState>(Channel.UNLIMITED)
        val collecting = launch(Dispatchers.Default) {
            core.libraries().collect { states.send(it) }
        }
        withTimeout(TIMEOUT) {
            assertTrue(states.receive().libraries.isEmpty())

            val entry = core.pair(PAIRING_LINK, "Phone")
            var state = states.receive()
            while (state.libraries.isEmpty()) state = states.receive()
            assertEquals(listOf(entry), state.libraries)
            assertEquals(entry.id, state.active)
        }
        collecting.cancel()
    }

    private companion object {
        const val TIMEOUT = 10_000L
    }
}
