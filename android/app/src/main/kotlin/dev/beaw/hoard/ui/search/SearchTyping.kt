// The search bar and the view that opens from it, for typing (docs/design/android-screens.md,
// "Search"). One state and one field serve every collapsed bar of the frame: the top-level
// bar, the place bar's replacement and the results screen's bar.
package dev.beaw.hoard.ui.search

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExpandedDockedSearchBar
import androidx.compose.material3.ExpandedFullScreenSearchBar
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SearchBar
import androidx.compose.material3.SearchBarDefaults
import androidx.compose.material3.SearchBarState
import androidx.compose.material3.SearchBarValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberSearchBarState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.foundation.layout.requiredWidth
import androidx.compose.foundation.layout.width
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.beaw.hoard.R
import dev.beaw.hoard.core.RecentSearch
import dev.beaw.hoard.core.Suggestion
import dev.beaw.hoard.core.SuggestionKind
import dev.beaw.hoard.core.TextSpan
import dev.beaw.hoard.ui.MediumWidth
import dev.beaw.hoard.ui.windowHeightDp
import dev.beaw.hoard.ui.windowWidthDp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** The shortest window, in dp, in which search is a panel under the bar and not the whole screen. */
private const val PANEL_MIN_HEIGHT_DP = 480

/** The widest the search bar and its panel are. */
val SEARCH_BAR_MAX_WIDTH = 720.dp

/** The search bar's state and its field, one of each for the whole frame. */
@Stable
class SearchBars @OptIn(ExperimentalMaterial3Api::class) constructor(
    val state: SearchBarState,
    val field: TextFieldState,
    private val scope: MutableState<Boolean>,
) {
    /** The scope the field is typed for: the whole library rather than the place. Kept across a turn. */
    var everywhere: Boolean
        get() = scope.value
        set(value) {
            scope.value = value
        }

    /** The chip chosen: the scope is kept here and told to [logic]. */
    fun chooseScope(logic: SearchLogic, everywhere: Boolean) {
        this.everywhere = everywhere
        logic.setEverywhere(everywhere)
    }

    /** Whether the bar is expanded or on its way to it. */
    @OptIn(ExperimentalMaterial3Api::class)
    val opening: Boolean get() = state.targetValue == SearchBarValue.Expanded

    /** Whether the bar is anything but collapsed, as it settles. */
    @OptIn(ExperimentalMaterial3Api::class)
    val settledCollapsed: Boolean get() = state.currentValue == SearchBarValue.Collapsed && state.targetValue == SearchBarValue.Collapsed

    @OptIn(ExperimentalMaterial3Api::class)
    suspend fun expand() = state.animateToExpanded()

    @OptIn(ExperimentalMaterial3Api::class)
    suspend fun collapse() = state.animateToCollapsed()

    /**
     * Typing is left by the user: [logic] drops what is out and ends typing in this call, so an
     * answer that comes while the bar collapses is not shown; the bar then collapses.
     */
    fun leave(logic: SearchLogic, scope: CoroutineScope) {
        logic.close()
        scope.launch { collapse() }
    }
}

/** The frame's search bar and field, kept across a turn: expanded stays expanded, the text and cursor stay. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun rememberSearchBars(): SearchBars {
    var wasOpen by rememberSaveable { mutableStateOf(false) }
    // The value it starts at is read once: `rememberSearchBarState` makes a new state when it changes,
    // and a new state is a new bar for everything that held the old one.
    val initial = remember { if (wasOpen) SearchBarValue.Expanded else SearchBarValue.Collapsed }
    val state = rememberSearchBarState(initial)
    val field = rememberTextFieldState()
    val scope = rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(state) { snapshotFlow { state.targetValue == SearchBarValue.Expanded }.collect { wasOpen = it } }
    return remember(state, field, scope) { SearchBars(state, field, scope) }
}

/** What the field's collapsed bar holds besides its text: [leading] at the start and [trailing] at the end. */
class BarIcons(val leading: @Composable () -> Unit, val trailing: @Composable () -> Unit)

