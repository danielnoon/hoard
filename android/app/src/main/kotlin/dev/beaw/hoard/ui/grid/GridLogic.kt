// A grid's state and commands over the core, with no Android types so host tests run it
// (docs/design/android.md, "The app's structure"; docs/design/android-screens.md, "A grid's
// states" and "Reloading and new items").
package dev.beaw.hoard.ui.grid

import dev.beaw.hoard.core.GridException
import dev.beaw.hoard.core.GridFailure
import dev.beaw.hoard.core.GridOrder
import dev.beaw.hoard.core.GridSearch
import dev.beaw.hoard.core.GridState
import dev.beaw.hoard.core.GridStatus
import dev.beaw.hoard.core.GridModel
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.ItemViewer
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.SearchAnswer
import dev.beaw.hoard.core.RecentSearch
import dev.beaw.hoard.core.ShellCollectionKind
import dev.beaw.hoard.core.TextUnits
import dev.beaw.hoard.core.Tile
import dev.beaw.hoard.flows.states
import dev.beaw.hoard.ui.asked
import java.time.Instant
import java.time.ZoneId
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.transformWhile
import kotlinx.coroutines.flow.receiveAsFlow

/** How long a count may take before a progress ring says so, in milliseconds. */
const val COUNT_SLOW_MS = 1000L

/** What a grid's area draws. */
sealed interface GridPage {
    /** Nothing, while the count is young. */
    data object Blank : GridPage

    /** A progress ring: the count is taking over a second. */
    data object Ring : GridPage

    /** The tiles, as empty wells until they load. */
    data object Grid : GridPage
    data object EmptyLibrary : GridPage
    data object EmptyInbox : GridPage

    /** A collection nothing has been put in; [name] is its own. */
    data class EmptyCollection(val name: String) : GridPage

    /** A smart collection whose search matches nothing. */
    data object EmptySmartCollection : GridPage

    /** A tag no item carries. */
    data class EmptyTag(val name: String) : GridPage
    /**
     * A search that matches nothing: [place] is the place it was limited to (null for a search
     * of the whole library), with [name] for a collection or tag.
     */
    data class NoMatches(val place: Place?, val name: String?) : GridPage
    data object NoCollections : GridPage
    data object NoTags : GridPage
    data class CouldntLoad(val reason: GridReason, val canRetry: Boolean) : GridPage
}

/** The sentence a failure is told in; the app has one in its catalog for each. */
enum class GridReason { NoAnswer, Gone, NotAllowed, DeviceRevoked, SavedQueryWrong, Failed }

fun reasonOf(failure: GridFailure): GridReason = when (failure) {
    GridFailure.NoAnswer -> GridReason.NoAnswer
    GridFailure.Gone -> GridReason.Gone
    GridFailure.NotAllowed -> GridReason.NotAllowed
    GridFailure.DeviceRevoked -> GridReason.DeviceRevoked
    GridFailure.SavedQueryWrong -> GridReason.SavedQueryWrong
    is GridFailure.Refused, is GridFailure.Failed -> GridReason.Failed
}

/**
 * The page of a place that holds nothing, or of a search that matches nothing. A collection or
 * tag says its name, which is read with the rest of the place (the state is Empty only once
 * it is); until it is, the page waits.
 */
private fun emptyPage(state: GridState, place: Place): GridPage {
    val search = state.search ?: return placeEmptyPage(state, place)
    if (!state.scopedSearch || search.everywhere) return GridPage.NoMatches(null, null)
    return when (place) {
        Place.Inbox -> GridPage.NoMatches(Place.Inbox, null)
        is Place.Collection, is Place.Tag -> state.name?.let { GridPage.NoMatches(place, it) } ?: GridPage.Blank
        else -> GridPage.NoMatches(null, null)
    }
}

