package dev.beaw.hoard.ui.grid

import dev.beaw.hoard.R
import dev.beaw.hoard.core.GridOrder
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.SortField
import dev.beaw.hoard.core.SortKind
import dev.beaw.hoard.core.SortValue
import dev.beaw.hoard.core.Tile
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.MemorySecrets
import java.nio.file.Files
import java.time.ZoneId
import java.util.Locale
import kotlin.random.Random
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The view options' rules (docs/design/android-screens.md, "View options" and "The scroll
 * handle"), and the order over the real core with canned HTTP. Nothing waits a fixed time.
 */
class ViewOptionsTest {
    private fun field(key: String, kind: SortKind, name: String? = null) = SortField(key, name, kind)

    // --- The sorts ---

    @Test
    fun every_built_in_key_the_core_gives_has_its_name_in_the_catalog() {
        val http = CannedHttp()
        http.extra["/api/fields"] = "[]"
        val core = HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-view-test").toString(), null)
        runBlocking { core.pair(dev.beaw.hoard.testing.PAIRING_LINK, "Phone") }
        val logic = GridLogic(core, Place.All, 0) { CompletableDeferred<Unit>().await() }
        try {
            val sortable = runBlocking {
                withTimeout(30.seconds) { logic.views().first { it.state.sortable.isNotEmpty() } }
            }.state.sortable
            assertEquals(17, sortable.size)
            for (field in sortable) {
                assertTrue("${field.key} has no name", sortName(field) is SortLabel.Catalog)
            }
        } finally {
            logic.close()
        }
    }

    @Test
    fun a_custom_field_is_named_by_its_name_and_a_key_this_build_does_not_know_by_itself() {
        assertEquals(SortLabel.Text("Mood"), sortName(field("mood", SortKind.CHOICE, "Mood")))
        assertEquals(SortLabel.Text("novelty"), sortName(field("novelty", SortKind.OTHER)))
        assertEquals(SortLabel.Catalog(R.string.sort_added_by), sortName(field("added_by", SortKind.USER)))
    }

    @Test
    fun the_options_are_the_cores_list_then_random_and_the_collections_own_order_comes_first() {
        val title = field("title", SortKind.TEXT)
        val mood = field("mood", SortKind.CHOICE, "Mood")
        assertEquals(
            listOf(SortOption.Field(title), SortOption.Field(mood), SortOption.Random),
            sortOptions(listOf(title, mood), ownOrder = false),
        )
        assertEquals(SortOption.OwnOrder, sortOptions(listOf(title), ownOrder = true).first())
    }

    @Test
    fun the_option_in_force_is_read_from_the_order() {
        val title = SortOption.Field(field("title", SortKind.TEXT))
        assertTrue(isChosen(title, GridOrder.Field("TITLE", false)))
        assertTrue(!isChosen(title, GridOrder.Field("date", false)))
        assertTrue(isChosen(SortOption.Random, GridOrder.Random(4u)))
        assertTrue(isChosen(SortOption.OwnOrder, GridOrder.Collection))
        assertTrue(!isChosen(SortOption.OwnOrder, null))
    }

    // --- Directions ---

    @Test
    fun a_direction_is_worded_for_the_kind() {
        assertEquals(
            listOf(Direction(R.string.direction_newest_first, true), Direction(R.string.direction_oldest_first, false)),
            directionsFor(SortKind.DATE),
        )
        assertEquals(
            listOf(Direction(R.string.direction_a_to_z, false), Direction(R.string.direction_z_to_a, true)),
            directionsFor(SortKind.TEXT),
        )
        assertEquals(
            listOf(Direction(R.string.direction_highest_first, true), Direction(R.string.direction_lowest_first, false)),
            directionsFor(SortKind.NUMBER),
        )
        assertEquals(
            listOf(Direction(R.string.direction_largest_first, true), Direction(R.string.direction_smallest_first, false)),
            directionsFor(SortKind.SIZE),
        )
        for (kind in listOf(SortKind.URL, SortKind.CHOICE, SortKind.YES_NO, SortKind.USER, SortKind.KIND, SortKind.DURATION, SortKind.OTHER)) {
            assertEquals(
                "for $kind",
                listOf(Direction(R.string.direction_ascending, false), Direction(R.string.direction_descending, true)),
                directionsFor(kind),
            )
        }
    }

    @Test
    fun a_new_field_starts_in_its_kinds_first_direction() {
        assertTrue(firstDirection(SortKind.DATE))
        assertTrue(firstDirection(SortKind.NUMBER))
        assertTrue(firstDirection(SortKind.SIZE))
        assertTrue(!firstDirection(SortKind.TEXT))
        assertTrue(!firstDirection(SortKind.OTHER))
    }

