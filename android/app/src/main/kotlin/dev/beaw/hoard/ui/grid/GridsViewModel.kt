package dev.beaw.hoard.ui.grid

import dev.beaw.hoard.ui.viewer.ViewerGrids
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
class GridHolder(
    val logic: GridLogic,
    startPosition: Int,
    scope: kotlinx.coroutines.CoroutineScope,
    /** The `id` of the library whose grid this is. */
    val library: String,
    /** The search this grid shows, for a grid made by [GridsViewModel.searchHolder]; null for a place's own. */
    val searchId: Long? = null,
    /** The page over a viewer this grid is of, for a grid made by [GridsViewModel.overHolder]; null for the others. */
    val overId: String? = null,
) {
    /** Where the grid is scrolled, in lazy items: see [firstPosition] for the core's position. */
    val listState = LazyGridState()

    /**
     * How many pages are drawing this grid now: it is not closed while any is, except by
     * [GridsViewModel.startOver], which closes it under them: its logic guards being closed,
     * so a page's window blanks for a frame at most, until the pages make new grids.
     */
    var attached = 0
        internal set

    /**
     * How many viewers are open over this grid. While any is, another device's change does
     * not reload it quietly, since the viewer's positions are the grid's (docs/design/core.md,
     * "Following the grid"); the last to close checks again.
     */
    var viewers = 0
        private set

    fun viewerOpened() {
        viewers++
    }

    fun viewerClosed() {
        viewers = (viewers - 1).coerceAtLeast(0)
        checkNewItems()
    }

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

    /**
     * Scrolls the grid so the item at [position] among its items is in view, when it is not,
     * before the next frame: where the viewer returns to. False when the grid has not been
     * drawn yet.
     */
    fun reveal(position: Long): Boolean {
        val across = columns
        if (across == 0) return false
        val children = (view?.state?.childrenCount ?: 0uL).coerceAtMost(Int.MAX_VALUE.toULong()).toInt()
        val tile = (children + position).coerceIn(0L, Int.MAX_VALUE.toLong()).toInt()
        val index = positionToLazy(tile, children, across)
        val info = listState.layoutInfo
        val shown = info.visibleItemsInfo.firstOrNull { it.index == index }
        val whole = shown != null && shown.offset.y >= 0 &&
            shown.offset.y + shown.size.height <= info.viewportEndOffset - info.afterContentPadding
        if (!whole) listState.requestScrollToItem(index)
        return true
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

    /** How often the core has given the thumbnails without the token ([Ask.tokenless]). */
    var tokenless by mutableIntStateOf(0)
        private set

    /** Whether the thumbnails had the token when they were last looked at. */
    @Volatile internal var hadToken = false
        private set

    /** The thumbnails that failed other than by 404, until the next reload. */
    val thumbnailFailures = ThumbnailFailures()

    private val rule = NewItemsRule()

    private val job: Job = logic.views().onEach {
        view = it
        pulling = it.pulling
        countTokenless()
        checkNewItems()
    }.launchIn(scope)

    private fun countTokenless() {
        val has = logic.thumbnailsHaveToken() ?: return
        if (hadToken && !has) tokenless++
        hadToken = has
    }

    /**
     * Another device's change reloads quietly when the grid is at the top, once per flag.
     * Run on every state and when the grid is scrolled to or from the top.
     */
    fun checkNewItems() {
        val flagged = view?.state?.mayHaveChanged ?: return
        if (rule.next(flagged, atTop = !listState.canScrollBackward, viewerOpen = viewers > 0) == NewItems.ReloadQuietly) {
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
 * The grids of the shown library, one for each place on any tab's back stack once shown,
 * and one for each search shown over a place. Another library shown closes them all and
 * starts afresh; `Library` leaving the back stack closes them too ([closeAll]), and [retain]
 * closes those of places and searches that have left every stack. It is the activity's, so the
 * viewer, an entry of its own over `Library`, reaches the same grids (docs/design/android.md,
 * "The app's structure").
 * [scope] is the one the grids' states are read in; the view model's own when none is given.
 */
class GridsViewModel(private val core: HoardCore, private val scope: kotlinx.coroutines.CoroutineScope? = null) : ViewModel(), ViewerGrids {
    private var library: String? = null
    private val holders = HashMap<Place, GridHolder>()

    /** The grids of the searches, by their ids; kept apart from the places' grids. */
    private val searches = HashMap<Long, GridHolder>()

    /** The searches typing has begun and has not yet shown or dropped: kept open until it has. */
    private val pending = HashSet<Long>()

    /** The core position each search was at when [startOver] closed its grid. */
    private val searchResumeAt = HashMap<Long, Int>()

    /** The grids of the places shown over a viewer, by the page's id: each page's own, though another draws the same place. */
    private val overs = HashMap<String, GridHolder>()

    /** The core position each such page was at when [startOver] closed its grid. */
    private val overResumeAt = HashMap<String, Int>()

    /** The pages over a viewer that are on the back stack, as last told to [retainOver]. */
    internal var keptOvers: Set<String> = emptySet()
        private set

    private var lastSearchId = 0L

    /** The searches on some tab's stack, as last told to [retain]. */
    internal var keptSearches: Set<Long> = emptySet()
        private set

    private fun scope() = scope ?: viewModelScope

    /** The library and connection [follow] last saw: kept here, so it outlives the frame. */
    private var seen: Pair<String, ShellConnection>? = null

    /** The core position each place was at when [startOver] closed its grid, for its new one. */
    private val resumeAt = HashMap<Place, Int>()

    /** How many times the grids were made anew: the pages key what they remember on it. */
    override var generation by mutableIntStateOf(0)
        private set

    /** The places on some tab's stack, as last told to [retain]. */
    internal var kept: Set<Place> = emptySet()
        private set

    /** The grid of [place] in [library], made at [startPosition] if it is not there; null if the core has none. */
    override fun holder(library: String, place: Place, startPosition: Int): GridHolder? {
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
        return GridHolder(logic, resumeAt.remove(place) ?: startPosition, scope(), library).also { holders[place] = it }
    }

    /**
     * The grid of the place page [id] over a viewer, made at [startPosition] if it is not there
     * (a page restored after process death opens where it was): its own, so what scrolls it
     * scrolls no other page's grid of the same place. Kept while the page is on the back stack
     * ([retainOver]); null if the core has none for the place.
     */
    override fun overHolder(library: String, id: String, place: Place, startPosition: Int): GridHolder? {
        if (library != this.library) {
            closeAll()
            this.library = library
        }
        overs[id]?.let { return it }
        val logic = try {
            GridLogic(core, place)
        } catch (e: GridException) {
            return null
        }
        return GridHolder(logic, overResumeAt.remove(id) ?: startPosition, scope(), library, overId = id).also { overs[id] = it }
    }

    /** The pages over a viewer on the back stack are [ids]: the grids of others are closed, now or as they are released. */
    fun retainOver(ids: Set<String>) {
        keptOvers = ids
        overs.values.toList().forEach(::closeIfUnused)
    }

    /**
     * A new search of [text] in [place] of [library], not yet shown: its id and its grid, set to
     * the search ([GridLogic.setSearch]); the grid's state says when the library has answered. It stays
     * open until [accept]ed or [discard]ed. Null if the core has no grid for the place or the place
     * cannot be searched.
     */
    fun searchHolder(library: String, place: Place, text: String, everywhere: Boolean): Pair<Long, GridHolder>? {
        val id = ++lastSearchId
        val holder = makeSearch(library, id, place, text, everywhere) ?: return null
        pending.add(id)
        return id to holder
    }

    /**
     * The grid of the search [id], made if it is not there, as when a page draws a search
     * restored from a saved state or after [startOver]: set to the search without waiting.
     */
    override fun searchHolderFor(library: String, id: Long, place: Place, text: String, everywhere: Boolean): GridHolder? {
        if (library != this.library) {
            closeAll()
            this.library = library
        }
        searches[id]?.let { return it }
        lastSearchId = maxOf(lastSearchId, id)
        return makeSearch(library, id, place, text, everywhere)
    }

    private fun makeSearch(library: String, id: Long, place: Place, text: String, everywhere: Boolean): GridHolder? {
        if (library != this.library) {
            closeAll()
            this.library = library
        }
        val logic = try {
            GridLogic(core, place)
        } catch (e: GridException) {
            return null
        }
        if (!logic.setSearch(text, everywhere)) {
            logic.close()
            return null
        }
        return GridHolder(logic, searchResumeAt.remove(id) ?: 0, scope(), library, id).also { searches[id] = it }
    }

    /** The library's recent searches, read through any grid that is open; none when none is. */
    fun recentSearches(): List<dev.beaw.hoard.core.RecentSearch> =
        anyOpen()?.recentSearches().orEmpty()

    /** Empties the library's recent searches. */
    fun forgetSearches() {
        anyOpen()?.forgetSearches()
    }

    private fun anyOpen(): GridLogic? = (holders.values.firstOrNull() ?: searches.values.firstOrNull())?.logic

    /**
     * The search [id] is shown: the stacks hold it from here on. False when its grid was closed
     * meanwhile (a start over, or another library), when it is not to be shown.
     */
    fun accept(id: Long): Boolean = pending.remove(id) && searches.containsKey(id)

    /** The search [id] was dropped from typing (back, or a newer search): closed now unless a page draws it. */
    fun discard(id: Long) {
        pending.remove(id)
        searches[id]?.let(::closeIfUnused)
    }

    /** A page has begun to draw [holder]; it stays open until [release]d. */
    override fun attach(holder: GridHolder) {
        holder.attached++
    }

    /**
     * A page stopped drawing [holder]: closed now if its place is on no stack and no other
     * page draws it, so a page that is still leaving always reads an open grid.
     */
    override fun release(holder: GridHolder) {
        holder.attached = (holder.attached - 1).coerceAtLeast(0)
        closeIfUnused(holder)
    }

    /**
     * Closes the grids of places not in [places] and of searches not in [searchIds] (and not
     * pending), when no page draws them, now and as they are released.
     */
    fun retain(places: Set<Place>, searchIds: Set<Long> = emptySet()) {
        kept = places
        keptSearches = searchIds
        // Ids restored from a saved state are not made again.
        lastSearchId = maxOf(lastSearchId, searchIds.maxOrNull() ?: 0L)
        holders.values.toList().forEach(::closeIfUnused)
        searches.values.toList().forEach(::closeIfUnused)
    }

    private fun closeIfUnused(holder: GridHolder) {
        val over = holder.overId
        if (over != null) {
            if (overs[over] === holder && over !in keptOvers && holder.attached == 0) {
                overs.remove(over)
                holder.close()
            }
            return
        }
        val id = holder.searchId
        if (id != null) {
            if (searches[id] === holder && id !in keptSearches && id !in pending && holder.attached == 0) {
                searches.remove(id)
                holder.close()
            }
            return
        }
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
        overs.forEach { (id, holder) -> overResumeAt[id] = holder.firstPosition() }
        overs.values.forEach { it.close() }
        overs.clear()
        // A search's grid is made again by its page, set to the search again.
        searches.forEach { (id, holder) -> searchResumeAt[id] = holder.firstPosition() }
        searches.values.forEach { it.close() }
        searches.clear()
        pending.clear()
        generation++
    }

    /**
     * Closes every grid and forgets the library and the connection last seen: `Library` has
     * left the back stack, or another library is shown. The view model is the activity's, so
     * what comes after starts as if new: a first [follow] does not start over.
     */
    internal fun closeAll() {
        library = null
        seen = null
        holders.values.forEach { it.close() }
        holders.clear()
        resumeAt.clear()
        kept = emptySet()
        overs.values.forEach { it.close() }
        overs.clear()
        overResumeAt.clear()
        keptOvers = emptySet()
        searches.values.forEach { it.close() }
        searches.clear()
        searchResumeAt.clear()
        pending.clear()
        keptSearches = emptySet()
    }

    override fun onCleared() = closeAll()
}
