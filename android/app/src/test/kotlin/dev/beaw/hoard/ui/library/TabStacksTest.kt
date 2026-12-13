package dev.beaw.hoard.ui.library

import dev.beaw.hoard.core.PathStep
import dev.beaw.hoard.core.Place
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The places' back stacks (docs/design/android-screens.md, "The top level", "Back" and "Opening the app"). */
class TabStacksTest {
    private val c1 = Place.Collection(1)
    private val c2 = Place.Collection(2)
    private val c3 = Place.Collection(3)

    private fun threeDeep() = TabStacks.fresh().tap(PlaceTab.Collections).stacks.open(c1).open(c2).open(c3)

    @Test
    fun it_starts_at_all_with_every_stack_at_its_top() {
        val s = TabStacks.fresh()
        assertEquals(Place.All, s.shown)
        for (tab in PlaceTab.entries) assertEquals(listOf(placeOf(tab)), s.stacks.getValue(tab))
    }

    @Test
    fun opening_pushes_on_the_shown_tab_and_not_twice() {
        val s = TabStacks.fresh().tap(PlaceTab.Collections).stacks.open(c1)
        assertEquals(c1, s.shown)
        assertEquals(s, s.open(c1))
        assertEquals(listOf(Place.Collections, c1), s.stack)
    }

    @Test
    fun a_place_already_deeper_on_the_stack_is_returned_to_and_not_stacked_twice() {
        val s = threeDeep()
        assertEquals(listOf(Place.Collections, c1), s.open(c1).stack)
        assertEquals(listOf(Place.Collections, c1, c2), s.open(c2).stack)
        assertEquals(listOf(Place.Collections), s.open(Place.Collections).stack)
        assertEquals(s, s.open(c3))
    }

    @Test
    fun back_from_the_top_page_goes_up_one_level() {
        val s = threeDeep()
        assertEquals(c2, s.back(from = c3)!!.shown)
        assertEquals(s, s.back(from = c1))
    }

    @Test
    fun a_tap_on_a_page_that_is_leaving_opens_nothing() {
        val s = TabStacks.fresh().tap(PlaceTab.Collections).stacks.open(c1, from = Place.Collections)
        // The top level is leaving: its other tile opens nothing.
        assertEquals(s, s.open(c2, from = Place.Collections))
        assertEquals(c1, s.shown)
        // Nor does its back arrow, once it has closed.
        assertEquals(s, s.back(from = c2))
    }

    @Test
    fun back_goes_up_then_to_all_then_out() {
        var s: TabStacks? = threeDeep()
        s = s!!.back()
        assertEquals(c2, s!!.shown)
        s = s.back()!!.back()
        assertEquals(Place.Collections, s!!.shown)
        assertEquals(PlaceTab.Collections, s.tab)
        s = s.back()
        assertEquals(PlaceTab.All, s!!.tab)
        assertNull(s.back())
        // The Inbox and Tags go to All too.
        for (tab in listOf(PlaceTab.Inbox, PlaceTab.Tags)) {
            assertEquals(Place.All, TabStacks.fresh().tap(tab).stacks.back()!!.shown)
        }
    }

    @Test
    fun each_tab_keeps_its_own_stack() {
        var s = threeDeep()
        s = s.tap(PlaceTab.Tags).stacks.open(Place.Tag(9))
        assertEquals(Place.Tag(9), s.shown)
        s = s.tap(PlaceTab.Collections).stacks
        assertEquals(c3, s.shown)
        assertEquals(listOf(Place.Collections, c1, c2, c3), s.stack)
        assertEquals(listOf(Place.Tags, Place.Tag(9)), s.stacks.getValue(PlaceTab.Tags))
        // Back from the third level returns up through the levels.
        assertEquals(c2, s.back()!!.shown)
    }

    @Test
    fun a_tap_on_the_shown_tab_goes_to_its_top_and_at_the_top_asks_for_a_scroll() {
        val deep = threeDeep()
        val first = deep.tap(PlaceTab.Collections)
        assertEquals(Place.Collections, first.stacks.shown)
        assertEquals(false, first.scrollToTop)
        val second = first.stacks.tap(PlaceTab.Collections)
        assertEquals(first.stacks, second.stacks)
        assertEquals(true, second.scrollToTop)
        // Another tab only shows it.
        assertEquals(false, deep.tap(PlaceTab.Inbox).scrollToTop)
    }

