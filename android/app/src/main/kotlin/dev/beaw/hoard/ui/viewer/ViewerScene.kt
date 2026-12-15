// The viewer drawn over the library's frame, which stays under it, and what the grid tells it
// of its tiles for the grow and the shrink (docs/design/android.md, "The app's structure").
package dev.beaw.hoard.ui.viewer

import androidx.compose.runtime.Composable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.geometry.Rect
import androidx.navigation3.runtime.NavEntry
import androidx.navigation3.scene.OverlayScene
import androidx.navigation3.scene.Scene
import androidx.navigation3.scene.SceneStrategy
import androidx.navigation3.scene.SceneStrategyScope
import coil3.memory.MemoryCache

/** The metadata of the viewer's entry: it is drawn as an overlay over the entries beneath it. */
const val OVERLAY_ENTRY = "hoard.overlay"

/**
 * The content key of an overlay entry for [key]: what its scene is keyed by, and what its exit is
 * registered under in [ViewerExits]. A string, so its saved state can be kept.
 */
fun overlayContentKey(key: Any): String = "overlay:$key"

/**
 * Draws an entry marked [OVERLAY_ENTRY] over the scene of the entries beneath it, which stay
 * composed: the grid is under the viewer, for the grow, the shrink and a swipe down. When the
 * entry is popped it stays until [ViewerExits.leave] has run its exit.
 */
class OverlaySceneStrategy<T : Any>(private val exits: ViewerExits) : SceneStrategy<T> {
    override fun SceneStrategyScope<T>.calculateScene(entries: List<NavEntry<T>>): Scene<T>? {
        val last = entries.lastOrNull() ?: return null
        if (entries.size < 2 || last.metadata[OVERLAY_ENTRY] != true) return null
        return EntryOverlay(last.contentKey, last, entries.dropLast(1), exits)
    }
}

private class EntryOverlay<T : Any>(
    override val key: Any,
    private val entry: NavEntry<T>,
    override val previousEntries: List<NavEntry<T>>,
    private val exits: ViewerExits,
) : OverlayScene<T> {
    override val entries: List<NavEntry<T>> = listOf(entry)
    override val overlaidEntries: List<NavEntry<T>> = previousEntries
    override val content: @Composable () -> Unit = { entry.Content() }

    override suspend fun onRemove() = exits.leave(key)

    override fun equals(other: Any?): Boolean =
        other is EntryOverlay<*> && key == other.key && entry == other.entry && previousEntries == other.previousEntries

    override fun hashCode(): Int = (key.hashCode() * 31 + entry.hashCode()) * 31 + previousEntries.hashCode()
}

/** The exit each overlay entry runs once popped, by its content key, before it leaves composition. */
class ViewerExits {
    private val exits = HashMap<Any, suspend () -> Unit>()

    fun register(key: Any, exit: suspend () -> Unit) {
        exits[key] = exit
    }

    fun unregister(key: Any, exit: suspend () -> Unit) {
        if (exits[key] === exit) exits.remove(key)
    }

    /**
     * Whether the entry whose content key is given is still on the back stack: set by the
     * navigation. An entry covered by a page pushed over it leaves composition but is not popped,
     * and runs no exit.
     */
    var onStack: (Any) -> Boolean = { false }

    suspend fun leave(key: Any) {
        if (onStack(key)) return
        exits.remove(key)?.invoke()
    }
}

/** What a tile last told of its item: where it is in the window, and its thumbnail as loaded. */
class TileSpot(val bounds: Rect)

/** A thumbnail a tile loaded: its key in Coil's memory cache and its size, for the viewer's placeholder and its fit. */
class LoadedThumbnail(val key: MemoryCache.Key?, val width: Int, val height: Int)

/**
 * Where each item's tile is in the window, as the grid under the viewer lays it out, and the
 * thumbnail each tile loaded. Read when the viewer grows from a tile and shrinks into one.
 * Plain maps: written as tiles are placed, read by the frame that animates.
 */
class TileSpots {
    private val spots = HashMap<String, Pair<Any, TileSpot>>()
    private val thumbnails = HashMap<String, Pair<Any, LoadedThumbnail>>()

    /** The tile [owner] of the item [itemId] is at [bounds] in the window. */
    fun place(itemId: String, owner: Any, bounds: Rect) {
        spots[itemId] = owner to TileSpot(bounds)
    }

    /** The tile [owner] left composition: what it told is forgotten, unless another tile has told since. */
    fun remove(itemId: String, owner: Any) {
        if (spots[itemId]?.first === owner) spots.remove(itemId)
        if (thumbnails[itemId]?.first === owner) thumbnails.remove(itemId)
    }

    fun spot(itemId: String): TileSpot? = spots[itemId]?.second

    /** The tile [owner] of the item [itemId] loaded [thumbnail]. */
    fun loaded(itemId: String, owner: Any, thumbnail: LoadedThumbnail) {
        thumbnails[itemId] = owner to thumbnail
    }

    fun thumbnail(itemId: String): LoadedThumbnail? = thumbnails[itemId]?.second
}

/** The tiles' spots, for the grids to tell and the viewer to read; none outside the app's navigation. */
val LocalTileSpots = staticCompositionLocalOf<TileSpots?> { null }
