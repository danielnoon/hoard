package dev.beaw.hoard.ui.grid

import dev.beaw.hoard.core.EmptyKind
import dev.beaw.hoard.core.GridFailure
import dev.beaw.hoard.core.GridState
import dev.beaw.hoard.core.GridStatus
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.ShellCollectionKind
import dev.beaw.hoard.core.Tile
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.MemorySecrets
import java.nio.file.Files
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A grid's rules (docs/design/android-screens.md, "A grid's states"), and its logic over
 * the real core with canned HTTP. Nothing waits a fixed time: each test waits for the
 * Flow's next state, and the bound only turns a hang into a failure.
 */
class GridLogicTest {
    private fun state(
        status: GridStatus,
        itemCount: ULong? = null,
        refreshing: Boolean = false,
        mayHaveChanged: Boolean = false,
    ) = GridState(
        Place.All, null, emptyList(), null, 0uL, itemCount, status, null, null, emptyList(),
        false, false, mayHaveChanged, refreshing, 0uL, true, false, null, null, false,
    )

    private val loading = state(GridStatus.Loading)
    private val ready = state(GridStatus.Ready, 5uL)
    private val failed = GridStatus.Failed(GridFailure.NoAnswer, true)

    @Test
    fun a_count_that_is_not_known_is_blank_for_a_second_and_then_a_ring() {
        assertEquals(GridPage.Blank, gridPage(loading, Place.All, countSlow = false, shownSomething = false))
        assertEquals(GridPage.Ring, gridPage(loading, Place.All, countSlow = true, shownSomething = false))
    }

    @Test
    fun a_known_count_is_the_grid_whether_or_not_the_tiles_have_loaded() {
        assertEquals(GridPage.Grid, gridPage(state(GridStatus.Loading, 5uL), Place.All, false, false))
        assertEquals(GridPage.Grid, gridPage(state(GridStatus.Loading, 5uL), Place.Inbox, true, false))
        assertEquals(GridPage.Grid, gridPage(ready, Place.All, false, true))
    }

    @Test
    fun an_empty_place_is_its_own_page() {
        val library = state(GridStatus.Empty(EmptyKind.Library), 0uL)
        val inbox = state(GridStatus.Empty(EmptyKind.Place), 0uL)
        assertEquals(GridPage.EmptyLibrary, gridPage(library, Place.All, false, true))
        assertEquals(GridPage.EmptyInbox, gridPage(inbox, Place.Inbox, false, true))
    }

    @Test
    fun a_failure_with_nothing_shown_is_a_page_and_with_something_shown_leaves_it() {
        assertEquals(
            GridPage.CouldntLoad(GridReason.NoAnswer, true),
            gridPage(state(failed), Place.All, true, shownSomething = false),
        )
        assertEquals(
            GridPage.CouldntLoad(GridReason.Gone, false),
            gridPage(state(GridStatus.Failed(GridFailure.Gone, false)), Place.Inbox, false, false),
        )
        assertEquals(GridPage.Grid, gridPage(state(failed, 5uL), Place.All, false, shownSomething = true))
        assertEquals(GridPage.EmptyInbox, gridPage(state(failed, 0uL), Place.Inbox, false, shownSomething = true))
    }

    private fun placeState(
        place: Place,
        status: GridStatus,
        name: String? = null,
        kind: ShellCollectionKind? = null,
        children: ULong? = 0uL,
        items: ULong? = 0uL,
    ) = GridState(
        place, name, emptyList(), kind, children, items, status, null, null, emptyList(),
        false, false, false, false, 0uL, true, false, null, null, false,
    )

    private val nothing = GridStatus.Empty(EmptyKind.Place)

    @Test
    fun an_empty_collection_says_its_name_and_a_smart_one_says_what_it_matches() {
        assertEquals(
            GridPage.EmptyCollection("Hands"),
            gridPage(placeState(Place.Collection(1), nothing, "Hands", ShellCollectionKind.REGULAR), Place.Collection(1), false, true),
        )
        assertEquals(
            GridPage.EmptySmartCollection,
            gridPage(placeState(Place.Collection(1), nothing, "Hands", ShellCollectionKind.SMART), Place.Collection(1), false, true),
        )
        // A kind this build does not know is read as a collection.
        assertEquals(
            GridPage.EmptyCollection("Hands"),
            gridPage(placeState(Place.Collection(1), nothing, "Hands", ShellCollectionKind.OTHER), Place.Collection(1), false, true),
        )
    }

