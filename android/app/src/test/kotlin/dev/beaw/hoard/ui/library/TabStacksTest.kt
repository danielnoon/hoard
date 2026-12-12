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
}
