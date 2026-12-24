// A tile's rules, with no Android types so host tests run them
// (docs/design/android-screens.md, "Tiles").
package dev.beaw.hoard.ui.grid

import dev.beaw.hoard.ui.Ask
import dev.beaw.hoard.core.ChildKind
import dev.beaw.hoard.core.GridChild
import dev.beaw.hoard.core.GridItem
import dev.beaw.hoard.core.HttpRequest
import dev.beaw.hoard.core.ItemKind
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.Thumbnails
import java.util.concurrent.ConcurrentHashMap
import kotlin.math.ceil

/** The gap between tiles, in dp. */
const val TILE_GAP_DP = 3

/** The four sizes, each the most a tile's side may measure, in dp. */
enum class TileSize(val dp: Int) { Small(90), Medium(120), Large(180), ExtraLarge(240) }

/**
 * How many columns a grid [widthDp] wide has at [size]: as few as keep a tile at or under
 * its size, the tiles sharing the width evenly with the gap between them.
 */
fun gridColumns(widthDp: Float, size: TileSize): Int =
    ceil((widthDp + TILE_GAP_DP) / (size.dp + TILE_GAP_DP)).toInt().coerceAtLeast(1)

/** The thumbnail's side the server offers nearest above a tile of [tilePx], in pixels. */
const val SMALL_THUMBNAIL_PX = 256

/** The request for the thumbnail a tile [tilePx] wide needs: 256 pixels up to 256, else 512. */
fun thumbnailRequest(thumbnails: Thumbnails, tilePx: Int): HttpRequest =
    if (tilePx <= SMALL_THUMBNAIL_PX) thumbnails.small else thumbnails.large

/** What a tile's badge says, for what is not a still image. */
sealed interface TileBadge {
    data class Video(val lengthMs: ULong) : TileBadge
    data class Sound(val lengthMs: ULong) : TileBadge
    data class Pages(val count: UInt) : TileBadge
    data object Animation : TileBadge
}

/** A video or a sound with a length, an animation, an item of several pages, else none. */
fun badgeOf(item: GridItem): TileBadge? {
    val length = item.durationMs
    return when {
        item.kind == ItemKind.VIDEO && length != null -> TileBadge.Video(length)
        item.kind == ItemKind.AUDIO && length != null -> TileBadge.Sound(length)
        item.kind == ItemKind.ANIMATION -> TileBadge.Animation
        item.pageCount > 1u -> TileBadge.Pages(item.pageCount)
        else -> null
    }
}

/** A length as `0:05`, `12:34` or `1:02:03`, the seconds rounded down. */
fun lengthText(ms: ULong): String {
    val seconds = ms / 1000uL
    val (hours, minutes, rest) = Triple(seconds / 3600uL, seconds / 60uL % 60uL, seconds % 60uL)
    val two = rest.toString().padStart(2, '0')
    return if (hours > 0uL) "$hours:${minutes.toString().padStart(2, '0')}:$two" else "$minutes:$two"
}

/** The icon of a tile with no thumbnail, by what the item is. */
enum class KindIcon { Image, Video, Sound, Missing }

fun kindIcon(kind: ItemKind): KindIcon = when (kind) {
    ItemKind.IMAGE, ItemKind.ANIMATION -> KindIcon.Image
    ItemKind.VIDEO -> KindIcon.Video
    ItemKind.AUDIO -> KindIcon.Sound
    ItemKind.OTHER -> KindIcon.Missing
}

/**
 * The thumbnails the library answered 404 for: it has none, so one is never asked for
 * again while the process lives, reloads included (docs/design/android-screens.md,
 * "Tiles"). One for the process; a failure of any other kind is not kept here, and is
 * asked for again at the grid's next reload.
 */
class MissingThumbnails {
    private val missing = ConcurrentHashMap.newKeySet<String>()

    fun isMissing(key: String): Boolean = key in missing

    fun markMissing(key: String) {
        missing.add(key)
    }
}

/** What a screen reader says of an item, apart from the words: its kind and what it adds. */
sealed interface TileSpeech {
    /** A still image or any other file: the title alone. */
    data object Plain : TileSpeech

    /** A video, with its length when it is known. */
    data class Video(val lengthMs: ULong?) : TileSpeech

    /** A sound, with its length when it is known. */
    data class Sound(val lengthMs: ULong?) : TileSpeech
    data object Animation : TileSpeech
    data class Pages(val count: UInt) : TileSpeech
}

