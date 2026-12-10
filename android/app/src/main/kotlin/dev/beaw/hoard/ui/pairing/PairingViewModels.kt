package dev.beaw.hoard.ui.pairing

import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.beaw.hoard.core.HoardCore
import kotlinx.coroutines.launch

private const val TAG = "Pairing"

fun pairingOver(core: HoardCore) = Pairing(core) { Log.w(TAG, it) }

/**
 * Something done with a code, kept until the screen has acted on it: the state a
 * request in flight and its answer live in, across rotation.
 */
open class Attempt<T : Any> : ViewModel() {
    /** A request is in flight. */
    var working by mutableStateOf(false)
        protected set

    /** The answer, for the screen to act on once and then [consume]. */
    var outcome by mutableStateOf<T?>(null)
        protected set

    fun consume() {
        outcome = null
    }

    protected fun run(request: suspend () -> T) {
        if (working) return
        working = true
        viewModelScope.launch {
            try {
                outcome = request()
            } finally {
                working = false
            }
        }
    }
}

/** Pair with a link: looks at the pasted code. */
class PairWithLinkViewModel(private val pairing: Pairing) : Attempt<Pair<String, Looked>>() {
    fun look(link: String) = run { link to pairing.look(link) }
}

/** The confirmation: pairs. */
class ConfirmPairingViewModel(private val pairing: Pairing) : Attempt<Paired>() {
    /** The library refused the name last tried; cleared by the next edit. */
    var nameRefused by mutableStateOf(false)

    /** The name last tried, for the page if the pairing fails. */
    var attempted = ""
        private set

    fun pair(link: String, look: LookedCode, deviceName: String) = run {
        attempted = deviceName
        pairing.pair(link, look, deviceName).also { nameRefused = it == Paired.NameRefused }
    }

    fun alreadyPaired(address: String) = pairing.alreadyPaired(address)
}

/** A page's Try again: repeats the look, or the pairing when it failed while pairing. */
class PairingProblemViewModel(private val pairing: Pairing) : Attempt<PairingProblemViewModel.Result>() {
    sealed interface Result {
        data class Looked(val looked: dev.beaw.hoard.ui.pairing.Looked) : Result
        data class Paired(val paired: dev.beaw.hoard.ui.pairing.Paired) : Result
    }

    fun again(link: String, deviceName: String?) = run {
        if (deviceName == null) {
            Result.Looked(pairing.look(link))
        } else {
            Result.Paired(pairing.pair(link, null, deviceName))
        }
    }
}

/** A link opened from another app, checked for the whole activity. */
class LinkViewModel(private val pairing: Pairing) : Attempt<Pair<String, Looked>>() {
    fun open(link: String) = run { link to pairing.look(link) }
}
