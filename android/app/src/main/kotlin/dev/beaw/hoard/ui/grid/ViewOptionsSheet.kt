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
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.BottomSheetDefaults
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
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.platform.LocalWindowInfo
import dev.beaw.hoard.ui.library.cardPlace
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupProperties
import dev.beaw.hoard.R
import dev.beaw.hoard.core.GridOrder
import dev.beaw.hoard.core.GridState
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

/** The least height of the sort list: about three rows, however short the window. */
private val SORT_LIST_MIN = 144.dp

/** The least height of the card: the sort list's least and the controls under it. */
private val CARD_MIN = 420.dp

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

/** Where a button is in its group, which shapes its corners. */
private enum class Place { Leading, Middle, Trailing }

/** One button of a connected group of toggle buttons: chosen or not, and a tap on a chosen one does nothing. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Choice(chosen: Boolean, text: String, place: Place, modifier: Modifier, onChoose: () -> Unit) {
    ToggleButton(
        checked = chosen,
        onCheckedChange = { if (it) onChoose() },
        modifier = modifier.semantics { role = Role.RadioButton },
        shapes = when (place) {
            Place.Leading -> ButtonGroupDefaults.connectedLeadingButtonShapes()
            Place.Middle -> ButtonGroupDefaults.connectedMiddleButtonShapes()
            Place.Trailing -> ButtonGroupDefaults.connectedTrailingButtonShapes()
        },
        contentPadding = PaddingValues(horizontal = 4.dp),
    ) {
        Text(text, textAlign = TextAlign.Center, maxLines = 1, softWrap = false, style = MaterialTheme.typography.labelLarge)
    }
}

/** The place of the button at [index] of [count] in a group. */
private fun placeIn(index: Int, count: Int): Place = when (index) {
    0 -> Place.Leading
    count - 1 -> Place.Trailing
    else -> Place.Middle
}

/**
 * A connected button group built as a `Row`, its buttons as wide as each other: `ButtonGroup`
 * moves the items that do not fit into an overflow menu, and these must all show.
 */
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
        Column(
            Modifier
                .weight(1f, fill = false)
                .heightIn(min = SORT_LIST_MIN)
                .verticalScroll(rememberScrollState())
                .selectableGroup(),
        ) {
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
        val field = directionField(order, state.sortable)
        if (field != null && order is GridOrder.Field) {
            Spacer(Modifier.height(16.dp))
            Group { each ->
                val directions = directionsFor(field.kind)
                directions.forEachIndexed { index, direction ->
                    Choice(order.descending == direction.descending, stringResource(direction.label), placeIn(index, directions.size), each) {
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
            TileSize.entries.forEachIndexed { index, size ->
                Choice(size == tileSize, stringResource(size.label()), placeIn(index, TileSize.entries.size), each) { onTileSize(size) }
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
        // Not shown until the button's place is known, or it would sit against the left edge.
        if (anchor == IntRect.Zero) return
        val density = LocalDensity.current
        val gapPx = with(density) { 4.dp.roundToPx() }
        val marginPx = with(density) { 16.dp.roundToPx() }
        val bottomInsetPx = WindowInsets.navigationBars.getBottom(density)
        val windowHeight = LocalWindowInfo.current.containerSize.height
        val spot = cardSpot(anchor.bottom, windowHeight, bottomInsetPx, marginPx, gapPx, with(density) { CARD_MIN.roundToPx() })
        Popup(
            popupPositionProvider = remember(anchor, spot) { CardUnder(anchor, spot.y, bottomInsetPx, gapPx) },
            onDismissRequest = onClose,
            properties = PopupProperties(focusable = true),
        ) {
            Surface(
                Modifier.width(360.dp).heightIn(max = with(density) { spot.maxHeight.toDp() }),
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
        // M3 pads a sheet's content by the part of the status bar it covers (its window insets
        // are consumed by the sheet's offset), so that padding grows during the last of the
        // slide in and squeezes the list under the footer. The sheet gets the bottom insets
        // only, and the content pads the status bar's full height, read here as a number,
        // with its own handle under it, so the whole content moves as one.
        val density = LocalDensity.current
        val statusBar = with(density) { WindowInsets.statusBars.getTop(density).toDp() }
        ModalBottomSheet(
            onDismissRequest = onClose,
            sheetState = sheetState,
            dragHandle = null,
            contentWindowInsets = { WindowInsets.navigationBars },
        ) {
            Column(
                Modifier
                    .fillMaxWidth()
                    .padding(top = statusBar),
            ) {
                BottomSheetDefaults.DragHandle(Modifier.align(Alignment.CenterHorizontally))
                ViewOptionsContent(state, tileSize, onOrder, onTileSize)
            }
        }
    }
}

/** What opens the view options and tells where the card is placed: the button's, or a chip's. */
class OptionsControls(val open: () -> Unit, val anchor: (IntRect) -> Unit)

/** Tells [onAnchor] the bounds of this part in the window, which the card is placed by. */
fun Modifier.reportAnchor(onAnchor: (IntRect) -> Unit): Modifier = onGloballyPositioned {
    val bounds = it.boundsInWindow()
    onAnchor(IntRect(bounds.left.roundToInt(), bounds.top.roundToInt(), bounds.right.roundToInt(), bounds.bottom.roundToInt()))
}

/** The view options button, `sort`: [onAnchor] is told its bounds in the window, which the card is placed by. */
@Composable
fun ViewOptionsButton(onClick: () -> Unit, onAnchor: (IntRect) -> Unit) {
    IconButton(onClick, Modifier.reportAnchor(onAnchor)) {
        Icon(painterResource(R.drawable.sort), stringResource(R.string.view_options))
    }
}

/** The card's place: at the anchor's end, at the [y] [cardSpot] gave. */
private class CardUnder(
    private val anchor: IntRect,
    private val y: Int,
    private val bottomInsetPx: Int,
    private val gapPx: Int,
) : PopupPositionProvider {
    override fun calculatePosition(
        anchorBounds: IntRect,
        windowSize: IntSize,
        layoutDirection: LayoutDirection,
        popupContentSize: IntSize,
    ): IntOffset {
        val place = cardPlace(
            anchor.left, anchor.right, anchor.bottom, windowSize.width, windowSize.height,
            popupContentSize.width, gapPx, bottomInsetPx, layoutDirection == LayoutDirection.Ltr,
        )
        return IntOffset(place.x, y)
    }
}