    @Test
    fun choosing_a_field_starts_in_its_first_direction_and_choosing_the_one_in_force_changes_nothing() {
        val date = SortOption.Field(field("date", SortKind.DATE))
        val title = SortOption.Field(field("title", SortKind.TEXT))
        val current = GridOrder.Field("title", true)
        assertEquals(GridOrder.Field("date", true), orderOnChoosing(date, current, Random(1)))
        assertEquals(GridOrder.Field("title", false), orderOnChoosing(title, GridOrder.Field("date", true), Random(1)))
        assertNull(orderOnChoosing(title, current, Random(1)))
        assertEquals(GridOrder.Collection, orderOnChoosing(SortOption.OwnOrder, current, Random(1)))
        assertNull(orderOnChoosing(SortOption.OwnOrder, GridOrder.Collection, Random(1)))
        assertTrue(orderOnChoosing(SortOption.Random, current, Random(1)) is GridOrder.Random)
        assertNull(orderOnChoosing(SortOption.Random, GridOrder.Random(3u), Random(1)))
    }

    @Test
    fun a_direction_keeps_the_field_and_a_shuffle_sets_a_new_seed() {
        val title = field("title", SortKind.TEXT)
        assertEquals(GridOrder.Field("title", true), orderFor(title, descending = true))
        val random = Random(7)
        val first = shuffled(null, random)
        val second = shuffled(first, random)
        assertNotEquals(first, second)
        // Even a source that repeats the seed in force gives another.
        assertEquals(GridOrder.Random(6u), shuffled(GridOrder.Random(5u), constant(5)))
    }

    private fun constant(first: Int): Random = object : Random() {
        private var calls = 0
        override fun nextBits(bitCount: Int): Int = if (calls++ == 0) first else first + 1
    }

    // --- The handle's geometry ---

    @Test
    fun a_grid_that_fits_has_no_handle() {
        assertNull(handleGeometry(viewport = 1000f, content = 1000f, offset = 0f, minPx = 100f))
        assertNull(handleGeometry(viewport = 1000f, content = 800f, offset = 0f, minPx = 100f))
        assertNull(handleGeometry(viewport = 0f, content = 800f, offset = 0f, minPx = 100f))
    }

    @Test
    fun the_handle_is_as_long_as_the_part_in_view_but_not_under_the_least() {
        // Half the grid in view: half the track.
        assertEquals(500f, handleGeometry(1000f, 2000f, 0f, 100f)!!.length, 0.001f)
        // A tenth in view would be 100; 1/100th is held to the least.
        assertEquals(100f, handleGeometry(1000f, 100000f, 0f, 100f)!!.length, 0.001f)
        // The least never exceeds the track.
        assertEquals(60f, handleGeometry(60f, 100000f, 0f, 100f)!!.length, 0.001f)
    }

    @Test
    fun the_handle_moves_along_the_track_with_the_offset() {
        val top = handleGeometry(1000f, 2000f, 0f, 100f)!!
        val middle = handleGeometry(1000f, 2000f, 500f, 100f)!!
        val end = handleGeometry(1000f, 2000f, 1000f, 100f)!!
        assertEquals(0f, top.top, 0.001f)
        assertEquals(250f, middle.top, 0.001f)
        assertEquals(500f, end.top, 0.001f)
        // An offset past either end (an overscroll) stays on the track.
        assertEquals(0f, handleGeometry(1000f, 2000f, -50f, 100f)!!.top, 0.001f)
        assertEquals(500f, handleGeometry(1000f, 2000f, 1200f, 100f)!!.top, 0.001f)
    }

    @Test
    fun a_drag_moves_the_fraction_by_the_distance_over_the_track_the_handle_can_travel() {
        assertEquals(0.25f, draggedFraction(0f, 125f, viewport = 1000f, length = 500f), 0.001f)
        assertEquals(1f, draggedFraction(0.9f, 5000f, 1000f, 500f), 0.001f)
        assertEquals(0f, draggedFraction(0.1f, -5000f, 1000f, 500f), 0.001f)
        // No room to travel: the fraction stays.
        assertEquals(0.4f, draggedFraction(0.4f, 50f, 100f, 100f), 0.001f)
    }

    @Test
    fun a_fraction_is_a_position_from_the_first_to_the_last() {
        assertEquals(0, positionAt(0f, 100))
        assertEquals(99, positionAt(1f, 100))
        assertEquals(50, positionAt(0.5f, 100))
        assertEquals(0, positionAt(0.7f, 1))
        assertEquals(0, positionAt(0.7f, 0))
        assertEquals(99, positionAt(2f, 100))
        assertEquals(0, positionAt(-1f, 100))
    }

