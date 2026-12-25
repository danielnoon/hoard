package dev.beaw.hoard.ui.viewer

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.ui.Ask
import dev.beaw.hoard.ui.GridRef
import dev.beaw.hoard.ui.Viewer
import dev.beaw.hoard.ui.filePath
import dev.beaw.hoard.ui.grid.GridHolder
import dev.beaw.hoard.ui.library.placeOfToken
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * What the viewer asks of the grids' registry (`GridsViewModel`): the grid it is over, kept
 * open while it is on the back stack, and the registry's [generation], which rises when every
 * grid is made anew.
 */
interface ViewerGrids {
    val generation: Int

    fun holder(library: String, place: Place, startPosition: Int): GridHolder?

    fun overHolder(library: String, id: String, place: Place, startPosition: Int): GridHolder?

    fun searchHolderFor(library: String, id: Long, place: Place, text: String, everywhere: Boolean): GridHolder?

    fun attach(holder: GridHolder)

    fun release(holder: GridHolder)
}

/**
 * The viewer's entry: its logic over the grid it was opened from, which it keeps open while
 * it is on the back stack ([ViewerGrids.attach]), the item it is on (in [saved], so a restore
 * opens there), whether the bars and the details are hidden or open, and Open in another app. When the grids are made
 * anew ([ViewerGrids.generation]) it moves to the new grid at the item it is on. [scope] is the
 * one its work runs in; the view model's own when none is given. While it is on the back stack
 * it keeps the player's connection open ([players]) and follows its library's name ([library],
 * from [libraryNames]) for the media controls; cleared, it lets go of it, and what it played
 * stops (a viewer covered by a page and popped without coming back).
 */
