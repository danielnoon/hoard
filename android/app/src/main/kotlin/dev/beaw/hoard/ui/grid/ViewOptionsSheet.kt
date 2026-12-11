package dev.beaw.hoard.ui.grid

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ButtonGroupDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.ToggleButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupProperties
import dev.beaw.hoard.R
import dev.beaw.hoard.core.GridOrder
import dev.beaw.hoard.core.GridState
import dev.beaw.hoard.ui.library.BelowEnd
import kotlin.math.roundToInt
import kotlin.random.Random

/** The words of a sort in the list. */
@Composable
private fun SortOption.text(): String = when (this) {
    SortOption.OwnOrder -> stringResource(R.string.sort_collection)
    SortOption.Random -> stringResource(R.string.sort_random)
    is SortOption.Field -> when (val label = sortName(field)) {
        is SortLabel.Catalog -> stringResource(label.id)
        is SortLabel.Text -> label.text
    }
}

/** The tile size's words. */
@androidx.annotation.StringRes
private fun TileSize.label(): Int = when (this) {
    TileSize.Small -> R.string.tile_size_small
    TileSize.Medium -> R.string.tile_size_medium
    TileSize.Large -> R.string.tile_size_large
    TileSize.ExtraLarge -> R.string.tile_size_extra_large
}

/** A heading above a group of the options. */
@Composable
private fun Heading(text: String) {
    Text(
        text,
        Modifier.padding(start = 24.dp, end = 24.dp, top = 16.dp, bottom = 8.dp),
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

/** One button of a group of toggle buttons: chosen or not, and a tap on a chosen one does nothing. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Choice(chosen: Boolean, text: String, modifier: Modifier, onChoose: () -> Unit) {
    ToggleButton(
        checked = chosen,
        onCheckedChange = { if (it) onChoose() },
        modifier = modifier,
        contentPadding = PaddingValues(horizontal = 8.dp),
    ) {
        Text(text, textAlign = TextAlign.Center, maxLines = 2, style = MaterialTheme.typography.labelLarge)
    }
}

/** [count] buttons in a group, each as wide as the others. */
@Composable
private fun Group(content: @Composable (Modifier) -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 24.dp),
        horizontalArrangement = Arrangement.spacedBy(ButtonGroupDefaults.ConnectedSpaceBetween),
    ) {
        content(Modifier.weight(1f))
    }
}

/**
 * The view options' content, for both of its forms (docs/design/android-screens.md, "View
 * options"): the sorts the place offers as a radio list that scrolls, the directions of the
 * one in force (or the shuffle), and the tile size. A choice does not close it.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun ViewOptionsContent(
    state: GridState,
    tileSize: TileSize,
    onOrder: (GridOrder) -> Unit,
    onTileSize: (TileSize) -> Unit,
) {
    val order = state.order
    val random = remember { Random.Default }
    Column {
        Heading(stringResource(R.string.sort_by))
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState())) {
            for (option in sortOptions(state.sortable, state.ownOrder)) {
                val chosen = isChosen(option, order)
                Row(
                    Modifier
                        .fillMaxWidth()
                        .height(48.dp)
                        .selectable(chosen, role = Role.RadioButton) {
                            orderOnChoosing(option, order, random)?.let(onOrder)
                        }
                        .padding(horizontal = 24.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    RadioButton(chosen, onClick = null)
                    Spacer(Modifier.width(16.dp))
                    Text(option.text(), style = MaterialTheme.typography.bodyLarge, maxLines = 1)
                }
            }
        }
        HorizontalDivider(Modifier.padding(top = 8.dp))
        val field = (order as? GridOrder.Field)?.let { o -> state.sortable.firstOrNull { it.key.equals(o.key, ignoreCase = true) } }
        if (field != null) {
            Spacer(Modifier.height(16.dp))
            Group { each ->
                for (direction in directionsFor(field.kind)) {
                    Choice((order as GridOrder.Field).descending == direction.descending, stringResource(direction.label), each) {
                        onOrder(orderFor(field, direction.descending))
                    }
                }
            }
        } else if (order is GridOrder.Random) {
            Spacer(Modifier.height(16.dp))
            FilledTonalButton(
                onClick = { onOrder(shuffled(order, random)) },
                Modifier.fillMaxWidth().padding(horizontal = 24.dp),
            ) {
                Icon(painterResource(R.drawable.refresh), null, Modifier.size(18.dp))
                Spacer(Modifier.width(8.dp))
                Text(stringResource(R.string.shuffle_again))
            }
        }
        Heading(stringResource(R.string.tile_size))
        Group { each ->
            for (size in TileSize.entries) {
                Choice(size == tileSize, stringResource(size.label()), each) { onTileSize(size) }
            }
        }
        Spacer(Modifier.height(24.dp))
    }
}

/**
 * The view options: a sheet from the bottom under 600 dp (opened fully), a card from
 * 600 dp under the button, whose bounds in the window are [anchor], 360 dp wide with 28 dp
 * corners and no dimming. A tap outside, back or Escape closes either; a choice does not.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ViewOptions(
    wide: Boolean,
    state: GridState,
    tileSize: TileSize,
    anchor: IntRect,
    onOrder: (GridOrder) -> Unit,
    onTileSize: (TileSize) -> Unit,
    onClose: () -> Unit,
) {
    if (wide) {
        val gapPx = with(LocalDensity.current) { 4.dp.roundToPx() }
        val bottomInsetPx = WindowInsets.navigationBars.getBottom(LocalDensity.current)
        // The room under the button, which the card's height is held to: known once placed.
        var available by remember { mutableIntStateOf(Int.MAX_VALUE) }
        Popup(
            popupPositionProvider = remember(gapPx, bottomInsetPx, anchor) { BelowEnd(anchor, gapPx, bottomInsetPx) { available = it } },
            onDismissRequest = onClose,
            properties = PopupProperties(focusable = true),
        ) {
            Surface(
                Modifier.width(360.dp).heightIn(max = with(LocalDensity.current) { available.toDp() }),
                shape = androidx.compose.foundation.shape.RoundedCornerShape(28.dp),
                color = MaterialTheme.colorScheme.surfaceContainer,
                tonalElevation = 3.dp,
                shadowElevation = 3.dp,
            ) {
                ViewOptionsContent(state, tileSize, onOrder, onTileSize)
            }
        }
    } else {
        @Suppress("DEPRECATION")
        val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
        ModalBottomSheet(onDismissRequest = onClose, sheetState = sheetState) {
            Column(Modifier.fillMaxWidth().navigationBarsPadding()) {
                ViewOptionsContent(state, tileSize, onOrder, onTileSize)
            }
        }
    }
}

/** The view options button, `sort`: [onAnchor] is told its bounds in the window, which the card is placed by. */
@Composable
fun ViewOptionsButton(onClick: () -> Unit, onAnchor: (IntRect) -> Unit) {
    IconButton(
        onClick,
        Modifier.onGloballyPositioned {
            val bounds = it.boundsInWindow()
            onAnchor(IntRect(bounds.left.roundToInt(), bounds.top.roundToInt(), bounds.right.roundToInt(), bounds.bottom.roundToInt()))
        },
    ) {
        Icon(painterResource(R.drawable.sort), stringResource(R.string.view_options))
    }
}
