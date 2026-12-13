package dev.beaw.hoard.ui.search

import dev.beaw.hoard.R
import dev.beaw.hoard.core.Mistake
import dev.beaw.hoard.core.MistakeKind
import dev.beaw.hoard.core.QueryCheck
import dev.beaw.hoard.core.QueryState
import dev.beaw.hoard.core.TextSpan
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The words of a query's mistake (docs/design/android-screens.md, "Search"; issue #88). */
class MistakesTest {
    private fun mistake(kind: MistakeKind, start: Int, end: Int, unfinished: Boolean = false) =
        Mistake(TextSpan(start.toUInt(), end.toUInt()), kind, unfinished)

    /** The words for [kind] over the whole of [text]. */
    private fun words(kind: MistakeKind, text: String) = mistakeWords(text, mistake(kind, 0, text.length))

    @Test
    fun a_syntax_mistake_has_its_sentence_and_no_words() {
        val plain = mapOf(
            MistakeKind.UNTERMINATED_STRING to R.string.query_unterminated_string,
            MistakeKind.MISSING_OPERAND to R.string.query_missing_operand,
            MistakeKind.MISSING_KEY to R.string.query_missing_key,
            MistakeKind.MISSING_VALUE to R.string.query_missing_value,
            MistakeKind.UNCLOSED_GROUP to R.string.query_unclosed_group,
            MistakeKind.UNEXPECTED_CLOSE_PAREN to R.string.query_unexpected_close_paren,
            MistakeKind.TOO_DEEP to R.string.query_too_deep,
            MistakeKind.TOO_LONG to R.string.query_too_long,
            MistakeKind.OTHER to R.string.query_other,
        )
        for ((kind, id) in plain) assertEquals(kind.name, MistakeWords(id, emptyList()), words(kind, "x"))
    }

    @Test
    fun a_field_mistake_names_the_key_before_the_colon_and_the_value_after_it() {
        assertEquals(MistakeWords(R.string.query_unknown_key, listOf("raiting")), words(MistakeKind.UNKNOWN_KEY, "raiting:4"))
        assertEquals(
            MistakeWords(R.string.query_no_such_collection, listOf("Hands")),
            words(MistakeKind.NO_SUCH_COLLECTION, "in:Hands"),
        )
        assertEquals(
            MistakeWords(R.string.query_smart_collection, listOf("Recent")),
            words(MistakeKind.SMART_COLLECTION, "in:Recent"),
        )
        assertEquals(MistakeWords(R.string.query_no_such_user, listOf("mika")), words(MistakeKind.NO_SUCH_USER, "by:mika"))
        assertEquals(
            MistakeWords(R.string.query_no_such_choice, listOf("kind", "film")),
            words(MistakeKind.NO_SUCH_CHOICE, "kind:film"),
        )
        assertEquals(
            MistakeWords(R.string.query_not_a_value, listOf("added", "2026-13")),
            words(MistakeKind.NOT_A_VALUE, "added:2026-13"),
        )
        assertEquals(
            MistakeWords(R.string.query_operator_not_allowed, listOf("kind")),
            words(MistakeKind.OPERATOR_NOT_ALLOWED, "kind:>image"),
        )
        assertEquals(MistakeWords(R.string.query_list_not_allowed, listOf("title")), words(MistakeKind.LIST_NOT_ALLOWED, "title:a,b"))
        assertEquals(MistakeWords(R.string.query_empty_not_allowed, listOf("in")), words(MistakeKind.EMPTY_NOT_ALLOWED, "in:\"\""))
    }

    @Test
    fun the_value_has_no_comparison_and_no_surrounding_quotes() {
        for (op in listOf("<", ">", "<=", ">=", "=")) {
            assertEquals(listOf("5"), words(MistakeKind.NOT_A_VALUE, "rating:${op}5").args.drop(1))
        }
        assertEquals(listOf("rating", "two words"), words(MistakeKind.NOT_A_VALUE, "rating:\"two words\"").args)
        // Only one pair of quotes goes, and only a pair.
        assertEquals(listOf("k", "\"a\""), words(MistakeKind.NOT_A_VALUE, "k:\"\"a\"\"").args)
        assertEquals(listOf("k", "\"a"), words(MistakeKind.NOT_A_VALUE, "k:\"a").args)
        // The first colon divides; a later one belongs to the value.
        assertEquals(listOf("added", "10:30"), words(MistakeKind.NOT_A_VALUE, "added:10:30").args)
    }

    @Test
    fun the_words_are_those_of_the_marked_span_only() {
        val text = "tag (rating:9 and x)"
        val mistake = mistake(MistakeKind.NOT_A_VALUE, 5, 13)
        assertEquals(MistakeWords(R.string.query_not_a_value, listOf("rating", "9")), mistakeWords(text, mistake))
    }

    @Test
    fun a_missing_tag_names_the_text_without_its_quotes() {
        assertEquals(MistakeWords(R.string.query_no_such_tag, listOf("sketch")), words(MistakeKind.NO_SUCH_TAG, "sketch"))
        assertEquals(MistakeWords(R.string.query_no_such_tag, listOf("a b")), words(MistakeKind.NO_SUCH_TAG, "\"a b\""))
    }

    @Test
    fun an_empty_span_or_a_missing_colon_where_one_is_expected_is_read_as_other() {
        val other = MistakeWords(R.string.query_other, emptyList())
        assertEquals(other, mistakeWords("abc", mistake(MistakeKind.UNKNOWN_KEY, 1, 1)))
        assertEquals(other, words(MistakeKind.UNKNOWN_KEY, "nocolon"))
        assertEquals(other, words(MistakeKind.NO_SUCH_CHOICE, "nocolon"))
        assertEquals(other, mistakeWords("abc", mistake(MistakeKind.NO_SUCH_TAG, 2, 2)))
    }

    @Test
    fun a_span_past_the_text_is_kept_within_it() {
        assertEquals(
            MistakeWords(R.string.query_unknown_key, listOf("a")),
            mistakeWords("a:b", mistake(MistakeKind.UNKNOWN_KEY, 0, 99)),
        )
    }

    @Test
    fun the_first_wrong_mistake_skips_the_unfinished_ones() {
        val unfinished = mistake(MistakeKind.UNCLOSED_GROUP, 0, 1, unfinished = true)
        val wrong = mistake(MistakeKind.UNKNOWN_KEY, 2, 5)
        val later = mistake(MistakeKind.MISSING_KEY, 6, 7)
        assertEquals(wrong, firstWrong(QueryCheck(QueryState.WRONG, listOf(unfinished, wrong, later))))
        assertNull(firstWrong(QueryCheck(QueryState.INCOMPLETE, listOf(unfinished))))
        assertNull(firstWrong(QueryCheck(QueryState.GOOD, emptyList())))
    }
}