/** The parts of an item's description after its title (docs/design/android-screens.md, "Tiles"). */
fun speechOf(item: GridItem): TileSpeech = when {
    item.kind == ItemKind.VIDEO -> TileSpeech.Video(item.durationMs)
    item.kind == ItemKind.AUDIO -> TileSpeech.Sound(item.durationMs)
    item.kind == ItemKind.ANIMATION -> TileSpeech.Animation
    item.pageCount > 1u -> TileSpeech.Pages(item.pageCount)
    else -> TileSpeech.Plain
}

/**
 * The thumbnails that failed for a reason other than 404, with the reload count each
 * failed at: one is shown as failed until the grid's next reload, wherever the tile
 * has been scrolled to meanwhile.
 */
class ThumbnailFailures {
    private val failedAt = ConcurrentHashMap<String, Pair<Ask, Int>>()

    fun fail(key: String, ask: Ask, reloads: Int) {
        failedAt[key] = ask to reloads
    }

    /** A request or a count other than the failed one's forgets it: the core gave a new one, or again. */
    fun failed(key: String, ask: Ask, reloads: Int): Boolean {
        val (failed, at) = failedAt[key] ?: return false
        if (failed != ask) {
            failedAt.remove(key)
            return false
        }
        return at == reloads
    }
}

/** A folder tile's text: the grid's body or label styles. */
enum class FolderText { Body, Label }

/** What a folder tile is drawn with: its icon's side in dp, its text, and its padding in dp. */
data class FolderStyle(val iconDp: Int, val text: FolderText, val paddingDp: Int)

/** The narrowest a folder tile may be and still get the large style, in dp. */
const val FOLDER_LARGE_DP = 100

/** A tile 100 dp or wider has the large style; a narrower one the small, so nothing is clipped. */
fun folderStyle(tileDp: Int): FolderStyle =
    if (tileDp >= FOLDER_LARGE_DP) FolderStyle(32, FolderText.Body, 8) else FolderStyle(24, FolderText.Label, 4)

/** The icon of a folder tile. */
enum class FolderIcon { Folder, SmartFolder, Tag }

/** `folder` for a collection, `filter_alt` for a smart one, `sell` for a tag, `folder` for a kind this build does not know. */
fun folderIcon(kind: ChildKind): FolderIcon = when (kind) {
    ChildKind.REGULAR, ChildKind.OTHER -> FolderIcon.Folder
    ChildKind.SMART -> FolderIcon.SmartFolder
    ChildKind.TAG -> FolderIcon.Tag
}

/** The place a folder tile opens: a tag's, or a collection's. */
fun placeOfChild(child: GridChild): Place =
    if (child.kind == ChildKind.TAG) Place.Tag(child.id) else Place.Collection(child.id)

// Folder tiles and items share one lazy grid in the item tiles' columns: one lazy item for
// each folder tile, then a filler spanning the rest of their last row when it is short, so
// the items begin on a new row, then the items. The core counts positions of tiles, children
// first (`GridModel.tiles`); these map between them and the lazy grid's indices. [children]
// is the core's children count.

/** The lazy items after the [children] folder tiles that fill the rest of their last row: 0 or 1. */
fun fillerAfter(children: Int, columns: Int): Int = if (children % columns == 0) 0 else 1

/** The core's position of the tile in the lazy item [index]; the filler's is the first item's. */
fun lazyToPosition(index: Int, children: Int, columns: Int): Int =
    if (index < children) index else maxOf(children, index - fillerAfter(children, columns))

/** The lazy item that holds the tile at core position [position]. */
fun positionToLazy(position: Int, children: Int, columns: Int): Int =
    if (position < children) position else position + fillerAfter(children, columns)

/**
 * The core positions in view when the lazy items [firstIndex] to [lastIndex] are: where they
 * start and how many. The filler counts as the first item's position.
 */
fun positionsShown(firstIndex: Int, lastIndex: Int, children: Int, columns: Int): Pair<Int, Int> {
    val first = lazyToPosition(firstIndex, children, columns)
    val last = lazyToPosition(lastIndex, children, columns)
    return first to (last - first + 1).coerceAtLeast(0)
}

/** The lazy item to scroll to so the tile at [firstIndex] with [previous] columns stays in view at [columns]. */
fun columnChangeTarget(firstIndex: Int, children: Int, previous: Int, columns: Int): Int =
    positionToLazy(lazyToPosition(firstIndex, children, previous), children, columns)
