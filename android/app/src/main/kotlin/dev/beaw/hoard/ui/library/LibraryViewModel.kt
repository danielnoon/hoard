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
                if (s.connection == ShellConnection.Connected) connectedSince = true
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
     * Forgets [id], telling its library. When the one shown was forgotten and another
     * remains, the one after it in the list as it was is shown.
     */
    suspend fun forget(id: String): ForgetOutcome {
        val before = core.state()
        val told = try {
            core.forget(id)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            log("forgetting a library failed: $e")
            return ForgetOutcome(ForgetResult.Failed, before.libraries.isNotEmpty())
        }
        val after = core.state()
        if (before.active == id && after.libraries.isNotEmpty()) {
            val next = shownAfterForget(before.libraries, id)
            if (next != null && next != after.active && after.libraries.any { it.id == next }) switch(next)
        }
        return ForgetOutcome(if (told) ForgetResult.Done else ForgetResult.NotTold, after.libraries.isNotEmpty())
    }
}

/** The frame's [FrameState], kept across rotation and the commands that need a scope. */
class LibraryViewModel(private val logic: LibraryFrameLogic) : ViewModel() {
    var state by mutableStateOf(logic.initial())
        private set

    init {
        logic.states().onEach { state = it }.launchIn(viewModelScope)
    }

    fun switch(id: String) = logic.switch(id)

    fun retryNow() = logic.retryNow()

    fun recheckLocalNetwork() = logic.recheckLocalNetwork()

    /** Forgets [id]; [done] gets how it went, on the main thread. */
    fun forget(id: String, done: (ForgetOutcome) -> Unit) {
        viewModelScope.launch { done(logic.forget(id)) }
    }
}