    @Test
    fun a_nested_place_kept_opens_its_tab_over_the_top() {
        val s = TabStacks.restore(c3)
        assertEquals(PlaceTab.Collections, s.tab)
        assertEquals(listOf(Place.Collections, c3), s.stack)
        assertEquals(PlaceTab.Tags, TabStacks.restore(Place.Tag(4)).tab)
        assertEquals(TabStacks.fresh(), TabStacks.restore(null))
        assertEquals(TabStacks.fresh(), TabStacks.restore(Place.Trash))
        assertEquals(PlaceTab.Inbox, TabStacks.restore(Place.Inbox).tab)
        assertEquals(listOf(Place.Tags), TabStacks.restore(Place.Tags).stack)
    }

    @Test
    fun the_path_read_goes_between_once_without_moving_the_shown_place() {
        val start = TabStacks.restore(c3)
        val path = listOf(PathStep(1, "a"), PathStep(2, "b"))
        val with = start.withPath(c3, path)
        assertEquals(listOf(Place.Collections, c1, c2, c3), with.stack)
        assertEquals(c3, with.shown)
        assertEquals(with, with.withPath(c3, path))
        // A first-level place has none.
        assertEquals(start, start.withPath(c3, emptyList()))
        // A place that is no longer on its stack is left alone.
        assertEquals(TabStacks.fresh(), TabStacks.fresh().withPath(c3, path))
        // Tags have tags for ancestors.
        val tag = TabStacks.restore(Place.Tag(5)).withPath(Place.Tag(5), listOf(PathStep(4, "x")))
        assertEquals(listOf(Place.Tags, Place.Tag(4), Place.Tag(5)), tag.stack)
    }

    @Test
    fun a_path_arriving_after_the_user_opened_deeper_still_goes_beneath() {
        val s = TabStacks.restore(c3).open(Place.Collection(9)).withPath(c3, listOf(PathStep(1, "a")))
        assertEquals(listOf(Place.Collections, c1, c3, Place.Collection(9)), s.stack)
    }

    @Test
    fun a_kept_place_that_is_lost_shows_all_with_its_tab_back_at_the_top() {
        val s = TabStacks.restore(c3).lost(c3)
        assertEquals(Place.All, s.shown)
        assertEquals(listOf(Place.Collections), s.stacks.getValue(PlaceTab.Collections))
        // If the user went elsewhere meanwhile, they stay there.
        val elsewhere = TabStacks.restore(c3).tap(PlaceTab.Inbox).stacks.lost(c3)
        assertEquals(Place.Inbox, elsewhere.shown)
        assertEquals(listOf(Place.Collections), elsewhere.stacks.getValue(PlaceTab.Collections))
    }

    @Test
    fun the_stacks_survive_being_saved() {
        val s = threeDeep().tap(PlaceTab.Tags).stacks.open(Place.Tag(9))
        assertEquals(s, TabStacks.decode(s.encode()))
        assertEquals(TabStacks.fresh(), TabStacks.decode(TabStacks.fresh().encode()))
    }

    @Test
    fun a_saved_state_that_is_not_ours_is_refused() {
        assertNull(TabStacks.decode(emptyList()))
        assertNull(TabStacks.decode(listOf("All", "all", "inbox", "collections", "tags", "extra")))
        assertNull(TabStacks.decode(listOf("All", "all", "inbox", "collections", "bogus")))
        // A stack that does not start at its tab's top, or holds another tab's place.
        assertNull(TabStacks.decode(listOf("All", "all", "inbox", "collection:1", "tags")))
        assertNull(TabStacks.decode(listOf("All", "all", "inbox", "collections,tag:1", "tags")))
        assertTrue(TabStacks.decode(listOf("Tags", "all", "inbox", "collections", "tags,tag:1")) != null)
    }

    // --- A search over a tab ---

    private fun found(id: Long, place: Place = Place.Inbox, text: String = "sketch", everywhere: Boolean = false) =
        ShownSearch(id, place, text, everywhere)

