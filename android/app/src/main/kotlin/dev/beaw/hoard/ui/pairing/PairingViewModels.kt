package dev.beaw.hoard.ui.pairing

import android.content.Context
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.net.holdsLocalNetwork
import dev.beaw.hoard.net.isLocal
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

private const val TAG = "Pairing"

fun pairingOver(core: HoardCore, context: Context) = Pairing(
    core,
    { Log.w(TAG, it) },
    LocalNetworkGate({ isLocal(it) }, { holdsLocalNetwork(context) }),
)

/**
 * Something done with a code, kept until the screen has acted on it: the state a
 * request in flight and its answer live in, across rotation.
 */
open class Attempt<T : Any>(
    /** The scope requests run in; the ViewModel's own unless a host test, which has no main dispatcher, gives one. */
    private val scope: CoroutineScope? = null,
) : ViewModel() {
    /** A request is in flight. */
    var working by mutableStateOf(false)
        protected set

    /** The answer, for the screen to act on once and then [consume]. */
    var outcome by mutableStateOf<T?>(null)
        protected set

    open fun consume() {
        outcome = null
    }

    private var job: Job? = null

    /**
     * Starts [request]. While one is in flight a second is ignored, unless [replace]: the
     * newest wins, and the one in flight is cancelled.
     */
    protected fun run(replace: Boolean = false, request: suspend () -> T) {
        if (working && !replace) return
        job?.cancel()
        working = true
        val mine = (scope ?: viewModelScope).launch { outcome = request() }
        job = mine
        mine.invokeOnCompletion { if (job === mine) working = false }
    }

    /** Gives up the request in flight, leaving no outcome. */
    open fun cancel() {
        job?.cancel()
        job = null
        working = false
    }
}

/** Pair with a link: looks at the pasted code. */
class PairWithLinkViewModel(private val pairing: Pairing) : Attempt<Pair<String, Looked>>() {
    fun look(link: String, ask: suspend () -> Boolean) = run { link to pairing.look(link, ask) }
}

/**
 * The scanner: looks at a code the camera read. [scan], the code last acted on, is held
 * here so that a rotation does not make the code in view act again.
 */
class ScannerViewModel(private val pairing: Pairing) : Attempt<Pair<String, Looked>>() {
    val scan = ScanState { System.nanoTime() / 1_000_000 }

    fun look(link: String, ask: suspend () -> Boolean) = run { link to pairing.look(link, ask) }
}

/** The confirmation: pairs. */
class ConfirmPairingViewModel(private val pairing: Pairing) : Attempt<Paired>() {
    /** The library refused the name last tried; cleared by the next edit. */
    var nameRefused by mutableStateOf(false)

    /** The edit that cleared the error a retried pairing arrived with. */
    var refusedCleared by mutableStateOf(false)

    /** The name last tried, for the page if the pairing fails. */
    var attempted = ""
        private set

    fun pair(link: String, look: LookedCode, deviceName: String, ask: suspend () -> Boolean) = run {
        attempted = deviceName
        pairing.pair(link, look, deviceName, ask).also { nameRefused = it == Paired.NameRefused }
    }

    fun alreadyPaired(address: String) = pairing.alreadyPaired(address)
}

/** A page's Try again: repeats the look, or the pairing when it failed while pairing. */
class PairingProblemViewModel(private val pairing: Pairing) : Attempt<PairingProblemViewModel.Result>() {
    sealed interface Result {
        data class Looked(val looked: dev.beaw.hoard.ui.pairing.Looked) : Result
        data class Paired(val paired: dev.beaw.hoard.ui.pairing.Paired) : Result
    }

    fun again(link: String, deviceName: String?, look: LookedCode?, ask: suspend () -> Boolean) = run {
        if (deviceName == null) {
            Result.Looked(pairing.look(link, ask))
        } else {
            Result.Paired(pairing.pair(link, look, deviceName, ask))
        }
    }
}

/**
 * A link opened from another app, checked for the whole activity. The link is kept in
 * [handle] from [open] until its outcome is consumed or the look cancelled, so a process
 * killed meanwhile looks at it again when the activity is made anew; [ask] asks for the
 * local-network permission.
 */
class LinkViewModel(
    private val handle: SavedStateHandle,
    private val pairing: Pairing,
    private val ask: suspend () -> Boolean,
    scope: CoroutineScope? = null,
) : Attempt<Pair<String, Looked>>(scope) {
    init {
        handle.get<String>(LINK)?.let(::open)
    }

    fun open(link: String) {
        handle[LINK] = link
        // The newest link wins, over an earlier one's answer the screen has not shown too.
        outcome = null
        run(replace = true) { link to pairing.look(link, ask) }
    }

    override fun consume() {
        // Only the link answered: a newer one's answer is still to come.
        if (outcome?.first == handle.get<String>(LINK)) handle.remove<String>(LINK)
        super.consume()
    }

    override fun cancel() {
        handle.remove<String>(LINK)
        super.cancel()
    }

    private companion object {
        const val LINK = "link"
    }
}