class ViewerViewModel(
    private val grids: ViewerGrids,
    private val key: Viewer,
    private val saved: SavedStateHandle,
    opener: OpenElsewhere,
    private val detailsStore: DetailsOpenStore,
    scope: CoroutineScope? = null,
    private val players: PlayerUsers = PlayerUsers.None,
    libraryNames: Flow<String> = emptyFlow(),
    /** The player's files, given each new request for the item they were set for. */
    private val files: PlaybackFiles = PlaybackFiles(),
    /** How long Open in another app waits for a file's request with the token. */
    private val tokenWait: Duration = 10.seconds,
) : ViewModel() {
    private val work: CoroutineScope = scope ?: viewModelScope

    private val libraryNow = MutableStateFlow("")

    /** The name of the library the viewer is in, beneath the title in the media controls; empty until known. */
    val library: StateFlow<String> = libraryNow.asStateFlow()

    private val followsLibrary = libraryNames.onEach { libraryNow.value = it }.launchIn(work)

    init {
        players.acquire()
    }

    /** Where the viewer opened, or the item it was last on before a restore. */
    val startPosition: Long = saved.get<Long>(POSITION) ?: key.position

    /** The grid the viewer is over; null when the core has none for it. */
    var holder by mutableStateOf<GridHolder?>(null)
        private set

    /** The viewer's logic over [holder]; null when there is none. */
    var logic: ViewerLogic? = null
        private set

    /** What the viewer draws; the core's state at once, so the first frame has the item. */
    var view by mutableStateOf<ViewerView?>(null)
        private set

    /**
     * [view] as a flow, for what waits on it. The model's and not one [ViewerLogic]'s, which
     * [followGrids] replaces.
     */
    private val viewNow = MutableStateFlow<ViewerView?>(null)

    private fun show(next: ViewerView?) {
        // The flow first: whoever sees [view] finds the flow as new.
        viewNow.value = next
        view = next
    }

    private var generation = grids.generation
    private var views: Job? = null
    private var cleared = false

    init {
        openOver(startPosition)
    }

    /** Takes the grid of the key from the registry and opens the core's viewer over it at [position]. */
    private fun openOver(position: Long) {
        // The position is an item's; the grid's start is its own concern, and the viewer's exit
        // scrolls the grid to the item (GridHolder.reveal).
        val h = when (val grid = key.grid) {
            is GridRef.OfPlace -> placeOfToken(grid.place)?.let { grids.holder(key.library, it, 0) }
            is GridRef.OfOver -> placeOfToken(grid.place)?.let { grids.overHolder(key.library, grid.id, it, 0) }
            is GridRef.OfSearch -> placeOfToken(grid.place)?.let {
                grids.searchHolderFor(key.library, grid.id, it, grid.text, grid.everywhere)
            }
        }
        holder = h
        val opened = h?.let {
            grids.attach(it)
            it.viewerOpened()
            ViewerLogic.open(it.logic, position, it.view?.state?.childrenCount?.toLong())
        }
        logic = opened
        show(opened?.state()?.let { ViewerView(it, viewerPage(it, null), viewerTitle(it.item), 0) })
        views = opened?.views()?.onEach { v ->
            show(v)
            // Here and not where the screen is drawn: a sound plays on while nothing is composed.
            files.follow(this@ViewerViewModel, playRequest(v))
            v.state.position?.let { saved[POSITION] = it.toLong() }
        }?.launchIn(work)
    }

    /** Closes the core's viewer, then lets its grid go: the grid outlives the viewer (core.md). */
    private fun closeOver() {
        views?.cancel()
        views = null
        logic?.close()
        logic = null
        holder?.let {
            it.viewerClosed()
            grids.release(it)
        }
        holder = null
    }

    /** The registry's generation, read in composition so the screen follows it ([followGrids]). */
    val gridsGeneration: Int get() = grids.generation

    /**
     * The registry made every grid anew (`GridsViewModel.startOver`), closing the one under
     * the viewer: the viewer moves to the new grid, at the item it is on.
     */
    fun followGrids() {
        if (cleared || grids.generation == generation) return
        generation = grids.generation
        val at = view?.state?.position?.toLong() ?: saved.get<Long>(POSITION) ?: startPosition
        closeOver()
        openOver(at)
    }

    /** Whether the bars are hidden: carried from item to item, and across a turn. */
    var barsHidden by mutableStateOf(saved.get<Boolean>(BARS_HIDDEN) ?: false)
        private set

    /**
     * Whether the details are open: the app's, from the store for a viewer that opens, then
     * carried from item to item and across a turn ([saved]), and kept for the next visit.
     */
    var detailsOpen by mutableStateOf(saved.get<Boolean>(DETAILS_OPEN) ?: detailsStore.open.value)
        private set

    // A viewer under another (a place's items opened over this one) follows what the one on top
    // sets. It subscribes before the constructor returns, so the value it drops is the store's
    // at its making, never a change the one on top made before this viewer's work ran.
    private val followsStore = work.launch(start = CoroutineStart.UNDISPATCHED) {
        detailsStore.open.drop(1).collect {
            detailsOpen = it
            saved[DETAILS_OPEN] = it
        }
    }

    fun openDetails(open: Boolean) {
        detailsOpen = open
        saved[DETAILS_OPEN] = open
        detailsStore.set(open)
    }

    /** Whether the viewer has grown from its tile already: a turn or a restore does not grow it again. */
    var grown: Boolean
        get() = saved.get<Boolean>(GROWN) ?: false
        set(value) {
            saved[GROWN] = value
        }

    fun hideBars(hidden: Boolean) {
        barsHidden = hidden
        saved[BARS_HIDDEN] = hidden
    }

    fun go(position: Long) {
        logic?.go(position)
    }

    fun retry() {
        logic?.retry()
    }

    fun imageFailed(itemId: String, ask: Ask, failed: ImageFailure) {
        logic?.imageFailed(itemId, ask, failed)
    }

    fun playFailed(itemId: String, failed: PlayFailure) {
        logic?.playFailed(itemId, failed)
    }

    /**
     * Where Turn holds the screen, or null when the phone's own turning applies: held across a
     * turn of the activity, for the item [turnedFor] only.
     */
    var turned by mutableStateOf(saved.get<String>(TURNED)?.let(Orientation::valueOf))
        private set

    /** The item Turn was pressed on. */
    var turnedFor by mutableStateOf(saved.get<String>(TURNED_FOR))
        private set

    fun turn(to: Orientation?, itemId: String?) {
        turned = to
        turnedFor = itemId.takeIf { to != null }
        saved[TURNED] = to?.name
        saved[TURNED_FOR] = turnedFor
    }

    /**
     * What this viewer set the player to last: so Try again keeps the choices made for the item,
     * and a viewer coming back to an item another viewer replaced meanwhile sets it anew paused.
     */
    val lastSet = LastSet()

    /** Open in another app: its dialog, its progress and its outcomes. */
    val openElsewhere = OpenInAnotherApp(opener, work)

    /**
     * Open in another app: the current item's file, or its original ([which]), from the cache at
     * once when it is there complete, else fetched under the dialog.
     */
    fun openInAnotherApp(which: Which = Which.Shown) {
        val item = view?.state?.item ?: return
        val title = viewerTitle(item)
        when (which) {
            Which.Shown -> item.file?.let {
                val path = filePath(it.request.url)
                openElsewhere.open(item.id, it.fileName, which, it.fileName ?: title, it.size.toLong(), it.mediaType) {
                    authorizedRequest(item.id, which, path)
                }
            }
            Which.Original -> item.original?.let {
                val path = filePath(it.request.url)
                openElsewhere.open(item.id, it.fileName, which, it.fileName ?: title, it.size.toLong(), it.mediaType) {
                    authorizedRequest(item.id, which, path)
                }
            }
        }
    }

    /**
     * The request for the file at [path] once it carries the token: the core gives it without
     * while it has no address in use. No answer when none came within [tokenWait].
     */
    private suspend fun authorizedRequest(itemId: String, which: Which, path: String): ToFetch =
        withTimeoutOrNull(tokenWait) {
            viewNow.mapNotNull { now -> now?.let { toFetch(it.state, itemId, which, path) } }.first()
        } ?: ToFetch.Not(FetchFailure.NoAnswer)

    override fun onCleared() {
        cleared = true
        followsStore.cancel()
        followsLibrary.cancel()
        openElsewhere.cancel()
        closeOver()
        players.release(this)
    }

    private companion object {
        const val POSITION = "position"
        const val BARS_HIDDEN = "bars-hidden"
        const val GROWN = "grown"
        const val DETAILS_OPEN = "details-open"
        const val TURNED = "turned"
        const val TURNED_FOR = "turned-for"
    }
}
