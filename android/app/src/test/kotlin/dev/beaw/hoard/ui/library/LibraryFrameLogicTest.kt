package dev.beaw.hoard.ui.library

import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.LastShown
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.MemorySecrets
import dev.beaw.hoard.ui.pairing.LocalNetworkGate
import java.nio.file.Files
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The frame's logic over the real core with canned HTTP, on the host's JVM: what the
 * states say as the connection changes.
 */
class LibraryFrameLogicTest {
    private val http = CannedHttp()
    private val scope = CoroutineScope(Dispatchers.Default)
    private val log = CopyOnWriteArrayList<String>()
    private val askedIsLocal = AtomicInteger()

    @After
    fun stop() {
        scope.cancel()
    }

    private val core = HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-frame-test").toString(), null)
    private val gate = LocalNetworkGate({ askedIsLocal.incrementAndGet(); false }, { false })
    private val logic = LibraryFrameLogic(core, gate) { log.add(it) }

    private fun link(host: String) = "hoard://pair?at=http%3A%2F%2F$host%3A4673&code=${"ab".repeat(16)}"
    private fun id(host: String) = "http://$host:4673"

    private fun pair(vararg hosts: String) = runBlocking { for (host in hosts) core.pair(link(host), "Phone") }

    private fun waitUntil(timeoutMillis: Long = 20_000, condition: () -> Boolean) {
        val deadline = System.currentTimeMillis() + timeoutMillis
        while (!condition()) {
            check(System.currentTimeMillis() < deadline) { "timed out waiting" }
            Thread.sleep(5)
        }
    }

    /** Collects the frame's states from now on. */
    private fun collect(): CopyOnWriteArrayList<FrameState> {
        val seen = CopyOnWriteArrayList<FrameState>()
        scope.launch { logic.states().collect { seen.add(it) } }
        return seen
    }


    @Test
    fun the_banner_follows_a_connection_that_dropped_and_a_switch_starts_over() {
        http.streamUp = true
        pair("10.0.0.5", "10.0.0.6")
        core.switch(id("10.0.0.5"))
        val seen = collect()
        waitUntil { seen.any { it.shell.library == id("10.0.0.5") && it.connectedSinceShown } }
        // Connected asks nothing of the network.
        assertEquals(0, askedIsLocal.get())

        http.streamUp = false
        http.cut.complete(Unit)
        waitUntil { seen.any { it.pageFor(PlaceTab.Collections, false) == FramePage.Banner } }
        // The banner is not a page that needs to know about the network.
        assertEquals(0, askedIsLocal.get())

        // The other library does not answer and nothing was shown of it: its page.
        logic.switch(id("10.0.0.6"))
        waitUntil { seen.any { it.shell.library == id("10.0.0.6") && it.pageFor(PlaceTab.Collections, false) is FramePage.CantReach } }
        val state = seen.last { it.shell.library == id("10.0.0.6") }
        assertFalse(state.connectedSinceShown)
        assertEquals(FramePage.CantReach("10.0.0.6", 4673), state.pageFor(PlaceTab.Collections, false))
        // The network was asked about only while it decided the page.
        assertTrue(askedIsLocal.get() > 0)
        logic.retryNow()
    }

    @Test
    fun the_place_and_position_last_shown_are_kept_for_the_library_shown_and_read_back() {
        pair("10.0.0.5", "10.0.0.6")
        core.switch(id("10.0.0.5"))
        assertNull(logic.lastShown())
        logic.keepLastShown(Place.Inbox, 41)
        assertEquals(LastShown(Place.Inbox, 41uL), logic.lastShown())
        // Another library has its own.
        logic.switch(id("10.0.0.6"))
        assertNull(logic.lastShown())
        logic.keepLastShown(Place.All, 3)
        logic.switch(id("10.0.0.5"))
        assertEquals(LastShown(Place.Inbox, 41uL), logic.lastShown())
    }

    @Test
    fun a_switch_keeps_the_place_shown_in_the_library_it_leaves() {
        pair("10.0.0.5", "10.0.0.6")
        core.switch(id("10.0.0.5"))
        logic.switch(id("10.0.0.6"), LastShown(Place.Inbox, 12uL))
        assertNull(logic.lastShown())
        logic.switch(id("10.0.0.5"))
        assertEquals(LastShown(Place.Inbox, 12uL), logic.lastShown())
    }

    @Test
    fun a_refusal_that_ended_the_connection_is_logged_once_however_often_the_state_is_read() {
        http.streamRefusal = 403 to "forbidden"
        pair("10.0.0.5")
        val seen = collect()
        waitUntil { seen.any { it.pageFor(PlaceTab.All, false) == FramePage.CouldntOpen } }
        val count = seen.size
        logic.recheckLocalNetwork()
        waitUntil { seen.size > count }
        logic.recheckLocalNetwork()
        waitUntil { seen.size > count + 1 }
        assertEquals(1, log.count { it.contains("403") })
    }

}
