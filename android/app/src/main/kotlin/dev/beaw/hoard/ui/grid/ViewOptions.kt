// The view options' and the scroll handle's rules, with no Android types so host tests run
// them (docs/design/android-screens.md, "View options" and "The scroll handle").
package dev.beaw.hoard.ui.grid

import androidx.annotation.StringRes
import dev.beaw.hoard.R
import dev.beaw.hoard.core.GridOrder
import dev.beaw.hoard.core.SortField
import dev.beaw.hoard.core.SortKind
import dev.beaw.hoard.core.SortValue
import dev.beaw.hoard.core.Tile
import java.text.BreakIterator
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.ceil
import kotlin.math.roundToInt
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.transformLatest
import kotlin.random.Random

// --- The sorts ---

/** What a sort is called: a string of the catalog, or the words the library gave it. */
sealed interface SortLabel {
    data class Catalog(@StringRes val id: Int) : SortLabel
    data class Text(val text: String) : SortLabel
}

private val BUILT_IN_NAMES = mapOf(
    "title" to R.string.sort_title,
    "description" to R.string.sort_description,
    "artist" to R.string.sort_artist,
    "album" to R.string.sort_album,
    "source" to R.string.sort_source,
    "rating" to R.string.sort_rating,
    "date" to R.string.sort_date,
    "added" to R.string.sort_added,
    "added_by" to R.string.sort_added_by,
    "changed" to R.string.sort_changed,
    "changed_by" to R.string.sort_changed_by,
    "kind" to R.string.sort_kind,
    "type" to R.string.sort_type,
    "size" to R.string.sort_size,
    "width" to R.string.sort_width,
    "height" to R.string.sort_height,
    "duration" to R.string.sort_duration,
    "pages" to R.string.sort_pages,
)

/** A custom field's name, a built-in key's name in the catalog, and a key this build does not know as it is. */
fun sortName(field: SortField): SortLabel =
    field.name?.let { SortLabel.Text(it) }
        ?: BUILT_IN_NAMES[field.key]?.let { SortLabel.Catalog(it) }
        ?: SortLabel.Text(field.key)

/** A row of the Sort by list. */
sealed interface SortOption {
    /** A regular collection's own order. */
    data object OwnOrder : SortOption
    data class Field(val field: SortField) : SortOption
    data object Random : SortOption
}

/** The options of a place: its own order first when it has one, the core's fields in its order, then Random. */
fun sortOptions(sortable: List<SortField>, ownOrder: Boolean): List<SortOption> =
    listOfNotNull(SortOption.OwnOrder.takeIf { ownOrder }) + sortable.map { SortOption.Field(it) } + SortOption.Random

/** Whether [option] is the one [order], the order in force, is. */
fun isChosen(option: SortOption, order: GridOrder?): Boolean = when (option) {
    SortOption.OwnOrder -> order is GridOrder.Collection
    SortOption.Random -> order is GridOrder.Random
    is SortOption.Field -> order is GridOrder.Field && order.key.equals(option.field.key, ignoreCase = true)
}

/** The field the order in force is by, which the direction buttons are for; null when the place does not list its key. */
fun directionField(order: GridOrder?, sortable: List<SortField>): SortField? =
    (order as? GridOrder.Field)?.let { o -> sortable.firstOrNull { it.key.equals(o.key, ignoreCase = true) } }

// --- Directions ---

/** One of the two buttons that say which way a field is ordered. */
data class Direction(@StringRes val label: Int, val descending: Boolean)

/** The two directions of a field of [kind] in the order shown, each worded for it. */
fun directionsFor(kind: SortKind): List<Direction> = when (kind) {
    SortKind.DATE -> listOf(
        Direction(R.string.direction_newest_first, true),
        Direction(R.string.direction_oldest_first, false),
    )
    SortKind.TEXT -> listOf(
        Direction(R.string.direction_a_to_z, false),
        Direction(R.string.direction_z_to_a, true),
    )
    SortKind.NUMBER -> listOf(
        Direction(R.string.direction_highest_first, true),
        Direction(R.string.direction_lowest_first, false),
    )
    SortKind.SIZE -> listOf(
        Direction(R.string.direction_largest_first, true),
        Direction(R.string.direction_smallest_first, false),
    )
    else -> listOf(
        Direction(R.string.direction_ascending, false),
        Direction(R.string.direction_descending, true),
    )
}

