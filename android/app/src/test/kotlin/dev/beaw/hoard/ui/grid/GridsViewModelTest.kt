package dev.beaw.hoard.ui.grid

import dev.beaw.hoard.core.Tile
import dev.beaw.hoard.ui.asked
import dev.beaw.hoard.core.ConnectionEnd
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.ShellConnection
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.PAIRING_LINK
import dev.beaw.hoard.testing.MemorySecrets
import java.nio.file.Files
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/** The grids' registry: when it starts over, and what it keeps. */
class GridsViewModelTest {
    private val http = CannedHttp()
    private val core = HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-grids-test").toString(), null)
    private val scope = CoroutineScope(Dispatchers.Default)
    private val grids = GridsViewModel(core, scope)
    private val ended = ShellConnection.Ended(ConnectionEnd.DeviceRevoked)

    @Test
    fun it_starts_over_when_only_connecting_is_seen_after_ended() {
        grids.follow("a", ShellConnection.Connected)
        grids.follow("a", ended)
        assertEquals(0, grids.generation)
        // The frame was off screen while pairing: it sees Connecting only.
        grids.follow("a", ShellConnection.Connecting)
        assertEquals(1, grids.generation)
        grids.follow("a", ShellConnection.Connected)
        assertEquals(1, grids.generation)
    }

    @Test
    fun closing_every_grid_forgets_the_connection_seen_so_what_follows_starts_as_new() {
        grids.follow("a", ShellConnection.Connected)
        grids.follow("a", ended)
        // Library left the back stack (the device was revoked, then paired again).
        grids.closeAll()
        grids.follow("a", ShellConnection.Connecting)
        assertEquals(0, grids.generation)
    }

    @Test
    fun another_library_or_a_first_sighting_does_not_start_over() {
        grids.follow("a", ShellConnection.Connecting)
        assertEquals(0, grids.generation)
        grids.follow("a", ended)
        grids.follow("b", ShellConnection.Connected)
        assertEquals(0, grids.generation)
    }

    @Test
    fun starting_over_keeps_the_places_retained() {
        val places = setOf<Place>(Place.All, Place.Collection(3))
        grids.retain(places)
        grids.startOver()
        assertEquals(places, grids.kept)
        assertEquals(1, grids.generation)
    }

    @After
    fun stop() {
        scope.cancel()
        grids.startOver()
    }

    private fun paired() {
        runBlocking { core.pair(PAIRING_LINK, "Phone") }
    }

    /** Whether [holder] was closed: a closed grid takes no search. */
    private fun closed(holder: GridHolder) = !holder.logic.setSearch("x", false)

    @Test
    fun a_new_search_has_its_own_increasing_id_and_stays_open_while_it_is_pending() {
        paired()
        val (first, one) = grids.searchHolder("lib", Place.All, "red", false)!!
        val (second, two) = grids.searchHolder("lib", Place.All, "blue", true)!!
        assertTrue(second > first)
        // A stack that holds neither does not close what typing has begun.
        grids.retain(emptySet(), emptySet())
        assertFalse(closed(one))
        assertFalse(closed(two))
        grids.discard(first)
        assertTrue(closed(one))
        assertFalse(closed(two))
    }

    @Test
    fun a_search_set_to_its_text_counts_the_librarys_answer() {
        paired()
        val (_, holder) = grids.searchHolder("lib", Place.All, "red", false)!!
        val state = runBlocking { withTimeout(30.seconds) { holder.logic.states().first { it.search != null } } }
        assertEquals("red", state.search!!.text)
        assertEquals(holder.searchId, grids.searchHolderFor("lib", holder.searchId!!, Place.All, "red", false)!!.searchId)
    }

    @Test
    fun an_accepted_search_closes_when_it_leaves_the_stacks_unless_a_page_draws_it() {
        paired()
        val (id, holder) = grids.searchHolder("lib", Place.All, "red", false)!!
        grids.accept(id)
        grids.retain(emptySet(), setOf(id))
        assertFalse(closed(holder))
        grids.attach(holder)
        grids.retain(emptySet(), emptySet())
        assertFalse(closed(holder))
        grids.release(holder)
        assertTrue(closed(holder))
    }

    @Test
    fun a_search_is_made_again_for_its_id_with_the_same_search_after_starting_over() {
        paired()
        val (id, holder) = grids.searchHolder("lib", Place.All, "red", false)!!
        grids.accept(id)
        grids.retain(emptySet(), setOf(id))
        assertSame(holder, grids.searchHolderFor("lib", id, Place.All, "red", false))
        grids.startOver()
        assertTrue(closed(holder))
        val again = grids.searchHolderFor("lib", id, Place.All, "red", false)!!
        assertNotSame(holder, again)
        assertEquals("red", runBlocking { withTimeout(30.seconds) { again.logic.states().first { it.search != null } } }.search!!.text)
    }