private fun placeEmptyPage(state: GridState, place: Place): GridPage = when (place) {
    Place.Inbox -> GridPage.EmptyInbox
    Place.Collections -> GridPage.NoCollections
    Place.Tags -> GridPage.NoTags
    is Place.Collection ->
        if (state.collectionKind == ShellCollectionKind.SMART) GridPage.EmptySmartCollection
        else state.name?.let { GridPage.EmptyCollection(it) } ?: GridPage.Blank
    is Place.Tag -> state.name?.let { GridPage.EmptyTag(it) } ?: GridPage.Blank
    Place.All, Place.Trash -> GridPage.EmptyLibrary
}

/** Whether both counts, of the folder tiles and of the items, are known: before that the place is not a grid. */
fun countKnown(state: GridState): Boolean = state.itemCount != null && state.childrenCount != null

/**
 * What the grid of [place] draws for [state]. [countSlow] is whether the count has taken
 * over a second; [shownSomething] whether the grid has been Ready or Empty since it was
 * made, after which a failure leaves what was shown. The frame's connection pages win
 * over all of these, as the frame decides.
 */
fun gridPage(state: GridState, place: Place, countSlow: Boolean, shownSomething: Boolean): GridPage {
    searchPage(state, countSlow)?.let { return it }
    return when (val status = state.status) {
        is GridStatus.Ready -> GridPage.Grid
        is GridStatus.Empty -> emptyPage(state, place)
        is GridStatus.Loading ->
            if (countKnown(state)) GridPage.Grid
            else if (countSlow) GridPage.Ring else GridPage.Blank
        is GridStatus.Failed -> when {
            !shownSomething -> GridPage.CouldntLoad(reasonOf(status.reason), status.canRetry)
            state.itemCount == 0uL && state.childrenCount == 0uL -> emptyPage(state, place)
            else -> GridPage.Grid
        }
    }
}

/**
 * What a search's grid draws before its results are shown: the state's tiles and status are the
 * place's until then. Null once they are, or where the grid is not of a search.
 */
private fun searchPage(state: GridState, countSlow: Boolean): GridPage? {
    val search = state.search ?: return null
    if (search.resultsShown) return null
    val status = state.status
    return when {
        search.answer == SearchAnswer.READING -> if (countSlow) GridPage.Ring else GridPage.Blank
        status is GridStatus.Failed -> GridPage.CouldntLoad(reasonOf(status.reason), status.canRetry)
        else -> GridPage.CouldntLoad(GridReason.Failed, false)
    }
}

/** Whether [state] waits for a search's results, so the grid has nothing of its own to draw yet. */
private fun awaitsResults(state: GridState): Boolean {
    val search = state.search ?: return false
    return !search.resultsShown && search.answer == SearchAnswer.READING
}

/** What a grid draws, and whether it has shown anything yet. */
data class GridView(
    val state: GridState,
    val page: GridPage,
    val shownSomething: Boolean,
    /** A reload the user asked for is under way; a quiet reload is not one. */
    val pulling: Boolean = false,
)

/** A reload the user asked for failed. */
data class RefreshFailed(val reason: GridReason)

/** What to do about another device's change to the place. */
enum class NewItems { None, ReloadQuietly, ShowPill }

/**
 * At the top the grid reloads quietly, scrolled down the "New items" pill shows, and
 * without the flag or with a viewer open nothing happens.
 */
fun newItemsAction(mayHaveChanged: Boolean, atTop: Boolean, viewerOpen: Boolean = false): NewItems = when {
    !mayHaveChanged || viewerOpen -> NewItems.None
    atTop -> NewItems.ReloadQuietly
    else -> NewItems.ShowPill
}

/**
 * [newItemsAction] with a quiet reload once per flag: the states queued before a reload
 * still carry the flag, so the next quiet reload waits for a state without it.
 */
class NewItemsRule {
    private var reloaded = false

    /** Forgets that a quiet reload was issued: the flag is already gone, so the next one reloads. */
    fun reset() {
        reloaded = false
    }