    @Test
    fun a_search_lies_over_the_shown_tab_one_at_a_time() {
        val s = TabStacks.fresh().tap(PlaceTab.Inbox).stacks.withSearch(found(1))
        assertEquals(found(1), s.search)
        // The place beneath is as it was.
        assertEquals(Place.Inbox, s.shown)
        assertEquals(setOf(1L), s.searchIds)
        // A newer search replaces it.
        val replaced = s.withSearch(found(2, text = "red"))
        assertEquals(found(2, text = "red"), replaced.search)
        assertEquals(setOf(2L), replaced.searchIds)
        // Its scope changes in place.
        assertEquals(found(2, text = "red", everywhere = true), replaced.withScope(true).search)
        assertNull(TabStacks.fresh().withScope(true).search)
    }

    @Test
    fun back_removes_the_search_first_and_returns_to_the_place_as_it_was() {
        val deep = threeDeep()
        val s = deep.withSearch(found(1, c3))
        assertEquals(deep, s.back())
        // From the results page that is leaving, nothing more happens.
        assertEquals(deep, s.back()!!.leaveSearch(1))
        assertEquals(s, s.leaveSearch(2))
        assertEquals(deep, s.leaveSearch(1))
        // With no search, back is as it was.
        assertEquals(c2, deep.back()!!.shown)
        // At the top of a tab other than All the search goes before the tab does.
        val top = TabStacks.fresh().tap(PlaceTab.Tags).stacks.withSearch(found(1))
        assertEquals(PlaceTab.Tags, top.back()!!.tab)
        assertNull(top.back()!!.search)
    }

    @Test
    fun a_tap_on_the_shown_tab_drops_its_search_and_goes_to_the_top() {
        val s = threeDeep().withSearch(found(1, c3))
        val tapped = s.tap(PlaceTab.Collections)
        assertNull(tapped.stacks.search)
        assertEquals(Place.Collections, tapped.stacks.shown)
        assertEquals(false, tapped.scrollToTop)
        // At the top already, the search goes and nothing scrolls.
        val top = TabStacks.fresh().withSearch(found(1, Place.All))
        assertNull(top.tap(PlaceTab.All).stacks.search)
        assertEquals(false, top.tap(PlaceTab.All).scrollToTop)
    }

    @Test
    fun another_tab_keeps_its_search_and_opening_a_place_drops_the_tabs_own() {
        val s = TabStacks.fresh().tap(PlaceTab.Inbox).stacks.withSearch(found(1)).tap(PlaceTab.Tags).stacks
        assertNull(s.search)
        assertEquals(found(1), s.tap(PlaceTab.Inbox).stacks.search)
        val opened = TabStacks.fresh().tap(PlaceTab.Tags).stacks.withSearch(found(3)).open(Place.Tag(2))
        assertNull(opened.search)
    }

    @Test
    fun a_search_survives_being_saved_with_any_text() {
        val s = threeDeep()
            .withSearch(found(5, c2, "a|b:\"c d\"\n\u00e9", true))
            .tap(PlaceTab.Tags).stacks.withSearch(found(6, Place.Tag(9), "", false))
        assertEquals(s, TabStacks.decode(s.encode()))
        assertEquals(setOf(5L, 6L), TabStacks.decode(s.encode())!!.searchIds)
    }

    @Test
    fun a_malformed_saved_search_is_dropped_and_the_rest_kept() {
        val base = TabStacks.fresh().encode()
        val good = "s|Inbox|inbox|1|4|x"
        val bad = listOf(
            "s|Nowhere|inbox|1|4|x",
            "s|Inbox|nowhere|1|4|x",
            "s|Inbox|inbox|2|4|x",
            "s|Inbox|inbox|1|four|x",
            "s|Inbox|inbox|1|4",
            "s|Inbox",
        )
        for (entry in bad) {
            val decoded = TabStacks.decode(base + entry + good)!!
            assertEquals(entry, found(4, Place.Inbox, "x", true), decoded.copy(tab = PlaceTab.Inbox).search)
            assertEquals(entry, setOf(4L), decoded.searchIds)
        }
        // Only one for a tab: the first.
        val twice = TabStacks.decode(base + good + "s|Inbox|inbox|0|9|y")!!
        assertEquals(setOf(4L), twice.searchIds)
    }
}
