// The library frame's rules, with no Android types so host tests run them
// (docs/design/android.md, "The app's structure"; docs/design/android-screens.md, "The
// top level", "A grid's states" and "The account list").
package dev.beaw.hoard.ui.library

import dev.beaw.hoard.core.ConnectionEnd
import dev.beaw.hoard.core.LibraryEntry
import dev.beaw.hoard.core.LastShown
import dev.beaw.hoard.core.LibraryRole
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.ShellConnection
import dev.beaw.hoard.ui.pairing.addressInWords
import dev.beaw.hoard.core.ShellState
import java.text.BreakIterator
import java.util.Locale

/** The four places, in the order of the navigation bar and rail. */
enum class PlaceTab { All, Inbox, Collections, Tags }

/** What the frame shows in the place's area, or above it. */
sealed interface FramePage {
    /** The place itself. */
    data object None : FramePage

    /** The place, with the banner for a connection that dropped under it. */
    data object Banner : FramePage

    /** The library does not answer and nothing is on screen. */
    data class CantReach(val host: String, val port: Int) : FramePage

    /** As [CantReach], at a local address Android has not let the app reach. */
    data class LocalNetwork(val address: String) : FramePage

    /** The library refuses this device's token. */
    data object NoLongerPaired : FramePage

    /** The library ended the connection with another refusal. */
    data object CouldntOpen : FramePage
}

/** The place a tab shows at its top level. */
fun placeOf(tab: PlaceTab): Place = when (tab) {
    PlaceTab.All -> Place.All
    PlaceTab.Inbox -> Place.Inbox
    PlaceTab.Collections -> Place.Collections
    PlaceTab.Tags -> Place.Tags
}

/** Where the app opens: a tab, and the first tile shown in its grid. */
data class StartPlace(val tab: PlaceTab, val position: Int)

/**
 * Where to open a library from the place and position last shown in it: a place inside a
 * tab, and the Trash, open at the tab's top. Nothing kept is All at its top.
 */
fun startPlace(shown: LastShown?): StartPlace {
    shown ?: return StartPlace(PlaceTab.All, 0)
    val own = when (shown.place) {
        Place.All -> PlaceTab.All
        Place.Inbox -> PlaceTab.Inbox
        Place.Collections -> PlaceTab.Collections
        Place.Tags -> PlaceTab.Tags
        else -> null
    }
    if (own != null) return StartPlace(own, shown.position.coerceAtMost(Int.MAX_VALUE.toULong()).toInt())
    val tab = when (shown.place) {
        is Place.Collection -> PlaceTab.Collections
        is Place.Tag -> PlaceTab.Tags
        else -> PlaceTab.All
    }
    return StartPlace(tab, 0)
}

/**
 * Whether something is on screen, for [framePage]'s choice between the banner and Can't
 * reach: for All and the Inbox, whether their grid has shown anything ([gridShown]); for
 * Collections and Tags, until `android-places`, whether the library has answered
 * ([answered], see [answeredSinceShown]).
 */
fun somethingShown(tab: PlaceTab, gridShown: Boolean, answered: Boolean): Boolean = when (tab) {
    PlaceTab.All, PlaceTab.Inbox -> gridShown
    PlaceTab.Collections, PlaceTab.Tags -> answered
}

/**
 * Which page the connection leads to. [shownSomething] is whether something is on
 * screen ([somethingShown]); [localWithoutPermission] whether [address] is local and the permission is not held.
 */
fun framePage(
    connection: ShellConnection,
    shownSomething: Boolean,
    localWithoutPermission: Boolean,
    address: String,
): FramePage = when (connection) {
    ShellConnection.NoLibrary, ShellConnection.Connecting, ShellConnection.Connected -> FramePage.None
    is ShellConnection.Retrying -> when {
        shownSomething -> FramePage.Banner
        localWithoutPermission -> FramePage.LocalNetwork(address)
        else -> addressInWords(address).let { FramePage.CantReach(it.host, it.port) }
    }
    is ShellConnection.Ended -> when (connection.reason) {
        ConnectionEnd.DeviceRevoked -> FramePage.NoLongerPaired
        is ConnectionEnd.Refused -> FramePage.CouldntOpen
    }
}

/**
 * Whether the library has answered since it was shown: it did before ([seen]), or the
 * shell is connected or holds what only a connection reads. The Flow conflates and the
 * core may skip a state, so a short `Connected` can be missed.
 */
fun answeredSinceShown(seen: Boolean, shell: ShellState): Boolean =
    seen || shell.connection == ShellConnection.Connected ||
        shell.serverVersion != null || shell.inboxCount != null || shell.role != null

/** The Inbox's badge: nothing for none, the count to 999, else [many]. */
fun inboxBadge(count: ULong?, many: String): String? = when {
    count == null || count == 0uL -> null
    count > 999uL -> many
    else -> count.toString()
}

/** Which of the account list's four role lines applies. */
enum class RoleLine { Admin, Editor, Viewer, Unknown }

fun roleLine(role: LibraryRole?): RoleLine = when (role) {
    LibraryRole.ADMIN -> RoleLine.Admin
    LibraryRole.EDITOR -> RoleLine.Editor
    LibraryRole.VIEWER -> RoleLine.Viewer
    LibraryRole.OTHER, null -> RoleLine.Unknown
}

/** The role the shell read, else the one the library's entry kept. */
fun shownRole(shellRole: LibraryRole?, entry: LibraryEntry?): LibraryRole? = shellRole ?: entry?.role

/** The first letter of [name], whole, upper-cased; "?" for none. */
fun avatarLetter(name: String): String {
    if (name.isEmpty()) return "?"
    val breaks = BreakIterator.getCharacterInstance()
    breaks.setText(name)
    return name.substring(0, breaks.next()).uppercase(Locale.getDefault())
}

/** A library's address as the list shows it: the host, with the port unless it is Hoard's. */
fun addressShown(address: String): String {
    val (host, port) = addressInWords(address)
    return if (port == 4673) host else "$host:$port"
}

/** The library to show after [forgotten] goes: the one after it as the list was, else the one before. */
fun shownAfterForget(before: List<LibraryEntry>, forgotten: String): String? {
    val at = before.indexOfFirst { it.id == forgotten }
    if (at == -1) return null
    return (before.getOrNull(at + 1) ?: before.getOrNull(at - 1))?.id
}

/** Where the account card goes: its [x] and [y], and the [maxHeight] it may have there. */
data class CardPlace(val x: Int, val y: Int, val maxHeight: Int)

/**
 * The card's place under an anchor: its top [gap] under the anchor's bottom, its end at
 * the anchor's end, kept in the window, and no taller than the room from there to the
 * window's bottom less [bottomInset] (its content scrolls), so it never moves up over the
 * anchor.
 */
fun cardPlace(
    anchorLeft: Int,
    anchorRight: Int,
    anchorBottom: Int,
    windowWidth: Int,
    windowHeight: Int,
    cardWidth: Int,
    gap: Int,
    bottomInset: Int,
    ltr: Boolean,
): CardPlace {
    val end = if (ltr) anchorRight - cardWidth else anchorLeft
    val x = end.coerceIn(0, (windowWidth - cardWidth).coerceAtLeast(0))
    val y = anchorBottom + gap
    return CardPlace(x, y, (windowHeight - bottomInset - y).coerceAtLeast(0))
}
