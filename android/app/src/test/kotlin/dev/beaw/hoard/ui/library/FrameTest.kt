package dev.beaw.hoard.ui.library

import dev.beaw.hoard.core.Abilities
import dev.beaw.hoard.core.ConnectionEnd
import dev.beaw.hoard.core.LastShown
import dev.beaw.hoard.core.LibraryEntry
import dev.beaw.hoard.core.LibraryRole
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.ShellConnection
import dev.beaw.hoard.core.ShellState
import dev.beaw.hoard.core.GridState
import dev.beaw.hoard.core.GridStatus
import dev.beaw.hoard.ui.grid.GridPage
import dev.beaw.hoard.ui.grid.GridView
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The frame's rules (docs/design/android-screens.md, "A grid's states"). */
class FrameTest {
    private val address = "http://100.101.12.7:4673"
    private val retrying = ShellConnection.Retrying(1000uL, emptyList())
    private val heldBack = ShellConnection.Retrying(1000uL, listOf("http://192.168.1.20:4673"))
    private val revoked = ShellConnection.Ended(ConnectionEnd.DeviceRevoked)
    private val refused = ShellConnection.Ended(ConnectionEnd.Refused(500u, "no"))

    private fun page(connection: ShellConnection, since: Boolean = false, onWifi: Boolean = false, dismissed: Boolean = false) =
        framePage(connection, since, onWifi, address, dismissed)

    @Test
    fun grids_start_over_only_when_the_connection_leaves_ended_for_a_working_one() {
        val all = listOf(
            ShellConnection.NoLibrary, ShellConnection.Connecting, ShellConnection.Connected,
            retrying, revoked, refused,
        )
        val starts = setOf(
            revoked to ShellConnection.Connecting, revoked to ShellConnection.Connected,
            refused to ShellConnection.Connecting, refused to ShellConnection.Connected,
        )
        for (previous in all) for (now in all) {
            assertEquals("$previous to $now", (previous to now) in starts, connectionStartsOver(previous, now))
        }
    }

    @Test
    fun a_connection_that_is_not_failing_leaves_the_place_alone() {
        for (connection in listOf(ShellConnection.NoLibrary, ShellConnection.Connecting, ShellConnection.Connected)) {
            for (since in listOf(false, true)) {
                for (onWifi in listOf(false, true)) {
                    assertEquals(FramePage.None, page(connection, since, onWifi))
                }
            }
        }
    }

    @Test
    fun retrying_after_the_library_answered_is_the_banner_when_the_local_network_is_not_the_matter() {
        assertEquals(FramePage.Banner, page(retrying, since = true, onWifi = true))
        assertEquals(FramePage.Banner, page(heldBack, since = true, onWifi = false, dismissed = true))
    }

    @Test
    fun retrying_with_an_address_held_back_on_wifi_or_ethernet_is_the_local_networks_page_in_every_place() {
        // Only a place that has shown something has something to go on looking at.
        assertEquals(FramePage.LocalNetwork(dismissible = true), page(heldBack, since = true, onWifi = true))
        assertEquals(FramePage.LocalNetwork(dismissible = false), page(heldBack, onWifi = true))
    }

    @Test
    fun dismissed_a_place_that_has_shown_something_gets_the_local_networks_banner() {
        assertEquals(FramePage.LocalNetworkBanner, page(heldBack, since = true, onWifi = true, dismissed = true))
        assertEquals(FramePage.LocalNetwork(dismissible = false), page(heldBack, onWifi = true, dismissed = true))
    }

    @Test
    fun retrying_otherwise_is_cant_reach_with_the_host_and_port() {
        val cantReach = FramePage.CantReach("100.101.12.7", 4673)
        // Nothing held back; or on mobile data, where no local address can be the library's.
        assertEquals(cantReach, page(retrying, onWifi = true))
        assertEquals(cantReach, page(heldBack, onWifi = false))
    }

    @Test
    fun an_end_is_its_own_page_whatever_came_before() {
        for (since in listOf(false, true)) {
            for (onWifi in listOf(false, true)) {
                assertEquals(FramePage.NoLongerPaired, page(revoked, since, onWifi, dismissed = true))
                assertEquals(FramePage.CouldntOpen, page(refused, since, onWifi))
            }
        }
    }

    private fun view(shown: Boolean) = GridView(
        GridState(
            Place.All, null, emptyList(), null, 0uL, 0uL, GridStatus.Loading, null, null, emptyList(),
            false, false, false, false, 0uL, true, false, null, null, false,
        ),
        GridPage.Blank,
        shown,
    )

