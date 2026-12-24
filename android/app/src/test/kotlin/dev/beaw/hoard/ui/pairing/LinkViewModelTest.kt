package dev.beaw.hoard.ui.pairing

import androidx.lifecycle.SavedStateHandle
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.net.LocalNetworkGate
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.MemorySecrets
import dev.beaw.hoard.testing.PAIRING_LINK
import java.nio.file.Files
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** [LinkViewModel] keeps the link it is checking in its saved state (docs/design/android.md, "Destinations"). */
class LinkViewModelTest {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val http = CannedHttp().apply { holdPath = "/api/server-info" }
    private val pairing = Pairing(
        HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-link-test").toString(), null),
        gate = LocalNetworkGate({ false }, { true }),
    )

    @After
    fun stop() {
        http.release.complete(Unit)
        scope.cancel()
    }

    private fun model(handle: SavedStateHandle) =
        LinkViewModel(handle, pairing, { error("asked") }, scope)

    private suspend fun reached() = withTimeout(30_000) { http.reached.await() }

    private suspend fun until(what: () -> Boolean) = withTimeout(30_000) { while (!what()) yield() }

    @Test
    fun a_link_in_the_handle_with_no_outcome_is_looked_at_again() = runBlocking {
        val model = model(SavedStateHandle(mapOf("link" to PAIRING_LINK)))
        reached()
        assertTrue(model.working)

        http.release.complete(Unit)
        until { model.outcome != null }
        assertEquals(PAIRING_LINK, model.outcome!!.first)
    }

    @Test
    fun open_saves_the_link_until_the_outcome_is_consumed() = runBlocking {
        val handle = SavedStateHandle()
        val model = model(handle)
        model.open(PAIRING_LINK)
        assertEquals(PAIRING_LINK, handle.get<String>("link"))

        http.release.complete(Unit)
        until { model.outcome != null }
        assertEquals(PAIRING_LINK, handle.get<String>("link"))

        model.consume()
        assertNull(handle.get<String>("link"))
        assertNull(model.outcome)
    }

    @Test
    fun a_newer_link_replaces_an_answer_not_shown_yet_and_stays_saved() = runBlocking {
        val handle = SavedStateHandle()
        val model = model(handle)
        val newer = PAIRING_LINK.replace("ab".repeat(16), "cd".repeat(16))
        http.holdPath = null
        model.open(PAIRING_LINK)
        until { model.outcome != null && !model.working }

        http.holdPath = "/api/server-info"
        model.open(newer)
        assertNull(model.outcome)
        // The screen was already about to consume the first answer.
        model.consume()
        assertEquals(newer, handle.get<String>("link"))

        http.release.complete(Unit)
        until { model.outcome != null }
        assertEquals(newer, model.outcome!!.first)
    }

    @Test
    fun a_cancelled_look_leaves_no_link() = runBlocking {
        val handle = SavedStateHandle()
        val model = model(handle)
        model.open(PAIRING_LINK)
        reached()

        model.cancel()
        assertNull(handle.get<String>("link"))
        assertFalse(model.working)
    }

    @Test
    fun an_empty_handle_looks_at_nothing() {
        val model = model(SavedStateHandle())
        assertFalse(model.working)
        assertTrue(http.paths.isEmpty())
    }
}
