package dev.beaw.hoard.ui.library

import android.content.Context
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
import dev.beaw.hoard.net.holdsLocalNetwork
import dev.beaw.hoard.net.isLocal
import dev.beaw.hoard.ui.pairing.LocalNetworkGate
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import dev.beaw.hoard.ui.grid.GridView
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.mapLatest
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.update

private const val TAG = "Library"

fun frameOver(core: HoardCore, context: Context) = LibraryFrameLogic(
    core,
    LocalNetworkGate({ isLocal(it) }, { holdsLocalNetwork(context) }),
    { Log.w(TAG, it) },
)

fun forgetOver(core: HoardCore) = ForgetLogic(core) { Log.w(TAG, it) }

/** What the frame draws: the shell's state, the libraries, and the page they lead to. */
data class FrameState(
    val shell: ShellState,
    val libraries: LibrariesState,
    /** Rises each time the local network is asked about again, so a page that needs it asks again. */
    val recheck: Int = 0,
) {
    val entry get() = libraries.libraries.firstOrNull { it.id == shell.library }
    val address get() = entry?.address.orEmpty()

    /**
     * The page the connection leads to for the place whose grid is [grid] (null before it is
     * made); [local] is whether [address] is local without the permission
     * ([LibraryFrameLogic.localWithoutPermission]).
     */
    fun pageFor(grid: GridView?, local: Boolean) = pageForGrid(shell.connection, grid, local, address)

    /** The page for a place of [library] opened over a viewer ([pageOverViewer]). */
    fun pageOver(library: String): FramePage =
        if (shell.library == library) pageOverViewer(shell.connection) else FramePage.None

    /** The shown library's name: as the shell read it, else as its entry kept it. */
    val libraryName get() = shell.name.ifEmpty { entry?.name.orEmpty() }
}

/**
 * The frame's state and commands over the core, with no Android types of its own
 * (docs/design/android.md, "Screen state"). [log] gets the refusal that ended a connection.
 */
class LibraryFrameLogic(
    private val core: HoardCore,
    private val gate: LocalNetworkGate,
    private val log: (String) -> Unit = {},
) {
    private val shell = core.shell()
    private val recheck = MutableStateFlow(0)

    /** The state as it is now, for the first frame. */
    fun initial() = FrameState(shell.state(), core.state())

    /** The current state, then each change. */
    @OptIn(ExperimentalCoroutinesApi::class)
    fun states(): Flow<FrameState> {
        var logged: Pair<String?, ConnectionEnd.Refused>? = null
        return combine(shell.states(), core.libraries(), recheck) { s, l, r -> Triple(s, l, r) }
            .mapLatest { (s, l, r) ->
                val reason = (s.connection as? ShellConnection.Ended)?.reason as? ConnectionEnd.Refused
                if (reason != null && s.library != null && logged != s.library to reason) {
                    logged = s.library to reason
                    log("the library ended the connection: status ${reason.status}, ${reason.detail}")
                }
                val address = l.libraries.firstOrNull { it.id == s.library }?.address.orEmpty()
                FrameState(s, l, r)
            }
    }

    /**
     * Whether the page for a connection that does not answer is the local network's: only
     * while retrying with nothing shown ([gridShown] false), the one case the answer decides
     * a page; the gate, which may resolve a host name, is asked then and not otherwise.
     */
    suspend fun localWithoutPermission(connection: ShellConnection, gridShown: Boolean, address: String): Boolean =
        connection is ShellConnection.Retrying && !gridShown && gate.mustAsk(address)

    /** Asks again whether the local network is the trouble, after the permission was answered. */
    fun recheckLocalNetwork() = recheck.update { it + 1 }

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
}

/** How long after one check of a library that does not answer the next is made. */
private val CHECK_PAUSE = 2.seconds

/**
 * Asks the library of [states] whether it answers, with [check] and its address, at once and
 * then [pause] after each check, for as long as it is being tried again; never otherwise. The
 * core hears of an answer and ends `Retrying`, so the banner goes with nothing touched, where
 * the core's own attempts may be 30 seconds apart.
 */
@OptIn(ExperimentalCoroutinesApi::class)
suspend fun checkWhileRetrying(states: Flow<FrameState>, pause: Duration, check: suspend (address: String) -> Unit) =
    states
        .map { s -> s.address.takeIf { s.shell.connection is ShellConnection.Retrying && it.isNotEmpty() } }
        // A failed attempt of the core's own is a new `Retrying`, which must not start this over.
        .distinctUntilChanged()
        .collectLatest { address ->
            while (address != null) {
                check(address)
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

    /** [LibraryFrameLogic.localWithoutPermission], off the main thread. */
    suspend fun localWithoutPermission(connection: ShellConnection, gridShown: Boolean, address: String): Boolean =
        withContext(Dispatchers.IO) { logic.localWithoutPermission(connection, gridShown, address) }

    fun lastShown() = logic.lastShown()

    fun keepLastShown(place: Place, position: Int) {
        viewModelScope.launch(disk) { logic.keepLastShown(place, position) }
    }

    fun recheckLocalNetwork() = logic.recheckLocalNetwork()
}