    @Test
    fun a_tag_nothing_carries_and_the_empty_tops_have_their_pages() {
        assertEquals(GridPage.EmptyTag("sketch"), gridPage(placeState(Place.Tag(2), nothing, "sketch"), Place.Tag(2), false, true))
        assertEquals(GridPage.NoCollections, gridPage(placeState(Place.Collections, nothing), Place.Collections, false, true))
        assertEquals(GridPage.NoTags, gridPage(placeState(Place.Tags, nothing), Place.Tags, false, true))
    }

    @Test
    fun a_name_not_yet_read_waits_for_it() {
        assertEquals(GridPage.Blank, gridPage(placeState(Place.Tag(2), nothing, null), Place.Tag(2), false, true))
        assertEquals(GridPage.Blank, gridPage(placeState(Place.Collection(2), nothing, null), Place.Collection(2), false, true))
    }

    @Test
    fun a_place_failing_after_it_showed_nothing_still_says_so_and_before_it_says_why() {
        val failedGone = GridStatus.Failed(GridFailure.Gone, false)
        assertEquals(
            GridPage.CouldntLoad(GridReason.Gone, false),
            gridPage(placeState(Place.Collection(1), failedGone, null, null, null, null), Place.Collection(1), false, false),
        )
        assertEquals(
            GridPage.CouldntLoad(GridReason.SavedQueryWrong, false),
            gridPage(placeState(Place.Collection(1), GridStatus.Failed(GridFailure.SavedQueryWrong, false)), Place.Collection(1), false, false),
        )
        assertEquals(
            GridPage.EmptyTag("sketch"),
            gridPage(placeState(Place.Tag(2), failed, "sketch"), Place.Tag(2), false, true),
        )
    }

    @Test
    fun a_place_is_a_grid_only_once_both_counts_are_known() {
        val loading = GridStatus.Loading
        assertEquals(GridPage.Blank, gridPage(placeState(Place.Collections, loading, children = null, items = 0uL), Place.Collections, false, false))
        assertEquals(GridPage.Ring, gridPage(placeState(Place.Collections, loading, children = null, items = 0uL), Place.Collections, true, false))
        assertEquals(GridPage.Grid, gridPage(placeState(Place.Collections, loading, children = 4uL, items = 0uL), Place.Collections, false, false))
    }

    @Test
    fun the_count_is_known_only_when_both_counts_are() {
        val loading = GridStatus.Loading
        assertEquals(true, countKnown(placeState(Place.Tag(1), loading, children = 0uL, items = 3uL)))
        // A tag whose items came first, and a collection whose children did: still counting.
        assertEquals(false, countKnown(placeState(Place.Tag(1), loading, children = null, items = 3uL)))
        assertEquals(false, countKnown(placeState(Place.Collection(1), loading, children = 2uL, items = null)))
        assertEquals(GridPage.Ring, gridPage(placeState(Place.Tag(1), loading, children = null, items = 3uL), Place.Tag(1), true, false))
    }

    @Test
    fun every_failure_has_a_reason() {
        assertEquals(GridReason.NoAnswer, reasonOf(GridFailure.NoAnswer))
        assertEquals(GridReason.Gone, reasonOf(GridFailure.Gone))
        assertEquals(GridReason.NotAllowed, reasonOf(GridFailure.NotAllowed))
        assertEquals(GridReason.DeviceRevoked, reasonOf(GridFailure.DeviceRevoked))
        assertEquals(GridReason.SavedQueryWrong, reasonOf(GridFailure.SavedQueryWrong))
        assertEquals(GridReason.Failed, reasonOf(GridFailure.Refused(500u, "no")))
        assertEquals(GridReason.Failed, reasonOf(GridFailure.Failed("no")))
    }

