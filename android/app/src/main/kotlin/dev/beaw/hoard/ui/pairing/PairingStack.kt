// What pairing does to the back stack, as plain functions over a list of keys so host
// tests run them (docs/design/android.md, "The pairing flow").
package dev.beaw.hoard.ui.pairing

import androidx.navigation3.runtime.NavKey
import dev.beaw.hoard.ui.ConfirmPairing
import dev.beaw.hoard.ui.Library
import dev.beaw.hoard.ui.PairAnother
import dev.beaw.hoard.ui.PairWithLink
import dev.beaw.hoard.ui.PairingProblem
import dev.beaw.hoard.ui.Scanner

private fun NavKey.pairingOrigin(): PairingOrigin? = when (this) {
    is ConfirmPairing -> origin
    is PairingProblem -> origin
    else -> null
}

/** Pushes [key] unless the top is the same key, which would share its saved state. */
private fun MutableList<NavKey>.pushed(key: NavKey) {
    if (lastOrNull() != key) add(key)
}

/**
 * What a look at a code leads to: its confirmation, or the page for why not. With
 * [replace] it takes the place of the top entry (Try again). A link from another app
 * ([PairingOrigin.External], not a replacement) takes the place of whatever the
 * previous such link pushed: the newest wins.
 */
fun MutableList<NavKey>.showLook(link: String, looked: Looked, origin: PairingOrigin, replace: Boolean) {
    val key: NavKey = when (looked) {
        is Looked.Code -> ConfirmPairing(link, looked.code, origin)
        is Looked.Failed -> PairingProblem(looked.problem, link, origin)
    }
    if (replace) {
        if (isNotEmpty()) removeAt(lastIndex)
    } else if (origin == PairingOrigin.External) {
        removeAll { it.pairingOrigin() == PairingOrigin.External }
    }
    pushed(key)
}

/**
 * What pairing leads to: the library, a page for why not, or, when the library refused
 * the name, the confirmation with the field's error. [look] is what the code said.
 */
fun MutableList<NavKey>.afterPairing(
    paired: Paired,
    link: String,
    look: LookedCode?,
    origin: PairingOrigin,
    deviceName: String,
) {
    when (paired) {
        Paired.Done -> {
            clear()
            add(Library)
        }
        Paired.NameRefused -> {
            // Only a page can be on top of a refused name worth returning from; on the
            // confirmation itself it stays, as it is.
            if (look != null && lastOrNull() is PairingProblem) {
                removeAt(lastIndex)
                pushed(ConfirmPairing(link, look, origin, refusedName = deviceName))
            }
        }
        is Paired.Failed -> {
            if (isNotEmpty()) removeAt(lastIndex)
            pushed(PairingProblem(paired.problem, link, origin, deviceName, look))
        }
    }
}

/**
 * Back from a page to where pairing was started: Pair with a link for `Link`; for the
 * others, off the entries of that origin only, to whatever was under them.
 */
fun MutableList<NavKey>.leavePairing(origin: PairingOrigin) {
    if (origin == PairingOrigin.Link && any { it is PairWithLink }) {
        while (last() !is PairWithLink) removeAt(lastIndex)
    } else {
        while (size > 1 && lastOrNull()?.pairingOrigin() == origin) removeAt(lastIndex)
    }
}

/**
 * Opens the scanner: back to it, off what was pushed over it, when one is in the stack
 * already (never two equal keys), else pushed.
 */
private fun MutableList<NavKey>.showScanner() {
    if (Scanner in this) {
        while (last() != Scanner) removeAt(lastIndex)
    } else {
        add(Scanner)
    }
}

/** Scan a code. */
fun MutableList<NavKey>.openScanner() = showScanner()

/**
 * A page's second button for a link from another app: leaves that link's entries, then
 * opens the scanner, or Pair with a link on a device with no camera.
 */
fun MutableList<NavKey>.scanAnother(hasCamera: Boolean) {
    leavePairing(PairingOrigin.External)
    if (hasCamera) showScanner() else pushed(PairWithLink)
}

/**
 * Pair with another library, from the account list: the first pairing screen over the
 * library. Everything pairing pushes goes over it, and [leavePairing] stops at it.
 */
fun MutableList<NavKey>.openPairAnother() = pushed(PairAnother)

/** Close on [PairAnother], and back: pops it, only if it is on top. */
fun MutableList<NavKey>.closePairAnother() {
    if (lastOrNull() is PairAnother) removeAt(lastIndex)
}
