package dev.beaw.hoard.ui.about

import dev.beaw.hoard.core.Abilities
import dev.beaw.hoard.core.LibrariesState
import dev.beaw.hoard.core.LibraryEntry
import dev.beaw.hoard.core.ShellConnection
import dev.beaw.hoard.core.ShellState
import dev.beaw.hoard.core.TrashEmptying
import org.junit.Assert.assertEquals
import org.junit.Test

/** About Hoard's rules (docs/design/android-screens.md, "About Hoard"). */
class AboutTest {
    @Test
    fun the_copied_details_are_the_versions_the_model_and_android() {
        assertEquals(
            "Hoard 0.2.0\nHoard server 0.2.1\nGoogle Pixel 11 Pro\nAndroid 17 (API 37)",
            copyDetails("0.2.0", "0.2.1", "Google", "Pixel 11 Pro", "17", 37),
        )
    }

    @Test
    fun a_server_version_not_known_is_said_so() {
        assertEquals(
            "Hoard 0.2.0\nHoard server: not known\nsamsung SM-F946B\nAndroid 14 (API 34)",
            copyDetails("0.2.0", null, "samsung", "SM-F946B", "14", 34),
        )
    }

    private fun shell(library: String?, name: String, version: String?) = ShellState(
        library = library, name = name, userName = "ann", serverVersion = version, role = null,
        abilities = Abilities(add = false, makeCollection = false, seeTrash = false, administer = false, edit = false, makeTags = false, triage = false, deleteForGood = false, manageTags = false, arrangeCollections = false),
        sensitiveGranted = false, showsSensitive = false,
        inboxCount = null, collections = null, connection = ShellConnection.Connecting, emptying = TrashEmptying.No,
    )

    private val entry = LibraryEntry(
        id = "a", name = "Kept name", address = "http://a:4673", addresses = listOf("http://a:4673"),
        userName = "ann", deviceName = "Phone", bundled = false, role = null, needsPairing = false,
    )

    @Test
    fun the_library_row_names_the_shown_library_and_waits_for_its_version() {
        val libraries = LibrariesState(listOf(entry), "a")
        assertEquals(AboutLibrary("Server's name", "9"), aboutLibrary(libraries, shell("a", "Server's name", "9")))
        // The server's name is the entry's until it is read; the version is not known yet.
        assertEquals(AboutLibrary("Kept name", null), aboutLibrary(libraries, shell("a", "", null)))
        assertEquals(null, aboutLibrary(LibrariesState(emptyList(), null), shell(null, "", null)))
    }
}
