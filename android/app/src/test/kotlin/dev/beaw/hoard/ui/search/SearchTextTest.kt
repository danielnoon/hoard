package dev.beaw.hoard.ui.search

import dev.beaw.hoard.R
import dev.beaw.hoard.core.GridOrder
import dev.beaw.hoard.core.Mistake
import dev.beaw.hoard.core.MistakeKind
import dev.beaw.hoard.core.QueryCheck
import dev.beaw.hoard.core.QueryState
import dev.beaw.hoard.core.SortField
import dev.beaw.hoard.core.SortKind
import dev.beaw.hoard.core.Suggestion
import dev.beaw.hoard.core.SuggestionKind
import dev.beaw.hoard.core.TextSpan
import dev.beaw.hoard.ui.grid.SortLabel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The query text's helpers (docs/design/android-screens.md, "Search"). */
class SearchTextTest {
    private fun span(start: Int, end: Int) = TextSpan(start.toUInt(), end.toUInt())

    private fun tag(replacement: String, replaces: TextSpan) = Suggestion(
        replacement, span(0, 0), replacement, replaces, SuggestionKind.Tag(1L, replacement, null, 3uL, false),
    )

    private fun key(replacement: String, replaces: TextSpan) = Suggestion(
        replacement, span(0, 0), replacement, replaces, SuggestionKind.Field(replacement, null),
    )

    @Test
    fun a_tag_replaces_the_word_and_adds_a_space_with_the_cursor_after_it() {
        assertEquals("sketch " to 7, applySuggestion("ske", tag("sketch", span(0, 3))))
        // The word in the middle of the text.
        assertEquals("a sketch  b" to 9, applySuggestion("a sk  b", tag("sketch", span(2, 4))))
    }

    @Test
    fun a_space_that_follows_is_not_doubled_and_the_cursor_goes_past_it() {
        assertEquals("sketch b" to 7, applySuggestion("sk b", tag("sketch", span(0, 2))))
    }

    @Test
    fun a_key_ends_in_its_colon_and_gets_no_space() {
        // The space that was there stays after it.
        assertEquals("rating: " to 7, applySuggestion("rat ", key("rating:", span(0, 3))))
        assertEquals("rating:" to 7, applySuggestion("rat", key("rating:", span(0, 3))))
    }

    @Test
    fun a_quoted_replacement_is_taken_as_the_core_gave_it() {
        assertEquals("\"two words\" " to 12, applySuggestion("\"tw", tag("\"two words\"", span(0, 3))))
    }

    @Test
    fun the_span_is_kept_within_the_text() {
        assertEquals("sketch " to 7, applySuggestion("ske", tag("sketch", span(0, 99))))
    }

    @Test
    fun only_a_good_check_of_text_that_is_not_blank_can_be_submitted() {
        val good = QueryCheck(QueryState.GOOD, emptyList())
        val mistake = Mistake(span(0, 1), MistakeKind.UNKNOWN_KEY, false)
        assertTrue(canSubmit(good, "sketch"))
        assertFalse(canSubmit(good, "   "))
        assertFalse(canSubmit(good, ""))
        assertFalse(canSubmit(QueryCheck(QueryState.WRONG, listOf(mistake)), "x:y"))
        assertFalse(canSubmit(QueryCheck(QueryState.INCOMPLETE, listOf(mistake.copy(unfinished = true))), "\"x"))
    }

    private val sortable = listOf(
        SortField("title", null, SortKind.TEXT),
        SortField("added", null, SortKind.DATE),
        SortField("rating", null, SortKind.NUMBER),
        SortField("mood", "Mood", SortKind.TEXT),
    )

    @Test
    fun the_order_chip_says_the_direction_for_date_added() {
        assertEquals(
            SortLabel.Catalog(R.string.direction_newest_first),
            orderChipLabel(GridOrder.Field("added", true), sortable),
        )
        assertEquals(
            SortLabel.Catalog(R.string.direction_oldest_first),
            orderChipLabel(GridOrder.Field("added", false), sortable),
        )
        // Before the core says, a search is newest first.
        assertEquals(SortLabel.Catalog(R.string.direction_newest_first), orderChipLabel(null, sortable))
    }

    @Test
    fun the_order_chip_says_the_fields_name_for_any_other_order() {
        assertEquals(SortLabel.Catalog(R.string.sort_title), orderChipLabel(GridOrder.Field("title", false), sortable))
        assertEquals(SortLabel.Catalog(R.string.sort_rating), orderChipLabel(GridOrder.Field("Rating", true), sortable))
        assertEquals(SortLabel.Text("Mood"), orderChipLabel(GridOrder.Field("mood", false), sortable))
        // A key the place does not list is as it is.
        assertEquals(SortLabel.Text("odd"), orderChipLabel(GridOrder.Field("odd", false), sortable))
        assertEquals(SortLabel.Catalog(R.string.sort_random), orderChipLabel(GridOrder.Random(5u), sortable))
        assertEquals(SortLabel.Catalog(R.string.sort_collection), orderChipLabel(GridOrder.Collection, sortable))
    }

    @Test
    fun a_mistake_is_underlined_over_its_span_and_where_something_is_missing_over_the_character_before() {
        assertEquals(2 to 5, markedRange(span(2, 5), 8))
        assertEquals(2 to 5, markedRange(span(2, 99), 5))
        assertEquals(2 to 3, markedRange(span(3, 3), 5))
        assertEquals(0 to 1, markedRange(span(0, 0), 5))
        assertEquals(4 to 5, markedRange(span(9, 9), 5))
        assertEquals(null, markedRange(span(0, 0), 0))
    }
}
