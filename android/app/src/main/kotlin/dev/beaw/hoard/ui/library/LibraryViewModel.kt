package dev.beaw.hoard.ui.library

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.beaw.hoard.core.ConnectionEnd
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.LastShown
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.ShellException
import dev.beaw.hoard.core.LibrariesState
import dev.beaw.hoard.core.LibraryException
import dev.beaw.hoard.core.ShellConnection
import dev.beaw.hoard.core.ShellState
import dev.beaw.hoard.flows.libraries
import dev.beaw.hoard.flows.states
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import dev.beaw.hoard.ui.grid.GridView
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.update

private const val TAG = "Library"

fun frameOver(core: HoardCore, context: Context) = LibraryFrameLogic(
    core,
    { onLocalNetwork(context) },
    { Log.w(TAG, it) },
)

/** Whether the default network is Wi-Fi or Ethernet, under a VPN too. */
private fun onLocalNetwork(context: Context): Boolean {
    val connectivity = context.getSystemService(ConnectivityManager::class.java)
    val network = connectivity.getNetworkCapabilities(connectivity.activeNetwork) ?: return false
    return network.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) || network.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)
}

fun forgetOver(core: HoardCore) = ForgetLogic(core) { Log.w(TAG, it) }

/** What the frame draws: the shell's state, the libraries, and the page they lead to. */
data class FrameState(
    val shell: ShellState,
    val libraries: LibrariesState,
    /** Whether the phone is on Wi-Fi or Ethernet, read while an address is held back. */
    val onLocalNetwork: Boolean = false,
    /** Whether the local network's page was put aside for the shown library. */
    val dismissed: Boolean = false,
) {
    val entry get() = libraries.libraries.firstOrNull { it.id == shell.library }
    val address get() = entry?.address.orEmpty()

    /** The page the connection leads to for the place whose grid is [grid] (null before it is made). */
    fun pageFor(grid: GridView?) = pageForGrid(shell.connection, grid, onLocalNetwork, address, dismissed)

    /** The page for a place of [library] opened over a viewer ([pageOverViewer]). */
    fun pageOver(library: String): FramePage =
        if (shell.library == library) pageOverViewer(shell.connection, onLocalNetwork) else FramePage.None

    /** The shown library's name: as the shell read it, else as its entry kept it. */
    val libraryName get() = shell.name.ifEmpty { entry?.name.orEmpty() }
}

/**
 * The frame's state and commands over the core, with no Android types of its own
 * (docs/design/android.md, "Screen state"). [log] gets the refusal that ended a connection.
 */
class LibraryFrameLogic(
    private val core: HoardCore,
    private val onLocalNetwork: () -> Boolean,
    private val log: (String) -> Unit = {},
) {
    private val shell = core.shell()

    /** The libraries whose local network's page was put aside, each until it is reached. */
    private val dismissed = MutableStateFlow(emptySet<String>())

    /** The state as it is now, for the first frame. */
    fun initial() = stateOf(shell.state(), core.state())

    private fun stateOf(shellState: ShellState, libraries: LibrariesState): FrameState {
        val held = (shellState.connection as? ShellConnection.Retrying)?.heldBack.orEmpty()
        return FrameState(shellState, libraries, held.isNotEmpty() && onLocalNetwork(), shellState.library in dismissed.value)
    }

    /** The current state, then each change. */
    fun states(): Flow<FrameState> {
        var logged: Pair<String?, ConnectionEnd.Refused>? = null
        // A dismissal changes what a state says, so it makes a new one.
        return combine(shell.states(), core.libraries(), dismissed) { s, l, _ -> s to l }
            .map { (s, l) ->
                if (s.connection == ShellConnection.Connected) s.library?.let { id -> dismissed.update { it - id } }
                val reason = (s.connection as? ShellConnection.Ended)?.reason as? ConnectionEnd.Refused
                if (reason != null && s.library != null && logged != s.library to reason) {
                    logged = s.library to reason
                    log("the library ended the connection: status ${reason.status}, ${reason.detail}")
                }
                stateOf(s, l)
            }
    }

    /**
     * Shows another library, first keeping [keep], the place and position shown in the one
     * leaving: what is kept is the active library's, so it is kept before the switch.
     */
    fun switch(id: String, keep: LastShown? = null) {
        if (keep != null) keepLastShown(keep.place, keep.position.toInt())
        try {
            core.switch(id)
        } catch (e: LibraryException) {
            log("switching to a library failed: $e")
        }
    }

    /** The place and position last kept for the shown library. */
    fun lastShown(): LastShown? = shell.lastShown()

    /** Keeps [place] and [position] for the shown library. */
    fun keepLastShown(place: Place, position: Int) {
        try {
            shell.keepLastShown(place, position.toULong())
        } catch (e: ShellException) {
            log("keeping the place shown failed: $e")
        }
    }

    /** Ends the wait before the next attempt, so that it is made at once. */
    fun retryNow() = shell.retryNow()

    /** Puts the local network's page aside for the shown library. */
    fun dismissLocalNetwork() {
        val id = shell.state().library ?: return
        dismissed.update { it + id }
    }
}

/** How long after one check of a library that does not answer the next is made. */
private val CHECK_PAUSE = 2.seconds

/**
 * Asks the library of [states] whether it answers, with [check] at each of its addresses that
 * is not held back, all at once, at once and then [pause] after each round, for as long as it
 * is being tried again; never otherwise. The core hears of an answer and ends `Retrying`, or
 * tries again at once, so the banner goes with nothing touched, where the core's own attempts
 * may be 30 seconds apart.
 */
@OptIn(ExperimentalCoroutinesApi::class)
suspend fun checkWhileRetrying(states: Flow<FrameState>, pause: Duration, check: suspend (address: String) -> Unit) =
    states
        .map { s ->
            val retrying = s.shell.connection as? ShellConnection.Retrying
            if (retrying == null) emptyList() else s.entry?.addresses.orEmpty() - retrying.heldBack.toSet()
        }
        // A failed attempt of the core's own is a new `Retrying`, which must not start this over.
        .distinctUntilChanged()
        .collectLatest { addresses ->
            while (addresses.isNotEmpty()) {
                coroutineScope { addresses.forEach { launch { check(it) } } }
                delay(pause)
            }
        }

/**
 * The frame's [FrameState], kept across rotation and the commands that need a scope. One for
 * the activity, so every page that shows the connection reads the same state.
 */
class LibraryViewModel(
    private val logic: LibraryFrameLogic,
    private val check: suspend (address: String) -> Unit,
) : ViewModel() {
    /**
     * Writing what the device keeps syncs a file, so it is off the main thread, in order:
     * a switch queued after a keep happens after it. A scope that outlives the composition.
     */
    private val disk = Dispatchers.IO.limitedParallelism(1)

    var state by mutableStateOf(logic.initial())
        private set

    init {
        logic.states().onEach { state = it }.launchIn(viewModelScope)
    }

    /** [checkWhileRetrying] over [state], until cancelled: for while the app is on screen. */
    suspend fun keepChecking() = checkWhileRetrying(snapshotFlow { state }, CHECK_PAUSE, check)

    /** Keeps [keep], the place shown, then shows the library [id]. */
    fun switch(id: String, keep: LastShown?) {
        viewModelScope.launch(disk) { logic.switch(id, keep) }
    }

    fun retryNow() = logic.retryNow()

    fun dismissLocalNetwork() = logic.dismissLocalNetwork()

    fun lastShown() = logic.lastShown()

    fun keepLastShown(place: Place, position: Int) {
        viewModelScope.launch(disk) { logic.keepLastShown(place, position) }
    }
}
