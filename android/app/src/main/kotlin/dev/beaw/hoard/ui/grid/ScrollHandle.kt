package dev.beaw.hoard.ui.grid

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitVerticalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.verticalDrag
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import android.text.format.DateFormat
import dev.beaw.hoard.core.GridState
import dev.beaw.hoard.core.Tile
import java.time.ZoneId
import java.util.Locale
import kotlin.math.roundToInt

/** The handle's visible width, and the least of its length and of its touch target, in dp. */
private val HANDLE_WIDTH = 4.dp
private val HANDLE_TARGET = 48.dp

/**
 * The scroll handle (docs/design/android-screens.md, "The scroll handle"), drawn over a grid
 * of [children] folder tiles and [items] item tiles across [columns] in every place: the
 * track is the grid's area between the bar's room ([topPadding]) and [bottomPadding]. It
 * measures every lazy item, the folder tiles and the filler among them, as the grid's rows (the
 * widest cell of a [widthPx]-wide grid with [gapPx] between), and a drag to a fraction scrolls to
 * the offset the handle then reads back as that fraction (`scrollTarget`).
 */
@Composable
fun BoxScope.ScrollHandle(
    holder: GridHolder,
    state: GridState,
    children: Int,
    items: Int,
    columns: Int,
    widthPx: Int,
    gapPx: Int,
    topPadding: Dp,
    bottomPadding: Dp,
) {
    val listState: LazyGridState = holder.listState
    val density = LocalDensity.current
    var viewport by remember { mutableStateOf(0f) }
    // Where the finger has put the handle, as a fraction of the grid; null while it is not held.
    var dragged by remember { mutableStateOf<Float?>(null) }
    val visible by produceState(false, listState) {
        snapshotFlow { listState.isScrollInProgress || dragged != null }.shownWhileActive().collect { value = it }
    }
    val shown by animateFloatAsState(if (visible) 1f else 0f, tween(300), label = "scroll handle")

    // The grid's real rows: the widest cell is the row's height (`sharedWidths` gives the first cells the extra pixel).
    val rowPx = (widthPx - gapPx * (columns - 1) + columns - 1) / columns
    val pitch = (rowPx + gapPx).toFloat()
    val content = contentHeight(rowsOf(children, items, columns), rowPx.toFloat(), gapPx.toFloat(), 0f)
    val first = listState.firstVisibleItemIndex
    val offset = lazyRow(first, children, columns) * pitch + listState.firstVisibleItemScrollOffset
    val minPx = with(density) { HANDLE_TARGET.toPx() }
    val geometry = handleGeometry(viewport, content, offset, minPx)

    val current by rememberUpdatedState(geometry)
    val currentViewport by rememberUpdatedState(viewport)
    val currentContent by rememberUpdatedState(content)
    val shape by rememberUpdatedState(Triple(children, columns, items))
    // The track and the handle's touch target, to read a finger's place on the track however the handle has moved.
    val places = remember { arrayOfNulls<LayoutCoordinates>(2) }

    Box(
        Modifier
            .align(Alignment.TopEnd)
            .padding(top = topPadding, bottom = bottomPadding)
            .fillMaxHeight()
            .width(HANDLE_TARGET)
            .onSizeChanged { viewport = it.height.toFloat() }
            .onGloballyPositioned { places[0] = it },
    ) {
        if (geometry != null && shown > 0f) {
            val top = dragged?.let { it * (viewport - geometry.length) } ?: geometry.top
            Row(
                Modifier
                    .align(Alignment.TopEnd)
                    .wrapContentWidth(Alignment.End, unbounded = true)
                    .offset { IntOffset(0, top.roundToInt()) }
                    .height(with(density) { geometry.length.toDp() })
                    .alpha(shown),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (dragged != null) HandleLabel(holder, state, children, columns, listState)
                // Only the handle takes touches: the rest of the strip is the grid's.
                Box(
                    Modifier
                        .width(HANDLE_TARGET)
                        .fillMaxHeight()
                        .onGloballyPositioned { places[1] = it }
                        .pointerInput(Unit) {
                            awaitEachGesture {
                                val down = awaitFirstDown(requireUnconsumed = false)
                                val handle = current ?: return@awaitEachGesture
                                val travel = currentViewport - handle.length
                                val start = if (travel > 0f) handle.top / travel else 0f
                                val onTrack = { change: PointerInputChange ->
                                    val track = places[0]
                                    val target = places[1]
                                    if (track != null && target != null) track.localPositionOf(target, change.position).y else change.position.y
                                }
                                val origin = onTrack(down)
                                val slop = awaitVerticalTouchSlopOrCancellation(down.id) { change, _ -> change.consume() }
                                    ?: return@awaitEachGesture
                                verticalDrag(slop.id) { change ->
                                    change.consume()
                                    val fraction = draggedFraction(start, onTrack(change) - origin, currentViewport, handle.length)
                                    dragged = fraction
                                    val (kids, across, count) = shape
                                    val goal = scrollTarget(fraction, currentViewport, currentContent, pitch, kids, count, across)
                                    listState.requestScrollToItem(goal.index, goal.offset)
                                }
                                dragged = null
                            }
                        },
                    contentAlignment = Alignment.CenterEnd,
                ) {
                    Box(
                        Modifier
                            .width(HANDLE_WIDTH)
                            .fillMaxHeight()
                            .clip(RoundedCornerShape(HANDLE_WIDTH / 2))
                            .background(MaterialTheme.colorScheme.onSurfaceVariant),
                    )
                }
            }
        }
    }
}

/**
 * Beside the handle while it is dragged: where the grid is, from the item at the top of the
 * view. Its last text stays until the tile at that position loads, and a position in the folder
 * tiles says nothing.
 */
@Composable
private fun HandleLabel(holder: GridHolder, state: GridState, children: Int, columns: Int, listState: LazyGridState) {
    val kind = labelKind(state.order, state.sortable)
    val position = lazyToPosition(listState.firstVisibleItemIndex, children, columns)
    // Read for its change: a tile loading changes the label.
    holder.view?.state?.tilesVersion
    val tile = holder.logic.tiles(position, 1).firstOrNull() ?: Tile.Waiting
    val locale = Locale.getDefault()
    val pattern = remember(locale) { DateFormat.getBestDateTimePattern(locale, "yLLLL") }
    val last = remember { arrayOfNulls<String>(1) }
    val text = labelAt(kind, position, children, tile, ZoneId.systemDefault(), locale, pattern, last[0])
    SideEffect { last[0] = text }
    if (text != null) {
        Surface(
            shape = RoundedCornerShape(16.dp),
            color = MaterialTheme.colorScheme.inverseSurface,
            contentColor = MaterialTheme.colorScheme.inverseOnSurface,
        ) {
            Text(text, Modifier.padding(horizontal = 16.dp, vertical = 8.dp), style = MaterialTheme.typography.titleMedium, maxLines = 1)
        }
    }
}
