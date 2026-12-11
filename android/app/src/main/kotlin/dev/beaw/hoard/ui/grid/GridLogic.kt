// A grid's state and commands over the core, with no Android types so host tests run it
// (docs/design/android.md, "The app's structure"; docs/design/android-screens.md, "A grid's
// states" and "Reloading and new items").
package dev.beaw.hoard.ui.grid

import dev.beaw.hoard.core.GridFailure
import dev.beaw.hoard.core.GridState
import dev.beaw.hoard.core.GridStatus
import dev.beaw.hoard.core.GridModel
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.TextUnits
import dev.beaw.hoard.core.Tile
import dev.beaw.hoard.flows.states
import java.time.Instant
import java.time.ZoneId
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.scan
import kotlinx.coroutines.flow.filterNotNull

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
 * What the grid of [place] draws for [state]. [countSlow] is whether the count has taken
 * over a second; [shownSomething] whether the grid has been Ready or Empty since it was
 * made, after which a failure leaves what was shown. The frame's connection pages win
 * over all of these, as the frame decides.
 */
fun gridPage(state: GridState, place: Place, countSlow: Boolean, shownSomething: Boolean): GridPage {
    val empty = if (place == Place.Inbox) GridPage.EmptyInbox else GridPage.EmptyLibrary
    return when (val status = state.status) {
        is GridStatus.Ready -> GridPage.Grid
        is GridStatus.Empty -> empty
        is GridStatus.Loading ->
            if (state.itemCount != null) GridPage.Grid else if (countSlow) GridPage.Ring else GridPage.Blank
        is GridStatus.Failed -> when {
            !shownSomething -> GridPage.CouldntLoad(reasonOf(status.reason), status.canRetry)
            state.itemCount == 0uL -> empty
            else -> GridPage.Grid
        }
    }
}

/** What a grid draws, and whether it has shown anything yet. */
data class GridView(val state: GridState, val page: GridPage, val shownSomething: Boolean)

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

    /** Where a refresh the user asked for stands: its reads not yet seen, running, or over. */
    private enum class Refresh { Idle, Armed, Running }

    private val refresh = AtomicReference(Refresh.Idle)

    /** The reloads asked for so far, which tell a tile its earlier failure is over. */
    @Volatile
    var reloads = 0
        private set

    /** The reloads the user asked for that failed, each once. */
    val failures: Flow<RefreshFailed> = reports.receiveAsFlow()

    /**
     * What to draw, from now on. Collect it once for the life of the logic: it remembers
     * whether the grid has shown anything and whether a refresh is under way.
     */
    fun views(): Flow<GridView> {
        val slow = flow {
            emit(false)
            slowAfter()
            emit(true)
        }
        return combine(model.states(), slow) { state, countSlow -> state to countSlow }
            .scan(null as GridView?) { before, (state, countSlow) ->
                val shown = before?.shownSomething == true ||
                    state.status is GridStatus.Ready || state.status is GridStatus.Empty
                noteRefresh(state)
                GridView(state, gridPage(state, place, countSlow, shown), shown)
            }
            .filterNotNull()
    }

    /** Reports a refresh that ended in failure, once. */
    private fun noteRefresh(state: GridState) {
        if (refresh.get() == Refresh.Armed && state.refreshing) {
            refresh.compareAndSet(Refresh.Armed, Refresh.Running)
        } else if (refresh.get() == Refresh.Running && !state.refreshing) {
            refresh.set(Refresh.Idle)
            (state.status as? GridStatus.Failed)?.let { reports.trySend(RefreshFailed(reasonOf(it.reason))) }
        }
    }

    @Volatile
    private var closed = false

    fun show(first: Int, count: Int) {
        if (!closed) model.show(first.toULong(), count.toULong())
    }

    fun tiles(first: Int, count: Int): List<Tile> =
        if (closed) emptyList() else model.tiles(first.toULong(), count.toULong())

    /** Reads the place again; what is on screen stays until its new tile answers. */
    fun reload() {
        if (closed) return
        reloads++
        model.reload()
    }

    /** A reload the user asked for, whose failure is reported once in [failures]. */
    fun refresh() {
        refresh.set(Refresh.Armed)
        reload()
    }

    /** Stops the grid: its watchers go and the model with them. */
    fun close() {
        closed = true
        model.close()
    }
}
