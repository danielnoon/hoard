package dev.beaw.hoard.ui.library

import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.LibrariesListener
import dev.beaw.hoard.core.LibrariesState
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.MemorySecrets
import dev.beaw.hoard.testing.libraryId
import dev.beaw.hoard.ui.Notice
import java.nio.file.Files
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Forgetting a library, over the real core with canned HTTP on the host's JVM: the rules
 * the frame and Settings share.
 */
class ForgetLogicTest {
    private val http = CannedHttp()
    private val core = HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-forget-test").toString(), null)
    private val log = CopyOnWriteArrayList<String>()
    private val forgetLogic = ForgetLogic(core) { log.add(it) }

    private fun link(host: String) = "hoard://pair?to=http%3A%2F%2F$host%3A4673&code=${"ab".repeat(16)}"
    private fun id(host: String) = libraryId(host)

    private fun waitUntil(condition: () -> Boolean) {
        val deadline = System.currentTimeMillis() + 20_000
        while (!condition()) {
            check(System.currentTimeMillis() < deadline) { "timed out waiting" }
            Thread.sleep(5)
        }
    }

    private fun pair(vararg hosts: String) = runBlocking { for (host in hosts) core.pair(link(host), "Phone") }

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
        val outcome = runBlocking { forgetLogic.forget(id("10.0.0.6")) }
        assertEquals(ForgetOutcome(ForgetResult.Done, librariesLeft = true), outcome)
        assertEquals(id("10.0.0.7"), core.state().active)
        assertEquals(listOf(id("10.0.0.5"), id("10.0.0.7")), core.state().libraries.map { it.id }.filter { it != id("10.0.0.6") })
        // The listener has been told the end state; the first library was never the active one before it.
        waitUntil { actives.lastOrNull() == id("10.0.0.7") }
        assertFalse(actives.drop(1).contains(id("10.0.0.5")))
    }

    @Test
    fun forgetting_another_library_leaves_the_shown_one_alone() {
        pair("10.0.0.5", "10.0.0.6")
        core.switch(id("10.0.0.6"))
        val outcome = runBlocking { forgetLogic.forget(id("10.0.0.5")) }
        assertEquals(ForgetResult.Done, outcome.result)
        assertEquals(id("10.0.0.6"), core.state().active)
    }

    @Test
    fun a_forget_that_fails_shows_the_library_again_and_forgets_nothing() {
        pair("10.0.0.5", "10.0.0.6", "10.0.0.7")
        core.switch(id("10.0.0.6"))
        http.refusals["/api/devices/7"] = 500 to "internal"
        val outcome = runBlocking { forgetLogic.forget(id("10.0.0.6")) }
        assertEquals(ForgetOutcome(ForgetResult.Failed, librariesLeft = true), outcome)
        assertEquals(id("10.0.0.6"), core.state().active)
        assertEquals(3, core.state().libraries.size)
    }

    @Test
    fun a_library_that_cannot_be_told_is_forgotten_all_the_same() {
        pair("10.0.0.5", "10.0.0.6")
        http.down = true
        val outcome = runBlocking { forgetLogic.forget(core.state().active!!) }
        assertEquals(ForgetOutcome(ForgetResult.NotTold, librariesLeft = true), outcome)
        assertEquals(1, core.state().libraries.size)
    }

    @Test
    fun forgetting_the_last_library_says_none_is_left_and_forgetting_it_again_fails_and_changes_nothing() {
        pair("10.0.0.5", "10.0.0.6")
        val first = core.state().active!!
        assertEquals(ForgetResult.Done, runBlocking { forgetLogic.forget(first) }.result)
        // Twice: the id is gone.
        val again = runBlocking { forgetLogic.forget(first) }
        assertEquals(ForgetOutcome(ForgetResult.Failed, librariesLeft = true), again)
        val last = core.state().active!!
        assertEquals(ForgetOutcome(ForgetResult.Done, librariesLeft = false), runBlocking { forgetLogic.forget(last) })
        assertTrue(core.state().libraries.isEmpty())
    }

    @Test
    fun the_last_library_forgotten_with_its_server_down_is_not_told_and_none_is_left() {
        pair("10.0.0.5")
        http.down = true
        val outcome = runBlocking { forgetLogic.forget(id("10.0.0.5")) }
        assertEquals(ForgetOutcome(ForgetResult.NotTold, librariesLeft = false), outcome)
        assertEquals(ForgetAction.Leave(Notice.ForgetNotTold("lounge")), forgetAction(ForgetReport("lounge", outcome)))
    }

    @Test
    fun what_a_screen_does_when_a_forgetting_ends() {
        fun action(result: ForgetResult, left: Boolean) = forgetAction(ForgetReport("Home", ForgetOutcome(result, left)))
        assertEquals(ForgetAction.Nothing, action(ForgetResult.Done, true))
        assertEquals(ForgetAction.Say(Notice.ForgetNotTold("Home")), action(ForgetResult.NotTold, true))
        assertEquals(ForgetAction.Say(Notice.ForgetFailed("Home")), action(ForgetResult.Failed, true))
        assertEquals(ForgetAction.Leave(null), action(ForgetResult.Done, false))
        assertEquals(ForgetAction.Leave(Notice.ForgetNotTold("Home")), action(ForgetResult.NotTold, false))
    }

    private fun forgetter(scope: kotlinx.coroutines.CoroutineScope) = Forgetter(forgetLogic, scope)

    @Test
    fun a_second_forget_is_ignored_while_one_runs_and_the_outcome_is_consumed_once() {
        pair("10.0.0.5", "10.0.0.6")
        val scope = kotlinx.coroutines.CoroutineScope(kotlinx.coroutines.Dispatchers.Default)
        try {
            val forgetter = forgetter(scope)
            http.holdPath = "/api/devices/7"
            forgetter.forget(id("10.0.0.5"), "five")
            runBlocking { http.reached.await() }
            assertTrue(forgetter.forgetting)
            forgetter.forget(id("10.0.0.6"), "six")
            http.release.complete(Unit)
            waitUntil { forgetter.forgot != null }
            val report = forgetter.forgot!!
            assertEquals("five", report.library)
            assertEquals(listOf(id("10.0.0.6")), core.state().libraries.map { it.id })
            // A report other than the pending one leaves it; the pending one goes once.
            forgetter.consume(ForgetReport("other", report.outcome))
            assertEquals(report, forgetter.forgot)
            forgetter.consume(report)
            assertNull(forgetter.forgot)
            waitUntil { !forgetter.forgetting }
        } finally {
            scope.cancel()
        }
    }

    @Test
    fun a_forget_cut_short_shows_the_library_that_was_shown_again() {
        pair("10.0.0.5", "10.0.0.6")
        core.switch(id("10.0.0.5"))
        val scope = kotlinx.coroutines.CoroutineScope(kotlinx.coroutines.Dispatchers.Default)
        val forgetter = forgetter(scope)
        http.holdPath = "/api/devices/7"
        forgetter.forget(id("10.0.0.5"), "five")
        runBlocking { http.reached.await() }
        // The one after it is shown first.
        assertEquals(id("10.0.0.6"), core.state().active)
        // The screen that started it and its scope are gone.
        scope.cancel()
        waitUntil { !forgetter.forgetting }
        assertEquals(id("10.0.0.5"), core.state().active)
        assertEquals(2, core.state().libraries.size)
    }

    @Test
    fun only_a_library_that_could_not_be_told_or_not_forgotten_has_a_notice() {
        val left = ForgetOutcome(ForgetResult.Done, librariesLeft = true)
        assertNull(ForgetReport("Home", left).notice())
        assertEquals(
            Notice.ForgetNotTold("Home"),
            ForgetReport("Home", left.copy(result = ForgetResult.NotTold)).notice(),
        )
        assertEquals(
            Notice.ForgetFailed("Home"),
            ForgetReport("Home", left.copy(result = ForgetResult.Failed)).notice(),
        )
    }
}
