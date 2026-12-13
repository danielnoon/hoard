package dev.beaw.hoard.ui.viewer

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.beaw.hoard.ui.GridRef
import dev.beaw.hoard.ui.Viewer
import dev.beaw.hoard.ui.grid.GridHolder
import dev.beaw.hoard.ui.grid.GridsViewModel
import dev.beaw.hoard.ui.library.placeOfToken
import java.io.File
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.launch

/** A file being fetched for another app: its name, and its size in bytes. */
data class Fetching(val name: String, val total: Long)

/** How Open in another app ended. */
sealed interface OpenOutcome {
    /** Offer [file] to Android, as [mediaType]. */
    data class Offer(val file: File, val mediaType: String?) : OpenOutcome
    data class Failed(val reason: FetchFailure) : OpenOutcome
}

/**
 * The viewer's entry: its logic over the grid it was opened from, which it keeps open while
 * it is on the back stack ([GridsViewModel.attach]), the item it is on (in [saved], so a
 * restore opens there), whether the bars are hidden, and Open in another app.
 */
class ViewerViewModel(
    private val grids: GridsViewModel,
    key: Viewer,
    private val saved: SavedStateHandle,
    private val opener: OpenElsewhere,
) : ViewModel() {
    /** The grid the viewer is over; null when the core has none for it. */
    val holder: GridHolder? = when (val grid = key.grid) {
        is GridRef.OfPlace -> placeOfToken(grid.place)?.let { grids.holder(key.library, it, key.position.toInt()) }
        is GridRef.OfSearch -> placeOfToken(grid.place)?.let {
            grids.searchHolderFor(key.library, grid.id, it, grid.text, grid.everywhere)
        }
    }

    /** Where the viewer opened, or the item it was last on before a restore. */
    val startPosition: Long = saved.get<Long>(POSITION) ?: key.position

    val logic: ViewerLogic? = holder?.let { h ->
        grids.attach(h)
        h.viewerOpened()
        ViewerLogic.open(h.logic, startPosition, h.view?.state?.childrenCount?.toLong())
    }

    /** What the viewer draws; the core's state at once, so the first frame has the item. */
    var view by mutableStateOf(
        logic?.state()?.let { ViewerView(it, viewerPage(it, null), viewerTitle(it.item), 0) },
    )
        private set

    /** Whether the bars are hidden: carried from item to item, and across a turn. */
    var barsHidden by mutableStateOf(saved.get<Boolean>(BARS_HIDDEN) ?: false)
        private set

    /** Whether the viewer has grown from its tile already: a turn or a restore does not grow it again. */
    var grown: Boolean
        get() = saved.get<Boolean>(GROWN) ?: false
        set(value) {
            saved[GROWN] = value
        }

    init {
        logic?.views()?.onEach { v ->
            view = v
            v.state.position?.let { saved[POSITION] = it.toLong() }
        }?.launchIn(viewModelScope)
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

    fun imageFailed(itemId: String, failed: ImageFailure) {
        logic?.imageFailed(itemId, failed)
    }

    /** The file being fetched for another app, while it is. */
    var fetching by mutableStateOf<Fetching?>(null)
        private set

    private val fetchedBytes = MutableStateFlow(0L)

    /** How many bytes of [fetching] have come. */
    val fetched: StateFlow<Long> = fetchedBytes

    private var fetch: Job? = null

    /** What Open in another app came to, each once, for the screen to act on. */
    val outcomes = Channel<OpenOutcome>(Channel.UNLIMITED)

    /**
     * Open in another app: the current item's file, from the cache at once when it is there
     * complete, else fetched under the dialog.
     */
    fun openElsewhere() {
        val item = view?.state?.item ?: return
        val file = item.file ?: return
        if (fetch?.isActive == true) return
        opener.cached(item.id, file.fileName, file.size.toLong())?.let {
            outcomes.trySend(OpenOutcome.Offer(it, file.mediaType))
            return
        }
        fetchedBytes.value = 0
        fetching = Fetching(file.fileName ?: viewerTitle(item), file.size.toLong())
        fetch = viewModelScope.launch {
            try {
                val outcome = when (val got = opener.fetch(item.id, file.fileName, file.request) { fetchedBytes.value = it }) {
                    is Fetched.Ready -> OpenOutcome.Offer(got.file, file.mediaType)
                    is Fetched.Failed -> OpenOutcome.Failed(got.reason)
                }
                outcomes.trySend(outcome)
            } finally {
                fetching = null
            }
        }
    }

    /** Cancel: the fetch stops, and nothing of it stays. */
    fun cancelFetch() {
        fetch?.cancel()
        fetching = null
    }

    override fun onCleared() {
        logic?.close()
        holder?.let {
            it.viewerClosed()
            grids.release(it)
        }
    }

    private companion object {
        const val POSITION = "position"
        const val BARS_HIDDEN = "bars-hidden"
        const val GROWN = "grown"
    }
}
