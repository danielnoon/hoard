package dev.beaw.hoard.ui.library

import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.LibrariesListener
import dev.beaw.hoard.core.LibrariesState
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.MemorySecrets
import dev.beaw.hoard.ui.Notice
import java.nio.file.Files
import java.util.concurrent.CopyOnWriteArrayList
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

    private fun link(host: String) = "hoard://pair?at=http%3A%2F%2F$host%3A4673&code=${"ab".repeat(16)}"
    private fun id(host: String) = "http://$host:4673"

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
        // The first library was never the active one while this went on.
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
