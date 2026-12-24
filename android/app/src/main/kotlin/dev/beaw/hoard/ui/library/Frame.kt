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
import dev.beaw.hoard.ui.grid.GridView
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

    /**
     * In place of the place: the library does not answer, and a local address of its is one
     * Android has not let the app reach. [dismissible] where the place has shown something.
     */
    data class LocalNetwork(val dismissible: Boolean) : FramePage

    /** The place, with the local network's banner: its page was put aside, or has no room. */
    data object LocalNetworkBanner : FramePage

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

/** Where the app opens: a place, on its tab, and the first tile shown in its grid. */
data class StartPlace(val tab: PlaceTab, val place: Place, val position: Int)

/**
 * Where to open a library from the place and position last shown in it: any place of the
 * four tabs, nested ones included, at the position kept; the Trash opens All at its top.
 * Nothing kept is All at its top.
 */
fun startPlace(shown: LastShown?): StartPlace {
    shown ?: return StartPlace(PlaceTab.All, Place.All, 0)
    if (shown.place == Place.Trash) return StartPlace(PlaceTab.All, Place.All, 0)
    return StartPlace(tabOf(shown.place), shown.place, shown.position.coerceAtMost(Int.MAX_VALUE.toULong()).toInt())
}

/**
 * Which page the connection leads to. [shownSomething] is whether the grid shown has shown
 * anything (`GridView.shownSomething`); [onLocalNetwork] whether the phone is on Wi-Fi or
 * Ethernet, where an address held back might be the library's; [dismissed] whether the local
 * network's page was put aside for the library.
 */
fun framePage(
    connection: ShellConnection,
    shownSomething: Boolean,
    onLocalNetwork: Boolean,
    address: String,
    dismissed: Boolean,
): FramePage = when (connection) {
    ShellConnection.NoLibrary, ShellConnection.Connecting, ShellConnection.Connected -> FramePage.None
    is ShellConnection.Retrying -> when {
        !localNetworkInTheWay(connection, onLocalNetwork) ->
            if (shownSomething) FramePage.Banner else addressInWords(address).let { FramePage.CantReach(it.host, it.port) }
        dismissed && shownSomething -> FramePage.LocalNetworkBanner
        else -> FramePage.LocalNetwork(dismissible = shownSomething)
    }
    is ShellConnection.Ended -> when (connection.reason) {
        ConnectionEnd.DeviceRevoked -> FramePage.NoLongerPaired
        is ConnectionEnd.Refused -> FramePage.CouldntOpen
    }
}

/** Whether an address held back might be the library's. */
private fun localNetworkInTheWay(retrying: ShellConnection.Retrying, onLocalNetwork: Boolean) =
    retrying.heldBack.isNotEmpty() && onLocalNetwork

/**
 * The page for the place whose grid is [grid] (null before it is made): whether that grid has
 * shown anything decides between a banner and Can't reach, and whether the local network's page
 * can be put aside.
 */
fun pageForGrid(
    connection: ShellConnection,
    grid: GridView?,
    onLocalNetwork: Boolean,
    address: String,
    dismissed: Boolean,
): FramePage = framePage(connection, grid?.shownSomething == true, onLocalNetwork, address, dismissed)

/**
 * The page for a place opened over a viewer: a banner, the local network's by the same rule,
 * whenever the library is being tried
 * again, and never a page. A place there that has shown nothing says so itself, under the
 * banner: a page in its place would have none of the library's ways on.
 */
fun pageOverViewer(connection: ShellConnection, onLocalNetwork: Boolean): FramePage = when {
    connection !is ShellConnection.Retrying -> FramePage.None
    localNetworkInTheWay(connection, onLocalNetwork) -> FramePage.LocalNetworkBanner
    else -> FramePage.Banner
}

/**
 * Whether the person's activity (a tab switch) asks the core to try the library at once,
 * instead of waiting out its backoff: only while a banner is the page. The other pages have
 * buttons of their own.
 */
fun retryOnActivity(page: FramePage): Boolean =
    page == FramePage.Banner || page == FramePage.LocalNetworkBanner

/**
 * Whether the shown library's grids are made anew: its connection left `Ended` (a refused
 * or revoked device) for `Connecting` or `Connected`, as when the library is paired again.
 */
fun connectionStartsOver(previous: ShellConnection, now: ShellConnection): Boolean =
    previous is ShellConnection.Ended && (now == ShellConnection.Connecting || now == ShellConnection.Connected)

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
