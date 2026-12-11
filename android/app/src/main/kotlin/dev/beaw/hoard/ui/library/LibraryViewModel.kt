package dev.beaw.hoard.ui.library

import android.content.Context
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.beaw.hoard.core.ConnectionEnd
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.LibrariesState
import dev.beaw.hoard.core.LibraryException
import dev.beaw.hoard.core.ShellConnection
import dev.beaw.hoard.core.ShellState
import dev.beaw.hoard.flows.libraries
import dev.beaw.hoard.flows.states
import dev.beaw.hoard.net.holdsLocalNetwork
import dev.beaw.hoard.net.isLocal
import dev.beaw.hoard.ui.pairing.LocalNetworkGate
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.mapLatest
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

private const val TAG = "Library"

fun frameOver(core: HoardCore, context: Context) = LibraryFrameLogic(
    core,
    LocalNetworkGate({ isLocal(it) }, { holdsLocalNetwork(context) }),
    { Log.w(TAG, it) },
)

/** What the frame draws: the shell's state, the libraries, and the page they lead to. */
data class FrameState(
    val shell: ShellState,
    val libraries: LibrariesState,
    val connectedSinceShown: Boolean,
    val localWithoutPermission: Boolean,
) {
    val entry get() = libraries.libraries.firstOrNull { it.id == shell.library }
    val address get() = entry?.address.orEmpty()
    val page get() = framePage(shell.connection, connectedSinceShown, localWithoutPermission, address)
}

/** How forgetting a library went. */
enum class ForgetResult {
    /** Forgotten here and the library told. */
    Done,

    /** Forgotten here; the library could not be told. */
    NotTold,

    /** Nothing was forgotten. */
    Failed,
}

data class ForgetOutcome(val result: ForgetResult, val librariesLeft: Boolean)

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
    fun initial() = FrameState(shell.state(), core.state(), connectedSinceShown = false, localWithoutPermission = false)

    /** The current state, then each change. */
    @OptIn(ExperimentalCoroutinesApi::class)
    fun states(): Flow<FrameState> {
        var shown: String? = null
        var connectedSince = false
        var logged: Pair<String?, ConnectionEnd.Refused>? = null
        return combine(shell.states(), core.libraries(), recheck) { s, l, _ -> s to l }
            .mapLatest { (s, l) ->
                if (s.library != shown) {
                    shown = s.library
                    connectedSince = false
                }
                connectedSince = answeredSinceShown(connectedSince, s)
                val reason = (s.connection as? ShellConnection.Ended)?.reason as? ConnectionEnd.Refused
                if (reason != null && s.library != null && logged != s.library to reason) {
                    logged = s.library to reason
                    log("the library ended the connection: status ${reason.status}, ${reason.detail}")
                }
                val address = l.libraries.firstOrNull { it.id == s.library }?.address.orEmpty()
                // Asked only where it decides the page, and on the IO dispatcher.
                val local = s.connection is ShellConnection.Retrying && !connectedSince && gate.mustAsk(address)
                FrameState(s, l, connectedSince, local)
            }
    }

    /** Asks again whether the local network is the trouble, after the permission was answered. */
    fun recheckLocalNetwork() = recheck.update { it + 1 }

    fun switch(id: String) {
        try {
            core.switch(id)
        } catch (e: LibraryException) {
            log("switching to a library failed: $e")
        }
    }

    /** Ends the wait before the next attempt, so that it is made at once. */
    fun retryNow() = shell.retryNow()

    /**
     * Forgets [id], telling its library. When the one shown is forgotten and another
     * remains, the one after it in the list as it was is shown first, so the first of the
     * list does not flash; if the forgetting fails, the library is shown again.
     */
    suspend fun forget(id: String): ForgetOutcome {
        val before = core.state()
        val shownFirst = before.active == id && before.libraries.size > 1
        if (shownFirst) shownAfterForget(before.libraries, id)?.let(::switch)
        val told = try {
            core.forget(id)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            log("forgetting a library failed: $e")
            if (shownFirst && core.state().libraries.any { it.id == id }) switch(id)
            return ForgetOutcome(ForgetResult.Failed, core.state().libraries.isNotEmpty())
        }
        return ForgetOutcome(if (told) ForgetResult.Done else ForgetResult.NotTold, core.state().libraries.isNotEmpty())
    }
}

/** How forgetting [library] went, for the frame to act on once. */
data class ForgetReport(val library: String, val outcome: ForgetOutcome)

/** The frame's [FrameState], kept across rotation and the commands that need a scope. */
class LibraryViewModel(private val logic: LibraryFrameLogic) : ViewModel() {
    var state by mutableStateOf(logic.initial())
        private set

    /** A forgetting is in flight: another is not started. */
    var forgetting by mutableStateOf(false)
        private set

    /** The last forgetting's end, for the screen to act on and then [consumeForget]. */
    var forgot by mutableStateOf<ForgetReport?>(null)
        private set

    init {
        logic.states().onEach { state = it }.launchIn(viewModelScope)
    }

    fun switch(id: String) = logic.switch(id)

    fun retryNow() = logic.retryNow()

    fun recheckLocalNetwork() = logic.recheckLocalNetwork()

    /** Forgets [id], named [library] in what it tells. A second is ignored while one is in flight. */
    fun forget(id: String, library: String) {
        if (forgetting) return
        forgetting = true
        viewModelScope.launch {
            try {
                forgot = ForgetReport(library, logic.forget(id))
            } finally {
                forgetting = false
            }
        }
    }

    fun consumeForget() {
        forgot = null
    }
}