/**
 * The search bar, with the view it expands into when its field is tapped:
 * `ExpandedFullScreenSearchBar` in a window under 600 dp wide or under 480 dp high, else
 * `ExpandedDockedSearchBar`, a panel under the bar as wide as the bar. [scopeName] is the name
 * of the place a scoped search is limited to; [barModifier] shapes the collapsed bar.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HoardSearchBar(
    bars: SearchBars,
    typing: Typing,
    logic: SearchLogic,
    scopeName: String?,
    icons: BarIcons,
    modifier: Modifier = Modifier,
    /**
     * Whether the expanded view is drawn while the bar collapses. The results screen's bar is
     * composed as the bar collapses into it: it draws an expanded view only once it is tapped.
     */
    drawsCollapsing: Boolean = true,
) {
    val panel = windowWidthDp() >= MediumWidth && windowHeightDp().value >= PANEL_MIN_HEIGHT_DP
    // The panel is as wide as the bar it covers.
    var barWidth by remember { mutableIntStateOf(0) }
    SearchBar(
        state = bars.state,
        inputField = { SearchInput(bars, typing, logic, scopeName, icons, expandedCopy = false) },
        modifier = modifier.onSizeChanged { barWidth = it.width },
    )
    val expanded = bars.opening || (drawsCollapsing && !bars.settledCollapsed)
    if (!expanded) return
    if (panel) {
        val width = with(LocalDensity.current) { barWidth.toDp() }.takeIf { barWidth > 0 }
        ExpandedDockedSearchBar(
            state = bars.state,
            inputField = { SearchInput(bars, typing, logic, scopeName, icons, expandedCopy = true, width = width) },
            modifier = if (width != null) Modifier.requiredWidth(width) else Modifier.widthIn(max = SEARCH_BAR_MAX_WIDTH),
        ) { TypingBody(bars, typing, logic, scopeName, width) }
    } else {
        ExpandedFullScreenSearchBar(
            state = bars.state,
            inputField = { SearchInput(bars, typing, logic, scopeName, icons, expandedCopy = true) },
        ) { TypingBody(bars, typing, logic, scopeName) }
    }
}

/**
 * The field of the bar, as drawn collapsed (read-only, the bar's own icons: a tap on it
 * expands the bar) or expanded ([expandedCopy]: `arrow_back` and `close`, the keyboard, a mistake
 * underlined in the error colour).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SearchInput(
    bars: SearchBars,
    typing: Typing,
    logic: SearchLogic,
    scopeName: String?,
    icons: BarIcons,
    expandedCopy: Boolean,
    /** The width the expanded field is held to, where the panel is narrower than Material draws it. */
    width: Dp? = null,
) {
    val scope = rememberCoroutineScope()
    val field = bars.field
    val error = MaterialTheme.colorScheme.error
    val marked = typing.markedSpans
    val underline = remember(marked, error) {
        OutputTransformation {
            for (span in marked) {
                val (start, end) = markedRange(span, length) ?: continue
                addStyle(SpanStyle(color = error, textDecoration = TextDecoration.Underline), start, end)
            }
        }
    }
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    if (expandedCopy) {
        // Only while the bar is expanded or opening: a bar composed as it collapses asks for nothing.
        val opening = bars.opening
        LaunchedEffect(opening) {
            if (!opening) return@LaunchedEffect
            try {
                focus.requestFocus()
            } catch (_: IllegalStateException) {
                // Not placed yet: the field is tapped to focus it.
            }
            keyboard?.show()
        }
    }
    val placeholder = if (expandedCopy && typing.scoped && !typing.everywhere && scopeName != null) {
        stringResource(R.string.search_in, scopeName)
    } else {
        stringResource(R.string.search)
    }
    SearchBarDefaults.InputField(
        textFieldState = field,
        searchBarState = bars.state,
        onSearch = { if (expandedCopy) logic.submit() },
        modifier = if (expandedCopy) {
            (if (width != null) Modifier.requiredWidth(width) else Modifier).focusRequester(focus).onPreviewKeyEvent { event ->
                if (event.key == Key.Escape && event.type == KeyEventType.KeyUp) {
                    bars.leave(logic, scope)
                    true
                } else {
                    false
                }
            }
        } else {
            Modifier
        },
        readOnly = !expandedCopy,
        outputTransformation = underline,
        placeholder = { Text(placeholder) },
        leadingIcon = {
            if (expandedCopy) {
                IconButton({ bars.leave(logic, scope) }) {
                    Icon(painterResource(R.drawable.arrow_back), stringResource(R.string.back))
                }
            } else {
                icons.leading()
            }
        },
        trailingIcon = {
            if (expandedCopy) {
                if (field.text.isNotEmpty()) {
                    IconButton({ field.clearText() }) {
                        Icon(painterResource(R.drawable.close), stringResource(R.string.search_clear))
                    }
                }
            } else {
                icons.trailing()
            }
        },
    )
}

/** Under the field: the scope chips, then the mistake, the suggestions, or the recent searches. */
@Composable
private fun TypingBody(bars: SearchBars, typing: Typing, logic: SearchLogic, scopeName: String?, width: Dp? = null) {
    Column(if (width != null) Modifier.requiredWidth(width) else Modifier) {
        if (typing.scoped && scopeName != null) {
            ScopeChips(
                scopeName,
                everywhere = typing.everywhere,
                onScope = { bars.chooseScope(logic, it) },
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            )
        }
        val mistake = typing.shownMistake
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState())) {
            when {
                mistake != null -> {
                    val words = mistakeWords(typing.text, mistake)
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(16.dp),
                    ) {
                        Icon(painterResource(R.drawable.warning), null, tint = MaterialTheme.colorScheme.error)
                        Text(
                            stringResource(words.id, *words.args.toTypedArray()),
                            color = MaterialTheme.colorScheme.error,
                            style = MaterialTheme.typography.bodyLarge,
                        )
                    }
                }
                typing.text.isBlank() -> Recent(typing.recent, onClear = logic::forgetRecent) { recent ->
                    bars.field.setTextAndPlaceCursorAtEnd(recent.text)
                    logic.submitRecent(recent)
                }
                else -> typing.suggestions.forEach { suggestion ->
                    SuggestionRow(suggestion) {
                        val (text, cursor) = applySuggestion(bars.field.text.toString(), suggestion)
                        bars.field.edit {
                            replace(0, length, text)
                            selection = TextRange(cursor)
                        }
                    }
                }
            }
        }
    }
}

