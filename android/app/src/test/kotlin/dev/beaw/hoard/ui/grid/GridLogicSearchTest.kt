package dev.beaw.hoard.ui.grid

import dev.beaw.hoard.core.GridState
import dev.beaw.hoard.core.GridStatus
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.QueryState
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.MemorySecrets
import java.nio.file.Files
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Before
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** A grid's search over the real core with canned HTTP; each test waits for the state it checks. */
class GridLogicSearchTest {
    private val http = CannedHttp()
    private val core = HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-search-test").toString(), null)
    private val logics = mutableListOf<GridLogic>()

    @After
    fun stop() {
        logics.forEach { it.close() }
    }

    private fun items(total: Int) =
        """{"total":$total,"offset":0,"sort":"added:desc","default_sort":"added:desc","until":9,"items":[""" +
            (1..total).joinToString(",") {
                """{"id":"00000000-0000-0000-0000-${it.toString().padStart(12, '0')}","kind":"image","title":"item $it",""" +
                    """"file_name":null,"duration_ms":null,"file":"b3:${"0".repeat(64)}","page_count":1,"sort_value":null}"""
            } + "]}"

    private fun logic(place: Place = Place.All) = GridLogic(core, place, 0).also { logics.add(it) }

    private fun <T> within(block: suspend () -> T): T = runBlocking { withTimeout(30.seconds) { block() } }

    private fun states(logic: GridLogic, test: (GridState) -> Boolean): GridState = within { logic.states().first(test) }

    @Before
    fun pair() {
        http.extra["/api/places/all/items"] = items(5)
        runBlocking { core.pair(dev.beaw.hoard.testing.PAIRING_LINK, "Phone") }
    }

    @Test
    fun a_tracked_search_is_refreshing_until_the_library_answers_it() {
        http.extra["/api/search"] = items(2)
        http.holdPath = "/api/search"
        val logic = logic()
        assertTrue(logic.setSearch("sketch", everywhere = false, tracked = true))
        within { http.reached.await() }
        // The place may answer first; the search has not, and says so.
        val waiting = states(logic) { it.search != null }
        assertTrue(waiting.refreshing)
        assertEquals("sketch", waiting.search!!.text)
        assertEquals(QueryState.GOOD, waiting.search!!.check.state)
        http.release.complete(Unit)
        val answered = states(logic) { !it.refreshing && it.status == GridStatus.Ready && it.itemCount == 2uL }
        assertEquals(2uL, answered.itemCount)
    }

    @Test
    fun a_search_with_a_mistake_in_its_syntax_is_checked_at_once_and_reads_nothing() {
        val logic = logic()
        assertTrue(logic.setSearch("\"open", everywhere = true, tracked = true))
        val state = states(logic) { it.search != null }
        assertEquals(QueryState.INCOMPLETE, state.search!!.check.state)
        assertFalse(http.paths.any { it.startsWith("/api/search") })
    }

    @Test
    fun a_good_search_is_kept_and_listed_with_its_place_and_scope_and_forgotten() {
        http.extra["/api/search"] = items(1)
        val logic = logic(Place.Inbox)
        logic.setSearch("sketch", everywhere = false, tracked = true)
        states(logic) { !it.refreshing && it.search != null && it.status == GridStatus.Ready }
        assertTrue(logic.recentSearches().isEmpty())
        assertTrue(logic.keepSearch())
        val recent = logic.recentSearches()
        assertEquals(1, recent.size)
        assertEquals("sketch", recent[0].text)
        assertEquals(Place.Inbox, recent[0].place)
        assertFalse(recent[0].everywhere)
        assertTrue(logic.forgetSearches())
        assertTrue(logic.recentSearches().isEmpty())
    }

    @Test
    fun a_closed_grid_answers_nothing() {
        val logic = logic()
        logic.close()
        assertFalse(logic.setSearch("x", false))
        assertFalse(logic.keepSearch())
        assertFalse(logic.forgetSearches())
        assertTrue(logic.recentSearches().isEmpty())
    }

    @Test
    fun a_place_that_cannot_be_searched_says_so() {
        val logic = logic(Place.Trash)
        assertFalse(logic.setSearch("x", false))
    }
}
