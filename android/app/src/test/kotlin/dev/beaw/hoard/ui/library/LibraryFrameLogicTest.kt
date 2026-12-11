package dev.beaw.hoard.ui.library

import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.LibrariesListener
import dev.beaw.hoard.core.LibrariesState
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
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The frame's logic over the real core with canned HTTP, on the host's JVM: what the
 * states say as the connection changes, and forgetting.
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
    fun forgetting_the_shown_library_shows_the_one_after_it_without_showing_the_first() {
        pair("10.0.0.5", "10.0.0.6", "10.0.0.7")
        core.switch(id("10.0.0.6"))
        val actives = CopyOnWriteArrayList<String?>()
        core.watchLibraries(object : LibrariesListener {
            override fun onChange(state: LibrariesState) {
                actives.add(state.active)
            }
        })
        val outcome = runBlocking { logic.forget(id("10.0.0.6")) }
        assertEquals(ForgetOutcome(ForgetResult.Done, librariesLeft = true), outcome)
        assertEquals(id("10.0.0.7"), core.state().active)
        assertEquals(listOf(id("10.0.0.5"), id("10.0.0.7")), core.state().libraries.map { it.id }.filter { it != id("10.0.0.6") })
        // The first library was never the active one while this went on.
        assertFalse(actives.drop(1).contains(id("10.0.0.5")))
    }

    @Test
    fun forgetting_another_library_leaves_the_shown_one_alone() {
        pair("10.0.0.5", "10.0.0.6")
        core.switch(id("10.0.0.6"))
        val outcome = runBlocking { logic.forget(id("10.0.0.5")) }
        assertEquals(ForgetResult.Done, outcome.result)
        assertEquals(id("10.0.0.6"), core.state().active)
    }

    @Test
    fun a_forget_that_fails_shows_the_library_again_and_forgets_nothing() {
        pair("10.0.0.5", "10.0.0.6", "10.0.0.7")
        core.switch(id("10.0.0.6"))
        http.refusals["/api/devices/7"] = 500 to "internal"
        val outcome = runBlocking { logic.forget(id("10.0.0.6")) }
        assertEquals(ForgetOutcome(ForgetResult.Failed, librariesLeft = true), outcome)
        assertEquals(id("10.0.0.6"), core.state().active)
        assertEquals(3, core.state().libraries.size)
    }

    @Test
    fun a_library_that_cannot_be_told_is_forgotten_all_the_same() {
        pair("10.0.0.5", "10.0.0.6")
        http.down = true
        val outcome = runBlocking { logic.forget(core.state().active!!) }
        assertEquals(ForgetOutcome(ForgetResult.NotTold, librariesLeft = true), outcome)
        assertEquals(1, core.state().libraries.size)
    }

    @Test
    fun forgetting_the_last_library_says_none_is_left_and_forgetting_it_again_fails_and_changes_nothing() {
        pair("10.0.0.5", "10.0.0.6")
        val first = core.state().active!!
        assertEquals(ForgetResult.Done, runBlocking { logic.forget(first) }.result)
        // Twice: the id is gone.
        val again = runBlocking { logic.forget(first) }
        assertEquals(ForgetOutcome(ForgetResult.Failed, librariesLeft = true), again)
        val last = core.state().active!!
        assertEquals(ForgetOutcome(ForgetResult.Done, librariesLeft = false), runBlocking { logic.forget(last) })
        assertTrue(core.state().libraries.isEmpty())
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
        waitUntil { seen.any { it.page == FramePage.Banner } }
        // The banner is not a page that needs to know about the network.
        assertEquals(0, askedIsLocal.get())

        // The other library does not answer and nothing was shown of it: its page.
        logic.switch(id("10.0.0.6"))
        waitUntil { seen.any { it.shell.library == id("10.0.0.6") && it.page is FramePage.CantReach } }
        val state = seen.last { it.shell.library == id("10.0.0.6") }
        assertFalse(state.connectedSinceShown)
        assertEquals(FramePage.CantReach("10.0.0.6", 4673), state.page)
        // The network was asked about only while it decided the page.
        assertTrue(askedIsLocal.get() > 0)
        logic.retryNow()
    }

    @Test
    fun a_refusal_that_ended_the_connection_is_logged_once_however_often_the_state_is_read() {
        http.streamRefusal = 403 to "forbidden"
        pair("10.0.0.5")
        val seen = collect()
        waitUntil { seen.any { it.page == FramePage.CouldntOpen } }
        val count = seen.size
        logic.recheckLocalNetwork()
        waitUntil { seen.size > count }
        logic.recheckLocalNetwork()
        waitUntil { seen.size > count + 1 }
        assertEquals(1, log.count { it.contains("403") })
    }

}
