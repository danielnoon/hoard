package dev.beaw.hoard.ui.library

import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.LastShown
import dev.beaw.hoard.core.LibraryEntry
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.ShellConnection
import dev.beaw.hoard.core.GridState
import dev.beaw.hoard.core.GridStatus
import dev.beaw.hoard.ui.grid.GridPage
import dev.beaw.hoard.ui.grid.GridView
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.MemorySecrets
import dev.beaw.hoard.testing.libraryId
import dev.beaw.hoard.net.LocalNetworkGate
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicInteger
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.consumeAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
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
    /** Whether the local-network permission is held; every address of a test is local. */
    @Volatile private var holds = true

    @After
    fun stop() {
        scope.cancel()
    }

    /** Whether the phone is on Wi-Fi, for the test that moves it off. */
    @Volatile private var onWifi = true

    /** Set, the gate's next question waits for it: the attempt that asks hangs. */
    @Volatile private var asking: CountDownLatch? = null

    private val gate = LocalNetworkGate({ true }, { asking?.await(); holds })
    private val core = HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-frame-test").toString(), null, gate)
    private val logic = LibraryFrameLogic(core, { true }) { log.add(it) }

    private fun link(host: String) = "hoard://pair?to=http%3A%2F%2F$host%3A4673&code=${"ab".repeat(16)}"
    private fun id(host: String) = libraryId(host)
    private fun address(host: String) = "http://$host:4673"

    private fun pair(vararg hosts: String) = runBlocking { for (host in hosts) core.pair(link(host), "Phone") }

    private fun waitUntil(timeoutMillis: Long = 20_000, condition: () -> Boolean) {
        val deadline = System.currentTimeMillis() + timeoutMillis
        while (!condition()) {
            check(System.currentTimeMillis() < deadline) { "timed out waiting" }
            Thread.sleep(5)
        }
    }

    /** Collects the frame's states from now on. */
    private fun collect(of: LibraryFrameLogic = logic): CopyOnWriteArrayList<FrameState> {
        val seen = CopyOnWriteArrayList<FrameState>()
        scope.launch { of.states().collect { seen.add(it) } }
        return seen
    }


    private fun view(shown: Boolean) = GridView(
        GridState(
            Place.All, null, emptyList(), null, 0uL, 0uL, GridStatus.Loading, null, null, emptyList(),
            false, false, false, false, 0uL, true, false, null, null, false,
        ),
        GridPage.Blank,
        shown,
    )

    @Test
    fun an_address_held_back_is_the_local_networks_page_on_wifi_and_cant_reach_on_mobile_data() {
        pair("10.0.0.5")
        holds = false
        val onWifi = collect()
        val onMobile = collect(LibraryFrameLogic(core, { false }))
        waitUntil { onWifi.any { it.pageFor(view(false)) == FramePage.LocalNetwork(dismissible = false) } }
        waitUntil { onMobile.any { it.pageFor(view(false)) == FramePage.CantReach("10.0.0.5", 4673) } }
        assertTrue(onMobile.none { it.pageFor(view(false)) is FramePage.LocalNetwork })
        // Allowed, and tried at once: the library answers.
        holds = true
        http.streamUp = true
        logic.retryNow()
        waitUntil { onWifi.lastOrNull()?.shell?.connection == ShellConnection.Connected }
    }

    @Test
    fun the_dismissal_is_one_librarys_and_is_kept_until_that_library_is_reached() {
        http.streamUp = true
        pair("10.0.0.5", "10.0.0.6")
        core.switch(id("10.0.0.5"))
        holds = false
        http.streamUp = false
        val frame = LibraryFrameLogic(core, { onWifi })
        val seen = collect(frame)
        val page = FramePage.LocalNetwork(dismissible = true)
        fun shows(library: String, expected: FramePage) =
            waitUntil { seen.lastOrNull()?.let { it.shell.library == id(library) && it.pageFor(view(true)) == expected } == true }
        shows("10.0.0.5", page)

        frame.dismissLocalNetwork()
        shows("10.0.0.5", FramePage.LocalNetworkBanner)
        // A place that has shown nothing keeps the page.
        assertEquals(FramePage.LocalNetwork(dismissible = false), seen.last().pageFor(view(false)))

        // Tried again, without an answer: a new Retrying.
        fun tryAgain() {
            val before = seen.size
            frame.retryNow()
            waitUntil { seen.size > before && seen.last().shell.connection is ShellConnection.Retrying }
        }
        tryAgain()
        shows("10.0.0.5", FramePage.LocalNetworkBanner)

        // Mobile data has the plain banner; back on Wi-Fi the dismissal still holds.
        onWifi = false
        tryAgain()
        shows("10.0.0.5", FramePage.Banner)
        onWifi = true
        tryAgain()
        shows("10.0.0.5", FramePage.LocalNetworkBanner)

        // The other library was not dismissed, and the first one still is after it.
        frame.switch(id("10.0.0.6"))
        shows("10.0.0.6", page)
        // Back in it, through Connecting: the attempt hangs at the gate until that is seen.
        val attempt = CountDownLatch(1)
        asking = attempt
        val before = seen.size
        frame.switch(id("10.0.0.5"))
        waitUntil {
            seen.drop(before).any { it.shell.library == id("10.0.0.5") && it.shell.connection == ShellConnection.Connecting }
        }
        asking = null
        attempt.countDown()
        shows("10.0.0.5", FramePage.LocalNetworkBanner)

        // Reached: forgotten, so the page is back when the library is lost again.
        holds = true
        http.streamUp = true
        frame.retryNow()
        waitUntil { seen.lastOrNull()?.shell?.connection == ShellConnection.Connected }
        holds = false
        http.streamUp = false
        http.cut.complete(Unit)
        shows("10.0.0.5", page)
    }

    @Test
    fun every_address_not_held_back_is_checked_at_once() {
        pair("10.0.0.5")
        val now = logic.initial()
        val addresses = listOf(address("100.64.0.1"), address("10.0.0.5"), address("192.168.1.20"))
        val entry = LibraryEntry(id("10.0.0.5"), "lounge", addresses[0], addresses, "ann", "Phone", false, null, false)
        val state = now.copy(
            shell = now.shell.copy(library = entry.id, connection = ShellConnection.Retrying(1000uL, listOf(addresses[2]))),
            libraries = now.libraries.copy(libraries = listOf(entry)),
        )
        val states = Channel<FrameState>(Channel.UNLIMITED)
        states.trySend(state)
        val asked = ConcurrentHashMap.newKeySet<String>()
        val both = CompletableDeferred<Unit>()
        val done = scope.launch {
            checkWhileRetrying(states.consumeAsFlow(), 1.milliseconds) { address ->
                asked.add(address)
                if (asked.size == 2) both.complete(Unit)
                // No check returns before both are under way.
                both.await()
            }
        }
        runBlocking { withTimeout(20_000) { both.await() } }
        assertEquals(setOf(addresses[0], addresses[1]), asked.toSet())
        done.cancel()
    }

    @Test
    fun the_banner_follows_a_connection_that_dropped_and_a_switch_starts_over() {
        http.streamUp = true
        pair("10.0.0.5", "10.0.0.6")
        core.switch(id("10.0.0.5"))
        val seen = collect()
        waitUntil { seen.any { it.shell.library == id("10.0.0.5") && it.shell.connection == ShellConnection.Connected } }
        http.streamUp = false
        http.cut.complete(Unit)
        waitUntil { seen.any { it.pageFor(view(true)) == FramePage.Banner } }

        // The other library does not answer and nothing was shown of it: its page.
        logic.switch(id("10.0.0.6"))
        waitUntil { seen.any { it.shell.library == id("10.0.0.6") && it.pageFor(view(false)) is FramePage.CantReach } }
        val state = seen.last { it.shell.library == id("10.0.0.6") }
        assertEquals(FramePage.CantReach("10.0.0.6", 4673), state.pageFor(view(false)))
        logic.retryNow()
    }

    @Test
    fun an_answer_from_the_library_ends_the_banner_on_every_page_though_the_stream_is_still_down() {
        http.streamUp = true
        pair("10.0.0.5")
        val library = id("10.0.0.5")
        val seen = collect()
        waitUntil { seen.any { it.shell.connection == ShellConnection.Connected } }
        http.streamUp = false
        http.cut.complete(Unit)
        waitUntil { seen.lastOrNull()?.pageFor(view(true)) == FramePage.Banner }
        // A place opened over a viewer shows it from the same state; another library's does not.
        assertEquals(FramePage.Banner, seen.last { it.pageFor(view(true)) == FramePage.Banner }.pageOver(library))
        assertEquals(FramePage.None, seen.last().pageOver(id("10.0.0.6")))

        // The stream's next attempt hangs, and a thumbnail arrives, by the app's own client.
        http.holdStream = CompletableDeferred()
        val before = seen.size
        waitUntil {
            // Each time: the address may still be being chosen again when the first arrives.
            core.answered("${address("10.0.0.5")}/api/items/1/files/ab/thumbnails/256", 200u)
            seen.drop(before).any { it.shell.connection == ShellConnection.Connecting }
        }
        val after = seen.drop(before).first { it.shell.connection == ShellConnection.Connecting }
        assertEquals(FramePage.None, after.pageFor(view(true)))
        assertEquals(FramePage.None, after.pageOver(library))
    }

    @Test
    fun the_banner_ends_by_itself_once_the_library_is_back_with_nothing_touched() {
        http.streamUp = true
        pair("10.0.0.5")
        val seen = collect()
        waitUntil { seen.any { it.shell.connection == ShellConnection.Connected } }
        http.streamUp = false
        http.cut.complete(Unit)
        waitUntil { seen.lastOrNull()?.pageFor(view(true)) == FramePage.Banner }
        // The stream's own attempt hangs, so only a check can say the library is back.
        http.holdStream = CompletableDeferred()
        val before = seen.size
        val asked = CopyOnWriteArrayList<String>()
        scope.launch {
            checkWhileRetrying(logic.states(), 1.milliseconds) { address ->
                asked.add(address)
                // Away for the first two checks, then back.
                if (asked.size >= 3) core.answered("$address/api/server-info", 200u)
            }
        }
        waitUntil { seen.drop(before).any { it.shell.connection == ShellConnection.Connecting } }
        assertEquals(List(3) { address("10.0.0.5") }, asked.take(3))
        val after = seen.drop(before).first { it.shell.connection == ShellConnection.Connecting }
        assertEquals(FramePage.None, after.pageFor(view(true)))
    }

    @Test
    fun a_library_is_checked_only_while_it_is_retrying() {
        pair("10.0.0.5")
        val now = logic.initial()
        // Set by hand: the shell reads which library is shown only once it is watched.
        fun with(connection: ShellConnection) =
            now.copy(shell = now.shell.copy(library = id("10.0.0.5"), connection = connection))
        val states = Channel<FrameState>(Channel.UNLIMITED)
        val asked = AtomicInteger()
        states.trySend(with(ShellConnection.Connected))
        states.trySend(with(ShellConnection.Retrying(1000uL, emptyList())))
        val done = scope.launch {
            checkWhileRetrying(states.consumeAsFlow(), 1.milliseconds) { asked.incrementAndGet() }
        }
        waitUntil { asked.get() >= 3 }
        // It returns once the states end only if the checks stopped with the retrying.
        states.trySend(with(ShellConnection.Connected))
        states.close()
        runBlocking { withTimeout(20_000) { done.join() } }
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
        waitUntil { seen.any { it.pageFor(view(false)) == FramePage.CouldntOpen } }
        // Two changes of the libraries list, so the states are read twice more.
        for (name in listOf("One", "Two")) {
            runBlocking { core.renameThisDevice(id("10.0.0.5"), name) }
            waitUntil { seen.lastOrNull()?.entry?.deviceName == name }
        }
        assertEquals(1, log.count { it.contains("403") })
    }

}
