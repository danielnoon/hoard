// The results screen's header: the collapsed search bar holding the query, the scope chips,
// the order chip and the count (docs/design/android-screens.md, "Results").
package dev.beaw.hoard.ui.search

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.AssistChip
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.beaw.hoard.R
import dev.beaw.hoard.core.GridState
import dev.beaw.hoard.core.GridStatus
import dev.beaw.hoard.ui.grid.OptionsControls
import dev.beaw.hoard.ui.grid.SortLabel
import dev.beaw.hoard.ui.grid.reportAnchor

/** The words of the order chip. */
@Composable
private fun SortLabel.text(): String = when (this) {
    is SortLabel.Catalog -> stringResource(id)
    is SortLabel.Text -> text
}

/**
 * What the results screen puts above its grid: the search bar, collapsed, holding the query,
 * with `arrow_back` ("Back") and `close` ("Clear search"), which both call [onLeave]; then the
 * scope chips when the search's place has them, at the end of that row the order chip, which
 * opens the view options through [controls]; then the count. A wide window keeps it all to 720 dp.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ResultsHeader(
    bars: SearchBars,
    typing: Typing,
    logic: SearchLogic,
    scopeName: String?,
    everywhere: Boolean,
    state: GridState?,
    onLeave: () -> Unit,
    /** The chip chosen on the results screen: the results are read again in that scope. */
    onScope: (everywhere: Boolean) -> Unit,
    controls: OptionsControls?,
) {
    val icons = BarIcons(
        leading = {
            IconButton(onLeave) { Icon(painterResource(R.drawable.arrow_back), stringResource(R.string.back)) }
        },
        trailing = {
            IconButton(onLeave) { Icon(painterResource(R.drawable.close), stringResource(R.string.search_clear_search)) }
        },
    )
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.TopCenter) {
        Column(Modifier.widthIn(max = SEARCH_BAR_MAX_WIDTH).fillMaxWidth()) {
            Box(Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 16.dp)) {
                HoardSearchBar(bars, typing, logic, scopeName, icons, Modifier.fillMaxWidth(), drawsCollapsing = false)
            }
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (state?.scopedSearch == true && scopeName != null) {
                    ScopeChips(scopeName, everywhere, onScope)
                }
                Spacer(Modifier.weight(1f))
                if (controls != null) {
                    AssistChip(
                        onClick = controls.open,
                        label = { Text(orderChipLabel(state?.order, state?.sortable.orEmpty()).text()) },
                        modifier = Modifier.reportAnchor(controls.anchor),
                        leadingIcon = { Icon(painterResource(R.drawable.sort), null) },
                    )
                }
            }
            // The no-matches page says so itself.
            if (state?.status !is GridStatus.Empty) {
                ResultCount(state?.itemCount, Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
            }
        }
    }
}
