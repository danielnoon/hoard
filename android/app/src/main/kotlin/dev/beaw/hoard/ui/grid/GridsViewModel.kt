package dev.beaw.hoard.ui.grid

import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.beaw.hoard.core.GridException
import dev.beaw.hoard.core.GridOrder
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.Place
import androidx.compose.runtime.mutableIntStateOf
import dev.beaw.hoard.core.ShellConnection
import dev.beaw.hoard.ui.library.connectionStartsOver
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach

/**
 * One grid on screen: its logic, what it draws, and where it is scrolled. The scroll
 * position is kept here, with the grid, so a tab left and returned to is where it was and
 * the frame can say where the shown one is.
 */
class GridHolder(val logic: GridLogic, startPosition: Int, scope: kotlinx.coroutines.CoroutineScope) {
    /** Where the grid is scrolled, in lazy items: see [firstPosition] for the core's position. */
    val listState = LazyGridState()

    /**
     * How many pages are drawing this grid now: it is not closed while any is, except by
     * [GridsViewModel.startOver], which closes it under them: its logic guards being closed,
     * so a page's window blanks for a frame at most, until the pages make new grids.
     */
    var attached = 0
        internal set

    /** The core position to scroll to once the grid is drawn, for a place opened at one. */
    private var pendingPosition: Int? = startPosition.takeIf { it > 0 }

    /** How many columns the grid was last drawn with; 0 before it was. */
    private var columns = 0

    /** The core's position of the first tile in view: what the frame keeps. */
    fun firstPosition(): Int {
        pendingPosition?.let { return it }
        val children = (view?.state?.childrenCount ?: 0uL).coerceAtMost(Int.MAX_VALUE.toULong()).toInt()
        return lazyToPosition(listState.firstVisibleItemIndex, children, columns.coerceAtLeast(1))
    }

    /**
     * Called as the grid is drawn with [columns] across and [children] folder tiles: the lazy item to scroll to, when the position the place opened at is to be
     * reached, or the columns changed and the tile in view keeps its place.
     */
    fun settle(children: Int, columns: Int): Int? {
        val pending = pendingPosition
        val previous = this.columns
        this.columns = columns
        return when {
            pending != null -> {
                pendingPosition = null
                positionToLazy(pending, children, columns)
            }
            previous != 0 && previous != columns ->
                columnChangeTarget(listState.firstVisibleItemIndex, children, previous, columns)
            else -> null
        }
    }

    /** What the grid draws; null until its first state. */
    var view by mutableStateOf<GridView?>(null)
        private set

    /** The reloads asked for so far, which end an earlier failure of a thumbnail. */
    var reloads by mutableIntStateOf(0)
        private set

    /** A reload the user asked for is under way: what the pull indicator shows. A quiet reload is not. */
    var pulling by mutableStateOf(false)
        private set

    /** The thumbnails that failed other than by 404, until the next reload. */
    val thumbnailFailures = ThumbnailFailures()

    private val rule = NewItemsRule()

    private val job: Job = logic.views().onEach {
        view = it
        pulling = it.pulling
        checkNewItems()
    }.launchIn(scope)

    /**
     * Another device's change reloads quietly when the grid is at the top, once per flag.
     * Run on every state and when the grid is scrolled to or from the top.
     */
    fun checkNewItems() {
        val flagged = view?.state?.mayHaveChanged ?: return
        if (rule.next(flagged, atTop = !listState.canScrollBackward) == NewItems.ReloadQuietly) {
            reload()
            // The flag fell and rose again unseen, or the reload cleared it already: the next flag reloads.
            if (!logic.mayHaveChanged()) rule.reset()
        }
    }

    fun reload() {
        logic.reload()
        reloads = logic.reloads
    }

    /** Orders the place, and scrolls it to its top once the core has read it again. */
    suspend fun setOrder(order: GridOrder) {
        if (!logic.setOrder(order)) return
        reloads = logic.reloads
        listState.scrollToItem(0)
    }

    fun refresh() {
        logic.refresh()
        reloads = logic.reloads
        pulling = logic.refreshRunning()
    }

    fun close() {
        job.cancel()
        logic.close()
    }
}

/**
 * The grids of the shown library, one for each place on any tab's back stack once shown.
 * Another library shown closes them all and starts afresh; the entry leaving closes them
 * too, and [retain] closes those of places that have left every stack
 * (docs/design/android.md, "The app's structure").
 */
class GridsViewModel(private val core: HoardCore) : ViewModel() {
    private var library: String? = null
    private val holders = HashMap<Place, GridHolder>()

    /** The library and connection [follow] last saw: kept here, so it outlives the frame. */
    private var seen: Pair<String, ShellConnection>? = null

    /** The core position each place was at when [startOver] closed its grid, for its new one. */
    private val resumeAt = HashMap<Place, Int>()

    /** How many times the grids were made anew: the pages key what they remember on it. */
    var generation by mutableIntStateOf(0)
        private set

    /** The places on some tab's stack, as last told to [retain]. */
    internal var kept: Set<Place> = emptySet()
        private set

    /** The grid of [place] in [library], made at [startPosition] if it is not there; null if the core has none. */
    fun holder(library: String, place: Place, startPosition: Int): GridHolder? {
        if (library != this.library) {
            closeAll()
            this.library = library
        }
        holders[place]?.let { return it }
        val logic = try {
            GridLogic(core, place)
        } catch (e: GridException) {
            return null
        }
        return GridHolder(logic, resumeAt.remove(place) ?: startPosition, viewModelScope).also { holders[place] = it }
    }

    /** A page has begun to draw [holder]; it stays open until [release]d. */
    fun attach(holder: GridHolder) {
        holder.attached++
    }

    /**
     * A page stopped drawing [holder]: closed now if its place is on no stack and no other
     * page draws it, so a page that is still leaving always reads an open grid.
     */
    fun release(holder: GridHolder) {
        holder.attached = (holder.attached - 1).coerceAtLeast(0)
        closeIfUnused(holder)
    }

    /** Closes the grids of places not in [places], and no page draws, now and as they are released. */
    fun retain(places: Set<Place>) {
        kept = places
        holders.values.toList().forEach(::closeIfUnused)
    }

    private fun closeIfUnused(holder: GridHolder) {
        val place = holder.logic.place
        if (holders[place] === holder && place !in kept && holder.attached == 0) {
            holders.remove(place)
            holder.close()
        }
    }

    /**
     * Told the shown [library]'s [connection] each time it changes, by the frame. Starts over
     * when it left `Ended` for a working one since the last told, though the frame was not
     * drawn in between (pairing again is a screen over it).
     */
    fun follow(library: String, connection: ShellConnection) {
        val before = seen
        seen = library to connection
        if (before != null && before.first == library && connectionStartsOver(before.second, connection)) startOver()
    }

    /**
     * Closes every grid but keeps the library and the places [retain]ed; the pages make new
     * ones on [generation], each at the position its place was at. Grids a page still draws
     * are closed under it: their logic guards that, and the window blanks for a frame at
     * most.
     */
    fun startOver() {
        holders.forEach { (place, holder) -> resumeAt[place] = holder.firstPosition() }
        holders.values.forEach { it.close() }
        holders.clear()
        generation++
    }

    private fun closeAll() {
        holders.values.forEach { it.close() }
        holders.clear()
        resumeAt.clear()
        kept = emptySet()
    }

    override fun onCleared() = closeAll()
}
