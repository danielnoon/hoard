// A query's mistakes in words, with no Android types so host tests run them
// (docs/design/android-screens.md, "Search" and "Reasons in words"; issue #88).
package dev.beaw.hoard.ui.search

import androidx.annotation.StringRes
import dev.beaw.hoard.R
import dev.beaw.hoard.core.Mistake
import dev.beaw.hoard.core.MistakeKind
import dev.beaw.hoard.core.QueryCheck

/** The catalog's sentence for a mistake and the [args] of its placeholders, in the order the catalog declares them. */
data class MistakeWords(@StringRes val id: Int, val args: List<String>)

private val OTHER = MistakeWords(R.string.query_other, emptyList())

/** The first mistake of [check] that is wrong and not merely unfinished, or null. */
fun firstWrong(check: QueryCheck): Mistake? = check.mistakes.firstOrNull { !it.unfinished }

/**
 * The sentence for [mistake] of [text] and the words of the marked text it names. Spans are
 * in UTF-16 units. For a field the server's span runs from the key to the end of the value,
 * so the key is what comes before its first colon and the value what follows, without a
 * comparison or one pair of quotes around it (`hoard-server/src/search/validate.rs`, `field`).
 * A span with nothing in it, or none of the colon a field needs, is read as [R.string.query_other].
 */
fun mistakeWords(text: String, mistake: Mistake): MistakeWords {
    val kind = mistake.reason
    val end = mistake.span.end.toInt().coerceIn(0, text.length)
    val start = mistake.span.start.toInt().coerceIn(0, end)
    val marked = text.substring(start, end)
    return when (kind) {
        MistakeKind.UNTERMINATED_STRING -> MistakeWords(R.string.query_unterminated_string, emptyList())
        MistakeKind.MISSING_OPERAND -> MistakeWords(R.string.query_missing_operand, emptyList())
        MistakeKind.MISSING_KEY -> MistakeWords(R.string.query_missing_key, emptyList())
        MistakeKind.MISSING_VALUE -> MistakeWords(R.string.query_missing_value, emptyList())
        MistakeKind.UNCLOSED_GROUP -> MistakeWords(R.string.query_unclosed_group, emptyList())
        MistakeKind.UNEXPECTED_CLOSE_PAREN -> MistakeWords(R.string.query_unexpected_close_paren, emptyList())
        MistakeKind.TOO_DEEP -> MistakeWords(R.string.query_too_deep, emptyList())
        MistakeKind.TOO_LONG -> MistakeWords(R.string.query_too_long, emptyList())
        MistakeKind.OTHER -> OTHER
        MistakeKind.NO_SUCH_TAG ->
            if (marked.isEmpty()) OTHER else MistakeWords(R.string.query_no_such_tag, listOf(unquoted(marked)))
        MistakeKind.UNKNOWN_KEY -> keyed(marked, R.string.query_unknown_key, key = true, value = false)
        MistakeKind.NO_SUCH_COLLECTION -> keyed(marked, R.string.query_no_such_collection, key = false, value = true)
        MistakeKind.SMART_COLLECTION -> keyed(marked, R.string.query_smart_collection, key = false, value = true)
        MistakeKind.NO_SUCH_USER -> keyed(marked, R.string.query_no_such_user, key = false, value = true)
        MistakeKind.NO_SUCH_CHOICE -> keyed(marked, R.string.query_no_such_choice, key = true, value = true)
        MistakeKind.NOT_A_VALUE -> keyed(marked, R.string.query_not_a_value, key = true, value = true)
        MistakeKind.OPERATOR_NOT_ALLOWED -> keyed(marked, R.string.query_operator_not_allowed, key = true, value = false)
        MistakeKind.LIST_NOT_ALLOWED -> keyed(marked, R.string.query_list_not_allowed, key = true, value = false)
        MistakeKind.EMPTY_NOT_ALLOWED -> keyed(marked, R.string.query_empty_not_allowed, key = true, value = false)
    }
}

/** The words of a `key:value` span: the [key] and the [value] the sentence names, in that order. */
private fun keyed(marked: String, @StringRes id: Int, key: Boolean, value: Boolean): MistakeWords {
    val colon = marked.indexOf(':')
    if (marked.isEmpty() || colon < 0) return OTHER
    val args = buildList {
        if (key) add(marked.substring(0, colon))
        if (value) add(unquoted(withoutComparison(marked.substring(colon + 1))))
    }
    return MistakeWords(id, args)
}

private val COMPARISONS = listOf("<=", ">=", "<", ">", "=")

private fun withoutComparison(value: String): String =
    COMPARISONS.firstOrNull { value.startsWith(it) }?.let { value.removePrefix(it) } ?: value

/** [text] without one pair of quotes around it. */
private fun unquoted(text: String): String =
    if (text.length >= 2 && text.startsWith('"') && text.endsWith('"')) text.substring(1, text.length - 1) else text