    @Test
    fun another_devices_change_reloads_at_the_top_and_shows_the_pill_scrolled_down() {
        assertEquals(NewItems.None, newItemsAction(mayHaveChanged = false, atTop = true))
        assertEquals(NewItems.None, newItemsAction(mayHaveChanged = false, atTop = false))
        assertEquals(NewItems.ReloadQuietly, newItemsAction(mayHaveChanged = true, atTop = true))
        assertEquals(NewItems.ShowPill, newItemsAction(mayHaveChanged = true, atTop = false))
        // With a viewer open nothing moves and nothing is offered.
        assertEquals(NewItems.None, newItemsAction(true, atTop = true, viewerOpen = true))
        assertEquals(NewItems.None, newItemsAction(true, atTop = false, viewerOpen = true))
    }

    @Test
    fun a_flag_reloads_quietly_once_and_scrolling_back_to_the_top_reloads() {
        val rule = NewItemsRule()
        // Scrolled down: the pill; back at the top: one reload.
        assertEquals(NewItems.ShowPill, rule.next(true, atTop = false))
        assertEquals(NewItems.ReloadQuietly, rule.next(true, atTop = true))
        // The states queued before the reload still carry the flag: no second reload.
        assertEquals(NewItems.None, rule.next(true, atTop = true))
        assertEquals(NewItems.ShowPill, rule.next(true, atTop = false))
        // A state without the flag, then a new flag, reloads again.
        assertEquals(NewItems.None, rule.next(false, atTop = true))
        assertEquals(NewItems.ReloadQuietly, rule.next(true, atTop = true))
    }

    // --- Over the real core ---

    private val http = CannedHttp()
    private val scope = CoroutineScope(Dispatchers.Default)
    private val core = HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-grid-test").toString(), null)
    private val logics = mutableListOf<GridLogic>()

    @After
    fun stop() {
        // The watchers unwatch as they cancel, before the models are closed.
        runBlocking { scope.coroutineContext[kotlinx.coroutines.Job]!!.let { it.cancel(); it.join() } }
        logics.forEach { it.close() }
    }

    private fun items(total: Int, shown: Int = total) =
        """{"total":$total,"offset":0,"sort":"added:desc","default_sort":"added:desc","until":9,"items":[""" +
            (1..shown).joinToString(",") {
                """{"id":"00000000-0000-0000-0000-${it.toString().padStart(12, '0')}","kind":"image","title":"item $it",""" +
                    """"file_name":null,"duration_ms":null,"file":"b3:${"0".repeat(64)}","page_count":1,"sort_value":null}"""
            } + "]}"

    private fun pair() = runBlocking { core.pair(PAIRING, "Phone") }

    private fun logic(place: Place = Place.All, slowAfter: suspend () -> Unit = { CompletableDeferred<Unit>().await() }) =
        GridLogic(core, place, 0, slowAfter).also { logics.add(it) }

    private fun <T> within(block: suspend () -> T): T = runBlocking { withTimeout(30.seconds) { block() } }

    /** The latest of the one collection of the logic's views, which remembers what was shown. */
    private fun collect(logic: GridLogic): StateFlow<GridView?> {
        val latest = MutableStateFlow<GridView?>(null)
        scope.launch { logic.views().collect { latest.value = it } }
        return latest
    }

    @Test
    fun a_place_with_items_is_the_grid_and_its_tiles_load_when_shown() {
        http.extra["/api/places/all/items"] = items(3)
        pair()
        val logic = logic()
        logic.show(0, 3)
        val view = within { logic.views().first { it.state.status == GridStatus.Ready } }
        assertEquals(GridPage.Grid, view.page)
        assertTrue(view.shownSomething)
        assertEquals(3uL, view.state.itemCount)
        within {
            logic.views().first { v -> logic.tiles(0, 3).all { it is Tile.Item } }
        }
        val tiles = logic.tiles(0, 5)
        assertEquals(3, tiles.size)
        assertEquals("item 1", ((tiles[0]) as Tile.Item).item.title)
    }

    @Test
    fun an_empty_library_and_an_empty_inbox_are_their_own_pages() {
        http.extra["/api/places/all/items"] = items(0)
        http.extra["/api/places/inbox/items"] = items(0)
        pair()
        val all = logic(Place.All)
        val inbox = logic(Place.Inbox)
        // The items read may answer before the fields: wait for the page itself.
        within { all.views().first { it.page == GridPage.EmptyLibrary } }
        within { inbox.views().first { it.page == GridPage.EmptyInbox } }
    }