    fun next(mayHaveChanged: Boolean, atTop: Boolean, viewerOpen: Boolean = false): NewItems {
        if (!mayHaveChanged) reloaded = false
        val action = newItemsAction(mayHaveChanged, atTop, viewerOpen)
        if (action != NewItems.ReloadQuietly) return action
        if (reloaded) return NewItems.None
        reloaded = true
        return NewItems.ReloadQuietly
    }
}

/** The device's offset from UTC now, in minutes. */
fun utcOffsetMinutes(): Int = ZoneId.systemDefault().rules.getOffset(Instant.now()).totalSeconds / 60

/**
 * The grid of one [place] of the active library, over the core's `GridModel`. [slowAfter]
 * returns once the count has taken long enough for a progress ring; a test gives its own.
 */
class GridLogic(
    core: HoardCore,
    val place: Place,
    utcOffsetMinutes: Int = utcOffsetMinutes(),
    private val slowAfter: suspend () -> Unit = { delay(COUNT_SLOW_MS) },
) {
    private val model: GridModel = core.grid(place, utcOffsetMinutes, TextUnits.UTF16)
    private val reports = Channel<RefreshFailed>(Channel.UNLIMITED)

    /** Whether a refresh the user asked for is running: its reads have not all answered. */
    private val running = java.util.concurrent.atomic.AtomicBoolean(false)

    /** The reloads asked for so far, which tell a tile its earlier failure is over. */
    @Volatile
    var reloads = 0
        private set

    /** The reloads the user asked for that failed, each once. */
    val failures: Flow<RefreshFailed> = reports.receiveAsFlow()

    /** Whether the core says another device changed what the place shows, as of now. */
    fun mayHaveChanged(): Boolean = model.state().mayHaveChanged

    /**
     * What to draw, from now on. Collect it once for the life of the logic: it remembers
     * whether the grid has shown anything and whether a refresh is under way. The ring's
     * second starts each time the state enters Loading with no count.
     */
    fun views(): Flow<GridView> = flow {
        coroutineScope {
            val events = Channel<Any>(Channel.UNLIMITED)
            launch { model.states().collect { events.send(it) } }
            var timer: Job? = null
            var epoch = 0
            var counting = false
            var slow = false
            var shown = false
            var last: GridState? = null
            for (event in events) {
                if (event is GridState) {
                    val now = awaitsResults(event) || (event.status is GridStatus.Loading && !countKnown(event))
                    if (now && !counting) {
                        slow = false
                        timer?.cancel()
                        val mine = ++epoch
                        timer = launch {
                            slowAfter()
                            events.send(Slow(mine))
                        }
                    } else if (!now) {
                        timer?.cancel()
                    }
                    counting = now
                    last = event
                    shown = shown || (event.search?.resultsShown != false &&
                        (event.status is GridStatus.Ready || event.status is GridStatus.Empty))
                    noteRefresh()
                    emit(GridView(event, gridPage(event, place, slow, shown), shown, running.get()))
                } else if (event is Slow && event.epoch == epoch && counting) {
                    slow = true
                    last?.let { emit(GridView(it, gridPage(it, place, slow, shown), shown, running.get())) }
                }
            }
        }
    }

    private class Slow(val epoch: Int)

    /** Makes the start of a refresh and a look at whether it is over one at a time. */
    private val refreshLock = Any()

    /**
     * Ends the refresh the user asked for once its reads have answered, reporting a failure
     * once. It looks at the core's state as it is now: one that was announced may be from
     * before the refresh.
     */
    private fun noteRefresh() = synchronized(refreshLock) {
        if (!running.get()) return@synchronized
        val state = try {
            model.state()
        } catch (e: IllegalStateException) {
            // Closed meanwhile.
            return@synchronized
        }
        if (state.refreshing) return@synchronized
        running.set(false)
        (state.status as? GridStatus.Failed)?.let { reports.trySend(RefreshFailed(reasonOf(it.reason))) }
    }

    @Volatile
    private var closed = false

    /** The tiles last said to be on screen ([show]). */
    private var onScreen = 0 to 0

    fun show(first: Int, count: Int) {
        onScreen = first to count
        if (!closed) model.show(first.toULong(), count.toULong())
    }

    /**
     * Whether the thumbnails of the tiles on screen are given with the token; null when none of
     * those tiles is an item with a thumbnail. The core changes all of them together.
     */
    fun thumbnailsHaveToken(): Boolean? = tiles(onScreen.first, onScreen.second)
        .firstNotNullOfOrNull { (it as? Tile.Item)?.item?.thumbnail?.small?.asked()?.authorized }

    fun tiles(first: Int, count: Int): List<Tile> =
        if (closed) emptyList() else model.tiles(first.toULong(), count.toULong())

    /**
     * A viewer of the grid's items at [tile], in the grid's one space (a folder tile opens the
     * first item after it); null once the grid is closed. The grid must stay open while the
     * viewer is used (docs/design/core.md, `GridModel::open`).
     */
    fun open(tile: Long): ItemViewer? {
        if (closed) return null
        return try {
            model.open(tile.toULong())
        } catch (e: IllegalStateException) {
            // Closed meanwhile.
            null
        }
    }

    /** Reads the place again; what is on screen stays until its new tile answers. */
    fun reload() {
        if (closed) return
        reloads++
        model.reload()
    }

    /**
     * Orders the place, which the core keeps for it and reads again in. False when the place
     * does not offer the order (or the grid is closed), and nothing changes.
     */
    fun setOrder(order: GridOrder): Boolean {
        if (closed) return false
        return try {
            model.setOrder(order)
            reloads++
            true
        } catch (e: GridException) {
            false
        }
    }

    /** Completed when the grid is closed. */
    private val closedSignal = CompletableDeferred<Unit>()

    /**
     * The core's states as they come: the current one first, then each change. The flow ends
     * when the grid is closed, so that one waiting on it does not wait for ever.
     */
    fun states(): Flow<GridState> = merge(
        model.states().map<GridState, Any> { it }.catch { if (!closed) throw it },
        flow<Any> {
            closedSignal.await()
            emit(Closed)
        },
    ).transformWhile { event ->
        if (event === Closed) {
            false
        } else {
            emit(event as GridState)
            true
        }
    }

    private object Closed

    /**
     * Shows the items [text] matches in the place, or in the whole library when [everywhere]
     * and the place offers the scope; false when the place cannot be searched or the grid is
     * closed. How far the library has answered it is in the state's `search.answer`.
     */
    fun setSearch(text: String, everywhere: Boolean): Boolean {
        if (closed) return false
        return try {
            model.setSearch(GridSearch(text, everywhere))
            reloads++
            true
        } catch (e: GridException) {
            false
        }
    }

    /** Adds the search set to the library's recent searches, once its text is good; false when it could not be kept. */
    fun keepSearch(): Boolean {
        if (closed) return false
        return try {
            model.keepSearch()
            true
        } catch (e: GridException) {
            false
        }
    }

    /** The library's recent searches, newest first, at most ten. */
    fun recentSearches(): List<RecentSearch> = if (closed) emptyList() else model.recentSearches()

    /** Empties the library's recent searches; false when it could not. */
    fun forgetSearches(): Boolean {
        if (closed) return false
        return try {
            model.forgetSearches()
            true
        } catch (e: GridException) {
            false
        }
    }

    /** A reload the user asked for, whose failure is reported once in [failures]. */
    fun refresh() {
        if (closed) return
        synchronized(refreshLock) {
            reload()
            running.set(true)
        }
        // The reads may have answered already, as they do at once with no network, and their
        // state may have been announced before the refresh counted as running.
        noteRefresh()
    }

    /** Whether a refresh the user asked for is running. */
    fun refreshRunning(): Boolean = running.get()

    /** Stops the grid: its watchers go and the model with them. */
    fun close() {
        closed = true
        closedSignal.complete(Unit)
        model.close()
    }
}