    @Test
    fun the_grid_of_the_place_shown_decides_the_banner_for_every_place() {
        // A grid that has shown something: the banner; one that has not, or none yet: Can't reach.
        assertEquals(FramePage.Banner, pageForGrid(retrying, view(true), false, address, false))
        assertEquals(FramePage.CantReach("100.101.12.7", 4673), pageForGrid(retrying, view(false), false, address, false))
        assertEquals(FramePage.CantReach("100.101.12.7", 4673), pageForGrid(retrying, null, false, address, false))
        // Two places at once, as during a page move: each has its own page.
        assertEquals(FramePage.LocalNetwork(dismissible = false), pageForGrid(heldBack, view(false), true, address, false))
        assertEquals(FramePage.LocalNetwork(dismissible = true), pageForGrid(heldBack, view(true), true, address, false))
        assertEquals(FramePage.LocalNetworkBanner, pageForGrid(heldBack, view(true), true, address, true))
    }

    @Test
    fun the_app_opens_at_the_place_last_shown_and_its_position() {
        fun shown(place: Place, position: ULong = 7uL) = startPlace(LastShown(place, position))
        assertEquals(StartPlace(PlaceTab.All, Place.All, 0), startPlace(null))
        assertEquals(StartPlace(PlaceTab.All, Place.All, 7), shown(Place.All))
        assertEquals(StartPlace(PlaceTab.Inbox, Place.Inbox, 7), shown(Place.Inbox))
        assertEquals(StartPlace(PlaceTab.Collections, Place.Collections, 7), shown(Place.Collections))
        assertEquals(StartPlace(PlaceTab.Tags, Place.Tags, 7), shown(Place.Tags))
        // A place inside a tab opens at its position; the Trash opens All at its top.
        assertEquals(StartPlace(PlaceTab.Collections, Place.Collection(3), 7), shown(Place.Collection(3)))
        assertEquals(StartPlace(PlaceTab.Tags, Place.Tag(3), 7), shown(Place.Tag(3)))
        assertEquals(StartPlace(PlaceTab.All, Place.All, 0), shown(Place.Trash))
        assertEquals(StartPlace(PlaceTab.All, Place.All, Int.MAX_VALUE), shown(Place.All, ULong.MAX_VALUE))
    }

    @Test
    fun a_tab_shows_its_places_top_level() {
        assertEquals(Place.All, placeOf(PlaceTab.All))
        assertEquals(Place.Inbox, placeOf(PlaceTab.Inbox))
        assertEquals(Place.Collections, placeOf(PlaceTab.Collections))
        assertEquals(Place.Tags, placeOf(PlaceTab.Tags))
    }

    @Test
    fun the_badge_is_the_count_up_to_999_then_the_many_text() {
        assertNull(inboxBadge(null, "999+"))
        assertNull(inboxBadge(0uL, "999+"))
        assertEquals("1", inboxBadge(1uL, "999+"))
        assertEquals("999", inboxBadge(999uL, "999+"))
        assertEquals("999+", inboxBadge(1000uL, "999+"))
        assertEquals("999+", inboxBadge(ULong.MAX_VALUE, "999+"))
    }

    @Test
    fun an_unknown_or_unread_role_has_the_line_without_one() {
        assertEquals(RoleLine.Admin, roleLine(LibraryRole.ADMIN))
        assertEquals(RoleLine.Editor, roleLine(LibraryRole.EDITOR))
        assertEquals(RoleLine.Viewer, roleLine(LibraryRole.VIEWER))
        assertEquals(RoleLine.Unknown, roleLine(LibraryRole.OTHER))
        assertEquals(RoleLine.Unknown, roleLine(null))
    }

    private fun entry(id: String, role: LibraryRole? = null) =
        LibraryEntry(id, id, id, listOf(id), "ann", "Phone", false, role, false)

    @Test
    fun the_role_is_the_shells_when_read_else_the_entrys() {
        assertEquals(LibraryRole.ADMIN, shownRole(LibraryRole.ADMIN, entry("a", LibraryRole.VIEWER)))
        assertEquals(LibraryRole.VIEWER, shownRole(null, entry("a", LibraryRole.VIEWER)))
        assertNull(shownRole(null, entry("a")))
        assertNull(shownRole(null, null))
    }

    @Test
    fun the_avatar_holds_the_first_whole_letter_upper_cased() {
        assertEquals("A", avatarLetter("ann"))
        assertEquals("É", avatarLetter("émile"))
        assertEquals("?", avatarLetter(""))
        // A letter with a combining accent is one grapheme, an emoji with a joiner too.
        assertEquals("É", avatarLetter("émile"))
        assertEquals("👩‍💻", avatarLetter("👩‍💻 x"))
    }