    @Test
    fun a_count_still_out_is_blank_then_a_ring_after_the_slow_signal_then_the_grid() {
        http.extra["/api/places/all/items"] = items(2)
        http.holdPath = "/api/places/all/items"
        pair()
        val slow = CompletableDeferred<Unit>()
        val logic = logic { slow.await() }
        val latest = collect(logic)
        within { http.reached.await() }
        assertEquals(GridPage.Blank, within { latest.filterNotNull().first() }.page)
        slow.complete(Unit)
        within { latest.first { it?.page == GridPage.Ring } }
        http.release.complete(Unit)
        within { latest.first { it?.page == GridPage.Grid } }
    }

    @Test
    fun the_ring_waits_its_second_again_each_time_the_count_starts_over() {
        pair()
        http.down = true
        // The first read can fail before the logic sees it loading, so its second may or may
        // not have started; only the seconds from Try again on wait at the gate.
        val held = java.util.concurrent.atomic.AtomicBoolean(false)
        val gate = CompletableDeferred<Unit>()
        val logic = logic { if (held.get()) gate.await() }
        val latest = collect(logic)
        within { latest.first { it?.page is GridPage.CouldntLoad } }
        // Try again: a count with none starts over, and its second with it.
        held.set(true)
        http.down = false
        http.extra["/api/places/all/items"] = items(2)
        http.holdPath = "/api/places/all/items"
        logic.reload()
        within { http.reached.await() }
        within { latest.first { it?.page == GridPage.Blank } }
        // The ring comes only once the second that started over has passed.
        gate.complete(Unit)
        within { latest.first { it?.page == GridPage.Ring } }
        http.release.complete(Unit)
        within { latest.first { it?.page == GridPage.Grid } }
    }

    @Test
    fun a_refresh_is_running_from_the_call_until_its_reads_answer_and_a_quiet_reload_is_not() {
        http.extra["/api/places/all/items"] = items(2)
        pair()
        val logic = logic()
        logic.show(0, 2)
        val latest = collect(logic)
        within { latest.first { it?.state?.status == GridStatus.Ready } }
        http.holdPath = "/api/places/all/items"
        logic.reload()
        within { http.reached.await() }
        assertFalse(logic.refreshRunning())
        assertFalse(within { latest.first { it?.state?.refreshing == true } }!!.pulling)
        http.release.complete(Unit)
        within { latest.first { it?.state?.refreshing == false } }
    }

    @Test
    fun a_flag_that_is_gone_after_a_quiet_reload_lets_the_next_flag_reload() {
        val rule = NewItemsRule()
        assertEquals(NewItems.ReloadQuietly, rule.next(true, atTop = true))
        // The reload cleared the flag before any state without it was seen.
        rule.reset()
        assertEquals(NewItems.ReloadQuietly, rule.next(true, atTop = true))
    }

    @Test
    fun a_first_read_that_fails_is_a_page_that_can_try_again() {
        pair()
        http.down = true
        val logic = logic()
        val view = within { logic.views().first { it.state.status is GridStatus.Failed } }
        assertEquals(GridPage.CouldntLoad(GridReason.NoAnswer, true), view.page)
        assertFalse(view.shownSomething)
        // Try again: the library answers now.
        http.down = false
        http.extra["/api/places/all/items"] = items(2)
        logic.reload()
        assertEquals(GridPage.Grid, within { logic.views().first { it.page == GridPage.Grid } }.page)
    }

    @Test
    fun a_refresh_that_fails_keeps_the_grid_and_is_reported_once() {
        http.extra["/api/places/all/items"] = items(2)
        pair()
        val logic = logic()
        logic.show(0, 2)
        val latest = collect(logic)
        within { latest.first { it?.state?.status == GridStatus.Ready } }
        http.down = true
        logic.refresh()
        assertEquals(RefreshFailed(GridReason.NoAnswer), within { logic.failures.first() })
        val after = within { latest.first { it?.state?.status is GridStatus.Failed && !it.state.refreshing } }!!
        // What was shown stays.
        assertEquals(GridPage.Grid, after.page)
        assertTrue(after.shownSomething)
        assertEquals(2uL, after.state.itemCount)
    }

    private companion object {
        val PAIRING = dev.beaw.hoard.testing.PAIRING_LINK
    }
}