    @Test
    fun a_restored_id_is_not_given_again() {
        paired()
        val restored = grids.searchHolderFor("lib", 7, Place.All, "red", true)!!
        assertEquals(7L, restored.searchId)
        val (next, _) = grids.searchHolder("lib", Place.All, "blue", false)!!
        assertTrue(next > 7)
    }

    @Test
    fun a_place_that_cannot_be_searched_has_no_search_holder() {
        paired()
        assertNull(grids.searchHolder("lib", Place.Trash, "red", false))
    }

    /** Whether the states of [holder] end, as they do when its grid is closed. */
    private fun ends(holder: GridHolder): Boolean = runBlocking {
        withTimeout(30.seconds) { holder.logic.states().collect { }; true }
    }

    @Test
    fun a_pending_searchs_states_end_when_its_grid_is_discarded_or_started_over_or_closed_with_the_library() {
        paired()
        val (first, discarded) = grids.searchHolder("lib", Place.All, "red", false)!!
        val (_, over) = grids.searchHolder("lib", Place.All, "blue", false)!!
        grids.discard(first)
        assertTrue(ends(discarded))
        grids.startOver()
        assertTrue(ends(over))
        val (_, other) = grids.searchHolder("lib", Place.All, "green", false)!!
        grids.holder("elsewhere", Place.All, 0)
        assertTrue(ends(other))
    }

    @Test
    fun a_search_answer_is_accepted_only_while_its_grid_is_open() {
        paired()
        val (kept, _) = grids.searchHolder("lib", Place.All, "red", false)!!
        assertTrue(grids.accept(kept))
        val (gone, _) = grids.searchHolder("lib", Place.All, "blue", false)!!
        grids.startOver()
        assertFalse(grids.accept(gone))
        val (other, _) = grids.searchHolder("lib", Place.All, "green", false)!!
        grids.holder("elsewhere", Place.All, 0)
        assertFalse(grids.accept(other))
    }

    @Test
    fun a_page_over_a_viewer_has_a_grid_of_its_own_though_the_library_draws_the_same_place() {
        paired()
        val library = grids.holder("lib", Place.All, 0)!!
        val over = grids.overHolder("lib", "3:all", Place.All, 0)!!
        val another = grids.overHolder("lib", "5:all", Place.All, 0)!!
        assertNotSame(library, over)
        assertNotSame(over, another)
        assertSame(over, grids.overHolder("lib", "3:all", Place.All, 0))
        assertNotSame(library.listState, over.listState)
    }

    @Test
    fun a_page_over_a_viewer_keeps_its_grid_while_it_is_on_the_stack_even_when_no_page_draws_it() {
        paired()
        val over = grids.overHolder("lib", "3:all", Place.All, 0)!!
        grids.attach(over)
        grids.retainOver(setOf("3:all"))
        // A page over it covers it: it stops drawing the grid.
        grids.release(over)
        assertFalse(closed(over))
        assertSame(over, grids.overHolder("lib", "3:all", Place.All, 0))
        // Popped: closed once nothing draws it.
        grids.attach(over)
        grids.retainOver(emptySet())
        assertFalse(closed(over))
        grids.release(over)
        assertTrue(closed(over))
    }

    @Test
    fun a_page_over_a_viewer_opens_where_it_was_when_its_grid_is_made_again() {
        paired()
        val over = grids.overHolder("lib", "3:all", Place.All, 7)!!
        assertEquals(7, over.firstPosition())
        grids.retainOver(setOf("3:all"))
        grids.startOver()
        assertTrue(closed(over))
        assertEquals(7, grids.overHolder("lib", "3:all", Place.All, 0)!!.firstPosition())
    }

    @Test
    fun a_grid_counts_each_time_its_thumbnails_are_given_without_the_token() {
        http.extra["/api/places/all/items"] =
            """{"total":1,"offset":0,"sort":"added:desc","default_sort":"added:desc","until":9,"items":[""" +
                """{"id":"00000000-0000-0000-0000-000000000001","kind":"image","title":"one","file_name":null,""" +
                """"duration_ms":null,"file":"b3:${"0".repeat(64)}","page_count":1,"sort_value":null}]}"""
        http.streamUp = true
        paired()
        val holder = grids.holder("lib", Place.All, 0)!!
        holder.logic.show(0, 10)
        fun thumbnail() = (holder.logic.tiles(0, 1).firstOrNull() as? Tile.Item)?.item?.thumbnail?.small?.asked()
        // The holder has seen the token, not only the core given it.
        waitFor { holder.hadToken }
        val before = holder.tokenless
        // The network changed: while an address is chosen the core gives the request without the token.
        http.holdPath = "/api/prove"
        core.networkChanged()
        waitFor { holder.tokenless > before }
        http.release.complete(Unit)
        waitFor { thumbnail()?.authorized == true }
    }

    private fun waitFor(condition: () -> Boolean) = runBlocking {
        withTimeout(30.seconds) { while (!condition()) yield() }
    }
}