    @Test
    fun the_list_shows_the_host_alone_at_hoards_port_else_with_it() {
        assertEquals("100.101.12.7", addressShown("http://100.101.12.7:4673"))
        assertEquals("100.101.12.7:8080", addressShown("http://100.101.12.7:8080"))
        // No port: the scheme's, which is not Hoard's.
        assertEquals("lounge.example:443", addressShown("https://lounge.example"))
    }

    @Test
    fun after_a_forget_the_next_library_is_shown_else_the_one_before_else_none() {
        val list = listOf(entry("a"), entry("b"), entry("c"))
        assertEquals("b", shownAfterForget(list, "a"))
        assertEquals("c", shownAfterForget(list, "b"))
        assertEquals("b", shownAfterForget(list, "c"))
        assertEquals("a", shownAfterForget(listOf(entry("a"), entry("b")), "b"))
        assertNull(shownAfterForget(listOf(entry("a")), "a"))
        assertNull(shownAfterForget(list, "z"))
    }

    @Test
    fun an_ipv6_host_keeps_its_brackets_and_a_port_other_than_hoards_is_shown() {
        assertEquals("[fd00::1]", addressShown("http://[fd00::1]:4673"))
        assertEquals("[fd00::1]:8080", addressShown("http://[fd00::1]:8080"))
    }

    @Test
    fun the_letter_is_upper_cased_in_the_default_locale() {
        val before = java.util.Locale.getDefault()
        try {
            java.util.Locale.setDefault(java.util.Locale.forLanguageTag("tr"))
            assertEquals("\u0130", avatarLetter("ill"))
            java.util.Locale.setDefault(java.util.Locale.ENGLISH)
            assertEquals("I", avatarLetter("ill"))
        } finally {
            java.util.Locale.setDefault(before)
        }
    }

    // 2.625 px per dp: a 2400x1080 window is 411 dp high, a 914 dp one 2400 px.
    private fun place(windowHeight: Int) = cardPlace(
        anchorLeft = 2000, anchorRight = 2200, anchorBottom = 300, windowWidth = 2400,
        windowHeight = windowHeight, cardWidth = 945, gap = 10, bottomInset = 60, ltr = true,
    )

    @Test
    fun the_card_sits_under_the_anchor_with_its_end_at_the_anchors_end() {
        assertEquals(CardPlace(x = 1255, y = 310, maxHeight = 1080 - 60 - 310), place(1080))
    }

    @Test
    fun in_a_short_window_the_card_is_held_to_the_room_under_the_anchor_and_never_moves_up() {
        val short = place(1080)
        assertEquals(310, short.y)
        assertEquals(710, short.maxHeight)
        val tall = place(2400)
        assertEquals(310, tall.y)
        assertEquals(2030, tall.maxHeight)
    }

    @Test
    fun the_card_stays_in_the_window_sideways_and_has_no_negative_height() {
        val edge = cardPlace(0, 100, 300, 2400, 350, 945, 10, 60, ltr = true)
        assertEquals(0, edge.x)
        assertEquals(0, edge.maxHeight)
        assertEquals(0, cardPlace(0, 100, 300, 2400, 1000, 945, 10, 60, ltr = false).x)
    }

    @Test
    fun activity_asks_for_a_retry_only_while_a_banner_is_the_page() {
        assertEquals(true, retryOnActivity(FramePage.Banner))
        assertEquals(true, retryOnActivity(FramePage.LocalNetworkBanner))
        // The pages have buttons of their own.
        val pages = listOf(
            FramePage.None, FramePage.CantReach("100.101.12.7", 4673), FramePage.LocalNetwork(dismissible = true),
            FramePage.LocalNetwork(dismissible = false), FramePage.NoLongerPaired, FramePage.CouldntOpen,
        )
        for (p in pages) assertEquals("$p", false, retryOnActivity(p))
    }

    @Test
    fun a_place_over_a_viewer_has_a_banner_and_never_the_page() {
        assertEquals(FramePage.Banner, pageOverViewer(retrying, onLocalNetwork = true))
        assertEquals(FramePage.Banner, pageOverViewer(heldBack, onLocalNetwork = false))
        assertEquals(FramePage.LocalNetworkBanner, pageOverViewer(heldBack, onLocalNetwork = true))
        for (c in listOf(ShellConnection.NoLibrary, ShellConnection.Connecting, ShellConnection.Connected, revoked, refused)) {
            assertEquals("$c", FramePage.None, pageOverViewer(c, onLocalNetwork = true))
        }
    }
}