    @Test
    fun the_grid_measured_is_every_lazy_item_in_its_rows() {
        // 5 folder tiles over 3 columns: two rows, the filler in the second; 7 items: three rows.
        assertEquals(5, rowsOf(children = 5, items = 7, columns = 3))
        assertEquals(0, rowsOf(0, 0, 3))
        assertEquals(3, rowsOf(0, 7, 3))
        assertEquals(1, rowsOf(3, 0, 3))
        // Rows of lazy items: folders, the filler (in the last folder row), then items.
        assertEquals(0, lazyRow(0, children = 5, columns = 3))
        assertEquals(1, lazyRow(4, 5, 3))
        assertEquals(1, lazyRow(5, 5, 3))
        assertEquals(2, lazyRow(6, 5, 3))
        assertEquals(2, lazyRow(8, 5, 3))
        assertEquals(3, lazyRow(9, 5, 3))
        // Without a filler the items begin on the next row.
        assertEquals(1, lazyRow(3, children = 3, columns = 3))
    }

    @Test
    fun the_content_is_its_rows_with_the_gaps_and_the_padding() {
        assertEquals(0f, contentHeight(0, 100f, 3f, 50f), 0.001f)
        assertEquals(562f, contentHeight(5, 100f, 3f, 50f), 0.001f)
        assertEquals(100f + 50f, contentHeight(1, 100f, 3f, 50f), 0.001f)
    }

    // --- The fade ---

    @Test
    fun the_handle_shows_at_once_and_goes_a_while_after_the_activity_stops() {
        val waits = mutableListOf<Long>()
        val gate = CompletableDeferred<Unit>()
        val shown = runBlocking {
            withTimeout(30.seconds) {
                flowOf(true, false).shownWhileActive(1500) { waits.add(it); gate.complete(Unit) }.toList()
            }
        }
        assertEquals(listOf(true, false), shown)
        assertEquals(listOf(1500L), waits)
    }

    @Test
    fun activity_that_returns_before_the_wait_is_over_keeps_the_handle() {
        val release = CompletableDeferred<Unit>()
        val shown = runBlocking {
            withTimeout(30.seconds) {
                kotlinx.coroutines.flow.flow {
                    emit(true)
                    emit(false)
                    // Back before the wait ends: the handle never went.
                    emit(true)
                    release.complete(Unit)
                    emit(false)
                }.shownWhileActive(1500) { if (!release.isCompleted) release.await() }.toList()
            }
        }
        assertEquals(listOf(true, false), shown)
    }

    // --- The label ---

    private val utc = ZoneId.of("UTC")

    private fun ms(text: String) = java.time.Instant.parse(text).toEpochMilli()

    @Test
    fun a_date_order_says_the_month_and_year_in_the_devices_zone() {
        val value = SortValue.Integer(ms("2026-03-15T12:00:00Z"))
        assertEquals("March 2026", handleLabel(LabelKind.Date, value, utc, Locale.US))
        // Late on the 31st in UTC is the next month for a phone east of it.
        val late = SortValue.Integer(ms("2026-03-31T23:30:00Z"))
        assertEquals("March 2026", handleLabel(LabelKind.Date, late, utc, Locale.US))
        assertEquals("April 2026", handleLabel(LabelKind.Date, late, ZoneId.of("Pacific/Auckland"), Locale.US))
        assertEquals("mars 2026", handleLabel(LabelKind.Date, value, utc, Locale.FRANCE))
    }

    @Test
    fun a_title_order_says_the_first_letter_uppercased_as_one_grapheme() {
        assertEquals("A", handleLabel(LabelKind.Title, SortValue.Text("apple"), utc, Locale.US))
        assertEquals("É", handleLabel(LabelKind.Title, SortValue.Text("édith"), utc, Locale.US))
        // An e with a combining accent is one letter, kept as written.
        assertEquals("E\u0301", handleLabel(LabelKind.Title, SortValue.Text("e\u0301dith"), utc, Locale.US))
        assertEquals("😀", handleLabel(LabelKind.Title, SortValue.Text("😀 smile"), utc, Locale.US))
        assertEquals("7", handleLabel(LabelKind.Title, SortValue.Text("7 days"), utc, Locale.US))
        assertNull(handleLabel(LabelKind.Title, SortValue.Text(""), utc, Locale.US))
    }