/** Whether a field of [kind] starts descending: dates, numbers and sizes do, the rest ascend. */
fun firstDirection(kind: SortKind): Boolean = directionsFor(kind).first().descending

fun orderFor(field: SortField, descending: Boolean): GridOrder = GridOrder.Field(field.key, descending)

/** A shuffle with a seed from [random], other than the one [current] has. */
fun shuffled(current: GridOrder?, random: Random): GridOrder {
    val old = (current as? GridOrder.Random)?.seed
    var seed: UInt
    do {
        seed = random.nextInt().toUInt()
    } while (seed == old)
    return GridOrder.Random(seed)
}

/** The order that choosing [option] sets, or null when it is the one in force. */
fun orderOnChoosing(option: SortOption, current: GridOrder?, random: Random): GridOrder? =
    if (isChosen(option, current)) {
        null
    } else {
        when (option) {
            SortOption.OwnOrder -> GridOrder.Collection
            SortOption.Random -> shuffled(current, random)
            is SortOption.Field -> orderFor(option.field, firstDirection(option.field.kind))
        }
    }

// --- The card ---

/** Where the card goes vertically and how tall it may be, in pixels. */
data class CardSpot(val y: Int, val maxHeight: Int)

/**
 * The card under a button whose bottom is [anchorBottom] in a window [windowHeight] high with
 * [bottomInset] below and [margin] kept clear: its top [gap] under the button and as tall as the
 * room there, or, when that is less than [minHeight], moved up only as far as it needs.
 */
fun cardSpot(anchorBottom: Int, windowHeight: Int, bottomInset: Int, margin: Int, gap: Int, minHeight: Int): CardSpot {
    val floor = windowHeight - bottomInset - margin
    val top = anchorBottom + gap
    if (floor - top >= minHeight) return CardSpot(top, floor - top)
    val y = maxOf(margin, floor - minHeight)
    return CardSpot(y, (floor - y).coerceAtLeast(0))
}

// --- The scroll handle ---

/** Where the handle is drawn on a track: its length and the distance of its top from the track's. */
data class HandleGeometry(val length: Float, val top: Float)

/**
 * The handle for a grid of [content] in a [viewport], scrolled by [offset], all in pixels: as
 * long as the part in view, at least [minPx] (never past the track), at the same fraction of
 * its travel as the grid is of its own. Null when the grid fits.
 */
fun handleGeometry(viewport: Float, content: Float, offset: Float, minPx: Float): HandleGeometry? {
    if (viewport <= 0f || content <= viewport) return null
    val length = (viewport * viewport / content).coerceIn(minOf(minPx, viewport), viewport)
    val fraction = (offset / (content - viewport)).coerceIn(0f, 1f)
    return HandleGeometry(length, fraction * (viewport - length))
}

/** The fraction a drag of [dy] pixels from [start] reaches, the handle of [length] travelling the rest of the [viewport]. */
fun draggedFraction(start: Float, dy: Float, viewport: Float, length: Float): Float {
    val travel = viewport - length
    return if (travel <= 0f) start else (start + dy / travel).coerceIn(0f, 1f)
}

/** The rows of a grid of [children] folder tiles then [items] item tiles across [columns]. */
fun rowsOf(children: Int, items: Int, columns: Int): Int = rowsFor(children, columns) + rowsFor(items, columns)

private fun rowsFor(count: Int, columns: Int): Int = if (count <= 0) 0 else ceil(count.toFloat() / columns).toInt()

/** The row of the lazy item [index]: the filler is in the last folder tiles' row. */
fun lazyRow(index: Int, children: Int, columns: Int): Int {
    val filler = fillerAfter(children, columns)
    return when {
        index < children -> index / columns
        index < children + filler -> rowsFor(children, columns) - 1
        else -> rowsFor(children, columns) + (index - children - filler) / columns
    }
}

/** The lazy item that begins [row]: the inverse of [lazyRow], the filler counted. */
fun firstIndexOfRow(row: Int, children: Int, columns: Int): Int {
    val folderRows = rowsFor(children, columns)
    return if (row < folderRows) row * columns else children + fillerAfter(children, columns) + (row - folderRows) * columns
}

