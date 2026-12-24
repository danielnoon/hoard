// Each screen's key on Navigation 3's back stack, saved with it by serialization
// (docs/design/android.md, "The app's structure").
package dev.beaw.hoard.ui

import androidx.navigation3.runtime.NavKey
import dev.beaw.hoard.core.LinkRead
import dev.beaw.hoard.ui.pairing.LookedCode
import dev.beaw.hoard.ui.pairing.PairingOrigin
import dev.beaw.hoard.ui.pairing.Problem
import kotlinx.serialization.Serializable

/** The first pairing screen, shown while no library is paired. */
@Serializable
data object FirstPairing : NavKey

/**
 * The first pairing screen opened over the library from the account list, with a close
 * button.
 */
@Serializable
data object PairAnother : NavKey

/** The active library: its frame. */
@Serializable
data object Library : NavKey

/** Settings: each paired library, this device's name in it, and forgetting it. */
@Serializable
data object Settings : NavKey

/** About Hoard: the versions, the project's pages and the licences. */
@Serializable
data object About : NavKey

/** Hoard's licence: both texts. */
@Serializable
data object Licence : NavKey

/** What the app is built with, each with its licence. */
@Serializable
data object OpenSourceLicences : NavKey

/** The scanner: the camera's picture, for reading a pairing code. */
@Serializable
data object Scanner : NavKey

/** Pair with a link: a field for the pasted text. */
@Serializable
data object PairWithLink : NavKey

/** The confirmation: what the code [look]ed like, for the [link] it came with. */
@Serializable
data class ConfirmPairing(
    val link: String,
    val look: LookedCode,
    val origin: PairingOrigin,
    /** The name the library refused on a retried pairing: the field starts with it, with its error. */
    val refusedName: String? = null,
) : NavKey {
    /** Without the link's code: a key is logged and shown in traces. */
    override fun toString() = "ConfirmPairing(link=${redactedLink(link)}, look=$look, origin=$origin, refusedName=$refusedName)"
}

/**
 * A page for a pairing that did not work. [deviceName] is set when it failed while
 * pairing, so Try again repeats the pairing rather than the look.
 */
@Serializable
data class PairingProblem(
    val problem: Problem,
    val link: String,
    val origin: PairingOrigin,
    val deviceName: String? = null,
    /** What the code said, once the look had succeeded: a retried pairing needs it. */
    val look: LookedCode? = null,
) : NavKey {
    /** Without the link's code: a key is logged and shown in traces. */
    override fun toString() =
        "PairingProblem(problem=$problem, link=${redactedLink(link)}, origin=$origin, deviceName=$deviceName, look=$look)"
}

/**
 * A pairing link without its code: the link's addresses and `…` for the code. A text that
 * is not a link prints as `…` whole, as does an older library's link.
 */
fun redactedLink(link: String): String {
    val read = try {
        dev.beaw.hoard.core.pairingLink(link)
    } catch (_: Throwable) {
        null
    }
    if (read !is LinkRead.Addresses) return "…"
    return "hoard://pair?" + read.addresses.joinToString("") { "to=$it&" } + "code=…"
}

/**
 * What names a pairing key's entry: its class and a SHA-256 digest of the link and of the
 * rest of the key, since the key's text no longer holds the code and two links would
 * otherwise share saved state.
 */
fun pairingContentKey(key: NavKey): String {
    val link = when (key) {
        is ConfirmPairing -> key.link
        is PairingProblem -> key.link
        else -> ""
    }
    val digest = java.security.MessageDigest.getInstance("SHA-256")
        .digest("$link\u0000$key".toByteArray(Charsets.UTF_8))
    return "${key::class.simpleName}:" + digest.joinToString("") { "%02x".format(it) }
}

/**
 * A place inside a tab's back stack in the library frame, carrying the library's id: [place]
 * is `token(Place)` (`ui/library/TabStacks.kt`), since the core's place is not serializable.
 */
@Serializable
data class PlaceKey(val library: String, val place: String) : NavKey

/**
 * The results screen of a search over a tab's place, in the same back stack: [id] is
 * `ShownSearch.id` (`ui/library/TabStacks.kt`).
 */
@Serializable
data class SearchKey(val library: String, val id: Long) : NavKey

/** Which grid a viewer is over, enough to make it again after process death. */
@Serializable
sealed interface GridRef {
    /** A place's own grid: [place] is `token(Place)` (`ui/library/TabStacks.kt`). */
    @Serializable
    data class OfPlace(val place: String) : GridRef

    /** The grid of the place page [id] over a viewer ([PlaceOver.overId]): that page's own, whose order and scroll are its. */
    @Serializable
    data class OfOver(val id: String, val place: String) : GridRef

    /** The grid of a search shown over a place, as `ShownSearch` holds it. */
    @Serializable
    data class OfSearch(val id: Long, val place: String, val text: String, val everywhere: Boolean) : GridRef
}

/**
 * The viewer, over [grid] of [library], opened at [position] among the grid's items. Drawn
 * over `Library`, which stays under it (`ui/viewer/ViewerScene.kt`); the item it moves to is
 * kept in its entry's saved state, so a restore opens at the item last shown. [depth] is the
 * stack's size when it was pushed: two viewers of the same item are two keys, so each has its
 * own state and exit ([viewerOver]).
 */
@Serializable
data class Viewer(val library: String, val grid: GridRef, val position: Long, val depth: Int = 0) : NavKey

/**
 * A tag's or a collection's place as a page over the viewer it was followed from, or over
 * another such place: [place] is `token(Place)` (`ui/library/TabStacks.kt`). A page of its own
 * with the usual page move (`ui/library/PlaceOver.kt`); the viewer under it stays on the stack.
 */
@Serializable
data class PlaceOver(val library: String, val place: String, val depth: Int = 0) : NavKey

/** What names a place page's own grid among the pages on the stack: its depth and place. */
val PlaceOver.overId: String get() = "$depth:$place"

/** The viewer to push over [stack]: its [Viewer.depth] makes it unlike any other on the stack. */
fun viewerOver(stack: List<NavKey>, library: String, grid: GridRef, position: Long): Viewer =
    Viewer(library, grid, position, stack.size)

/** The place page to push over [stack], unlike any other on it ([PlaceOver.depth]). */
fun placeOver(stack: List<NavKey>, library: String, place: String): PlaceOver =
    PlaceOver(library, place, stack.size)