    @Test
    fun the_other_orders_and_a_missing_value_say_nothing() {
        assertNull(handleLabel(LabelKind.None, SortValue.Integer(5), utc, Locale.US))
        assertNull(handleLabel(LabelKind.Date, null, utc, Locale.US))
        assertNull(handleLabel(LabelKind.Title, null, utc, Locale.US))
        assertNull(handleLabel(LabelKind.Date, SortValue.Text("x"), utc, Locale.US))
    }

    @Test
    fun the_label_follows_the_order_by_a_date_or_by_the_title() {
        val sortable = listOf(
            field("title", SortKind.TEXT), field("date", SortKind.DATE),
            field("mood", SortKind.DATE, "Taken"), field("rating", SortKind.NUMBER),
        )
        assertEquals(LabelKind.Title, labelKind(GridOrder.Field("title", false), sortable))
        assertEquals(LabelKind.Date, labelKind(GridOrder.Field("date", true), sortable))
        assertEquals(LabelKind.Date, labelKind(GridOrder.Field("mood", true), sortable))
        assertEquals(LabelKind.None, labelKind(GridOrder.Field("rating", true), sortable))
        assertEquals(LabelKind.None, labelKind(GridOrder.Random(1u), sortable))
        assertEquals(LabelKind.None, labelKind(GridOrder.Collection, sortable))
        assertEquals(LabelKind.None, labelKind(null, sortable))
    }

    private fun item(value: SortValue?) = Tile.Item(
        dev.beaw.hoard.core.GridItem("1", dev.beaw.hoard.core.ItemKind.IMAGE, "t", null, 1u, null, value),
    )

    @Test
    fun the_label_is_the_top_items_and_keeps_its_last_text_until_that_position_loads() {
        val title = LabelKind.Title
        val apple = item(SortValue.Text("apple"))
        assertEquals("A", labelAt(title, position = 7, children = 2, tile = apple, utc, Locale.US, last = null))
        // The position has not loaded: the last text stays.
        assertEquals("A", labelAt(title, 900, 2, Tile.Waiting, utc, Locale.US, last = "A"))
        assertNull(labelAt(title, 900, 2, Tile.Waiting, utc, Locale.US, last = null))
        // Folder tiles at the top: nothing, whatever was said before.
        assertNull(labelAt(title, 1, 2, Tile.Waiting, utc, Locale.US, last = "A"))
        // An order with no label says nothing.
        assertNull(labelAt(LabelKind.None, 7, 2, apple, utc, Locale.US, last = "A"))
        // A loaded item with no value says nothing.
        assertNull(labelAt(title, 7, 2, item(null), utc, Locale.US, last = "A"))
    }

    // --- The order over the core ---

    private val http = CannedHttp()
    private val core = HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-order-test").toString(), null)
    private val logics = mutableListOf<GridLogic>()

    @After
    fun stop() {
        logics.forEach { it.close() }
    }

    @Test
    fun setting_the_order_reads_the_place_again_with_the_sort() {
        http.extra["/api/places/all/items"] =
            """{"total":1,"offset":0,"sort":"added:desc","default_sort":"added:desc","until":9,"items":[""" +
            """{"id":"00000000-0000-0000-0000-000000000001","kind":"image","title":"item","file_name":null,""" +
            """"duration_ms":null,"file":null,"page_count":1,"sort_value":null}]}"""
        runBlocking { core.pair(dev.beaw.hoard.testing.PAIRING_LINK, "Phone") }
        val logic = GridLogic(core, Place.All, 0) { CompletableDeferred<Unit>().await() }.also { logics.add(it) }
        runBlocking { withTimeout(30.seconds) { logic.views().first { it.state.status == dev.beaw.hoard.core.GridStatus.Ready } } }
        http.holdPath = "/api/places/all/items"
        assertTrue(logic.setOrder(GridOrder.Field("title", false)))
        runBlocking { withTimeout(30.seconds) { http.reached.await() } }
        assertTrue(http.paths.last().contains("sort=title"))
        val order = runBlocking { withTimeout(30.seconds) { logic.views().first { it.state.order != null } } }.state.order
        assertEquals(GridOrder.Field("title", false), order)
        http.release.complete(Unit)
    }

    @Test
    fun an_order_the_place_does_not_offer_is_refused_and_changes_nothing() {
        runBlocking { core.pair(dev.beaw.hoard.testing.PAIRING_LINK, "Phone") }
        val logic = GridLogic(core, Place.All, 0) { CompletableDeferred<Unit>().await() }.also { logics.add(it) }
        assertTrue(!logic.setOrder(GridOrder.Collection))
    }
}
