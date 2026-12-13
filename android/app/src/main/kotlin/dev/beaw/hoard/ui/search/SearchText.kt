// The query text's helpers, with no Android types so host tests run them
// (docs/design/android-screens.md, "Search").
package dev.beaw.hoard.ui.search

import dev.beaw.hoard.R
import dev.beaw.hoard.core.GridOrder
import dev.beaw.hoard.core.QueryCheck
import dev.beaw.hoard.core.QueryState
import dev.beaw.hoard.core.SortField
import dev.beaw.hoard.core.SortKind
import dev.beaw.hoard.core.Suggestion
import dev.beaw.hoard.core.TextSpan
import dev.beaw.hoard.ui.grid.SortLabel
import dev.beaw.hoard.ui.grid.directionsFor
import dev.beaw.hoard.ui.grid.sortName

/**
 * [text] with the span [suggestion] replaces taken out for its replacement and a space,
 * and where the cursor goes: after that space. No second space is added when one already
 * follows, and the cursor then goes past it; a key's replacement ends in its colon, gets no
 * space, and the cursor goes after the colon. Positions are in UTF-16 units.
 */
fun applySuggestion(text: String, suggestion: Suggestion): Pair<String, Int> {
    val end = suggestion.replaces.end.toInt().coerceIn(0, text.length)
    val start = suggestion.replaces.start.toInt().coerceIn(0, end)
    val replacement = suggestion.replacement
    val rest = text.substring(end)
    val key = replacement.endsWith(':')
    val spaceFollows = rest.firstOrNull()?.isWhitespace() == true
    val added = if (key || spaceFollows) "" else " "
    val cursor = start + replacement.length + if (key) 0 else 1
    return (text.substring(0, start) + replacement + added + rest) to cursor
}

/** Whether Search may run: the text is good and has something in it. */
fun canSubmit(check: QueryCheck, text: String): Boolean = check.state == QueryState.GOOD && text.isNotBlank()

/**
 * What the results screen's order chip says: the direction for Date added ("Newest first"),
 * the field's name for any other order. A search starts newest added first, which is what
 * no order yet says.
 */
fun orderChipLabel(order: GridOrder?, sortable: List<SortField>): SortLabel = when (order) {
    is GridOrder.Field ->
        if (order.key.equals("added", ignoreCase = true)) {
            newestOrOldest(order.descending)
        } else {
            sortable.firstOrNull { it.key.equals(order.key, ignoreCase = true) }
                ?.let { sortName(it) }
                ?: SortLabel.Text(order.key)
        }
    is GridOrder.Random -> SortLabel.Catalog(R.string.sort_random)
    GridOrder.Collection -> SortLabel.Catalog(R.string.sort_collection)
    is GridOrder.Trashed, null -> newestOrOldest(true)
}

private fun newestOrOldest(descending: Boolean): SortLabel =
    SortLabel.Catalog(directionsFor(SortKind.DATE).first { it.descending == descending }.label)

/**
 * The run of a field of [length] characters to underline for a mistake at [span]: the span itself,
 * within the text; where something missing was expected (an empty span) the character before it,
 * or the first at the start. Null when there is nothing to underline.
 */
fun markedRange(span: TextSpan, length: Int): Pair<Int, Int>? {
    if (length <= 0) return null
    var start = span.start.toInt().coerceIn(0, length)
    var end = span.end.toInt().coerceIn(start, length)
    if (end == start) {
        if (start > 0) start -= 1 else end = 1
    }
    return start to end
}
