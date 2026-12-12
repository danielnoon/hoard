package dev.beaw.hoard.ui.grid

import dev.beaw.hoard.core.EmptyKind
import dev.beaw.hoard.core.GridFailure
import dev.beaw.hoard.core.GridState
import dev.beaw.hoard.core.GridStatus
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.QueryCheck
import dev.beaw.hoard.core.QueryState
import dev.beaw.hoard.core.SearchView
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

    private fun searched(place: Place, name: String?, scoped: Boolean, everywhere: Boolean, status: GridStatus) = GridState(
        place, name, emptyList(), null, 0uL, 0uL, status, null, null, emptyList(),
        false, false, false, false, 0uL, true, scoped,
        SearchView("x", everywhere || !scoped, QueryCheck(QueryState.GOOD, emptyList())),
    )

    @Test
    fun a_search_that_matches_nothing_says_where_it_looked() {
        val none = GridStatus.Empty(EmptyKind.NoMatches(true))
        assertEquals(
            GridPage.NoMatches(Place.Collection(3), "Anatomy"),
            gridPage(searched(Place.Collection(3), "Anatomy", true, false, none), Place.Collection(3), false, true),
        )
        assertEquals(
            GridPage.NoMatches(Place.Tag(3), "sketch"),
            gridPage(searched(Place.Tag(3), "sketch", true, false, none), Place.Tag(3), false, true),
        )
        assertEquals(
            GridPage.NoMatches(Place.Inbox, null),
            gridPage(searched(Place.Inbox, null, true, false, none), Place.Inbox, false, true),
        )
        // The name is read with the place: until it is, the page waits.
        assertEquals(
            GridPage.Blank,
            gridPage(searched(Place.Tag(3), null, true, false, none), Place.Tag(3), false, true),
        )
    }

    @Test
    fun a_search_of_the_whole_library_that_matches_nothing_names_no_place() {
        val none = GridStatus.Empty(EmptyKind.NoMatches(false))
        val everywhere = GridPage.NoMatches(null, null)
        assertEquals(everywhere, gridPage(searched(Place.Tag(3), "sketch", true, true, none), Place.Tag(3), false, true))
        // A place with no scope is searched everywhere whatever it is.
        assertEquals(everywhere, gridPage(searched(Place.All, null, false, false, none), Place.All, false, true))
        // A refresh that fails over an empty result leaves the same page.
        val failed = GridStatus.Failed(GridFailure.NoAnswer, true)
        assertEquals(everywhere, gridPage(searched(Place.All, null, false, false, failed), Place.All, false, true))
    }
}