/** A scroll to a lazy item and how far into it, in pixels. */
data class ScrollTarget(val index: Int, val offset: Int)

/**
 * Where a drag to [fraction] of the grid scrolls to: the offset `fraction * (content - viewport)`
 * (what [handleGeometry] reads back as the same fraction), as a row of pitch [pitch] (its height and
 * the gap), that row's first lazy item and the pixels into it.
 */
fun scrollTarget(fraction: Float, viewport: Float, content: Float, pitch: Float, children: Int, items: Int, columns: Int): ScrollTarget {
    val rows = rowsOf(children, items, columns)
    if (rows == 0 || pitch <= 0f) return ScrollTarget(0, 0)
    val offset = (fraction.coerceIn(0f, 1f) * (content - viewport)).coerceAtLeast(0f)
    val row = (offset / pitch).toInt().coerceIn(0, rows - 1)
    return ScrollTarget(firstIndexOfRow(row, children, columns), (offset - row * pitch).roundToInt().coerceAtLeast(0))
}

/** The height of [rows] rows of [rowPx] with [gapPx] between and [paddingPx] around, in pixels. */
fun contentHeight(rows: Int, rowPx: Float, gapPx: Float, paddingPx: Float): Float =
    if (rows <= 0) 0f else rows * rowPx + (rows - 1) * gapPx + paddingPx

/** How long the handle stays after the grid stops, in milliseconds. */
const val HANDLE_FADE_MS = 1500L

/**
 * Whether the handle is shown, from whether the grid is scrolling or the handle dragged:
 * at once with the activity and [afterMs] after it stops. [wait] is the time, which a test
 * gives its own.
 */
@OptIn(ExperimentalCoroutinesApi::class)
fun Flow<Boolean>.shownWhileActive(afterMs: Long = HANDLE_FADE_MS, wait: suspend (Long) -> Unit = { delay(it) }): Flow<Boolean> =
    transformLatest { active ->
        if (active) {
            emit(true)
        } else {
            wait(afterMs)
            emit(false)
        }
    }.distinctUntilChanged()

// --- The label ---

/** What the order in force says at the handle. */
enum class LabelKind { Date, Title, None }

/** A date for an order by a date field, the first letter for an order by title, else nothing. */
fun labelKind(order: GridOrder?, sortable: List<SortField>): LabelKind {
    val key = (order as? GridOrder.Field)?.key ?: return LabelKind.None
    if (key.equals("title", ignoreCase = true)) return LabelKind.Title
    val field = sortable.firstOrNull { it.key.equals(key, ignoreCase = true) }
    return if (field?.kind == SortKind.DATE) LabelKind.Date else LabelKind.None
}

/**
 * The label for an item's sort [value]: the month and year in [zone] as [datePattern] writes them for
 * [locale] ("March 2026"; the device's best pattern for the skeleton `yLLLL`), or the first letter, or null.
 */
fun handleLabel(kind: LabelKind, value: SortValue?, zone: ZoneId, locale: Locale, datePattern: String): String? = when (kind) {
    LabelKind.None -> null
    LabelKind.Date -> (value as? SortValue.Integer)?.let {
        DateTimeFormatter.ofPattern(datePattern, locale).format(Instant.ofEpochMilli(it.value).atZone(zone))
    }
    LabelKind.Title -> (value as? SortValue.Text)?.let { firstLetter(it.value, locale) }
}

/** The first grapheme of [text], uppercased; null when it is empty. */
private fun firstLetter(text: String, locale: Locale): String? {
    if (text.isEmpty()) return null
    val breaks = BreakIterator.getCharacterInstance(locale)
    breaks.setText(text)
    return text.substring(0, breaks.next()).uppercase(locale)
}

/**
 * The label for the tile at core [position] at the top of the view: nothing among the
 * [children] folder tiles or in an order with none, the [last] text until [tile] loads, else
 * the tile's own.
 */
fun labelAt(
    kind: LabelKind,
    position: Int,
    children: Int,
    tile: Tile,
    zone: ZoneId,
    locale: Locale,
    datePattern: String,
    last: String?,
): String? = when {
    kind == LabelKind.None || position < children -> null
    tile is Tile.Item -> handleLabel(kind, tile.item.sortValue, zone, locale, datePattern)
    else -> last
}