/** "In Anatomy" and "Everywhere": two chips, of which one is chosen. */
@Composable
private fun CheckMark() {
    Icon(painterResource(R.drawable.check), null, Modifier.size(FilterChipDefaults.IconSize))
}

/** The two scope chips: the place and everywhere, the chosen one checked. */
@Composable
fun ScopeChips(scopeName: String, everywhere: Boolean, onScope: (everywhere: Boolean) -> Unit, modifier: Modifier = Modifier) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        FilterChip(
            selected = !everywhere,
            onClick = { onScope(false) },
            label = { Text(stringResource(R.string.search_scope_in, scopeName)) },
            leadingIcon = if (!everywhere) ({ CheckMark() }) else null,
        )
        FilterChip(
            selected = everywhere,
            onClick = { onScope(true) },
            label = { Text(stringResource(R.string.search_everywhere_chip)) },
            leadingIcon = if (everywhere) ({ CheckMark() }) else null,
        )
    }
}

/** "Recent" with its Clear button, then the searches, each with `history`; nothing at all when there are none. */
@Composable
private fun Recent(recent: List<RecentSearch>, onClear: () -> Unit, onRun: (RecentSearch) -> Unit) {
    if (recent.isEmpty()) return
    Row(
        Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            stringResource(R.string.search_recent),
            Modifier.weight(1f),
            style = MaterialTheme.typography.titleSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        TextButton(onClear) { Text(stringResource(R.string.search_recent_clear)) }
    }
    recent.forEach { search ->
        ListItem(
            modifier = Modifier.clickable { onRun(search) },
            leadingContent = { Icon(painterResource(R.drawable.history), null) },
            colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        ) { Text(search.text, maxLines = 1) }
    }
}

/**
 * A suggestion: a tag with `sell`, its typed part in bold, a dimmed "in <parent>" or "also
 * called <alias>", and its item count at the end; a field with no icon.
 */
@Composable
private fun SuggestionRow(suggestion: Suggestion, onClick: () -> Unit) {
    val kind = suggestion.kind
    val dim = MaterialTheme.colorScheme.onSurfaceVariant
    ListItem(
        modifier = Modifier.clickable(onClick = onClick),
        supportingContent = if (kind is SuggestionKind.Tag) {
            {
                if (kind.alias) {
                    // The alias that matched carries the bold part, inside the sentence.
                    val marker = "\u0001"
                    val sentence = stringResource(R.string.search_tag_alias, marker)
                    val parts = sentence.split(marker)
                    Text(
                        buildAnnotatedString {
                            append(parts.first())
                            append(bold(suggestion.shown, suggestion.bold))
                            append(parts.drop(1).joinToString(marker))
                        },
                        color = dim,
                        maxLines = 1,
                    )
                } else {
                    val parent = kind.parent
                    if (parent != null) Text(stringResource(R.string.search_tag_parent, parent), color = dim, maxLines = 1)
                }
            }
        } else {
            null
        },
        leadingContent = if (kind is SuggestionKind.Tag) {
            { Icon(painterResource(R.drawable.sell), null) }
        } else {
            null
        },
        trailingContent = if (kind is SuggestionKind.Tag) {
            { Text(kind.itemCount.toString(), color = dim) }
        } else {
            null
        },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    ) {
        val text = if (kind is SuggestionKind.Tag && kind.alias) AnnotatedString(kind.name) else bold(suggestion.shown, suggestion.bold)
        Text(text, maxLines = 1)
    }
}

/** [text] with the run [span] in bold. */
private fun bold(text: String, span: TextSpan): AnnotatedString = buildAnnotatedString {
    val start = span.start.toInt().coerceIn(0, text.length)
    val end = span.end.toInt().coerceIn(start, text.length)
    append(text.substring(0, start))
    withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { append(text.substring(start, end)) }
    append(text.substring(end))
}

/** "38 results", "1 result"; nothing while the count is not known. */
@Composable
fun ResultCount(count: ULong?, modifier: Modifier = Modifier) {
    count ?: return
    val n = count.coerceAtMost(Int.MAX_VALUE.toULong()).toInt()
    Text(
        pluralStringResource(R.plurals.search_results, n, n),
        modifier,
        style = MaterialTheme.typography.labelLarge,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}
