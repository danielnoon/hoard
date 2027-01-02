package dev.beaw.hoard.ui.settings

import dev.beaw.hoard.core.Abilities
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.LibrariesState
import dev.beaw.hoard.core.LibraryEntry
import dev.beaw.hoard.core.LibraryRole
import dev.beaw.hoard.core.ShellConnection
import dev.beaw.hoard.core.ShellState
import dev.beaw.hoard.core.TrashEmptying
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.MemorySecrets
import dev.beaw.hoard.testing.libraryId
import dev.beaw.hoard.ui.library.RoleLine
import java.nio.file.Files
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Settings' groups and the rename (docs/design/android-screens.md, "Settings"). */
class SettingsTest {
    private fun entry(id: String, role: LibraryRole? = null, needsPairing: Boolean = false) = LibraryEntry(
        id = "http://$id:4673",
        name = "Library $id",
        address = "http://$id:4673",
        addresses = listOf("http://$id:4673"),
        userName = "Daniel",
        deviceName = "Phone $id",
        bundled = false,
        role = role,
        needsPairing = needsPairing,
    )

    private fun shell(library: String?, role: LibraryRole? = null) = ShellState(
        library = library,
        name = "",
        userName = "Daniel",
        serverVersion = null,
        role = role,
        abilities = Abilities(add = false, makeCollection = false, seeTrash = false, administer = false, edit = false, makeTags = false, triage = false, deleteForGood = false, manageTags = false, arrangeCollections = false),
        sensitiveGranted = false, showsSensitive = false,
        inboxCount = null,
        collections = null,
        connection = ShellConnection.Connecting, emptying = TrashEmptying.No,
    )

    @Test
    fun the_shown_library_comes_first_and_the_others_keep_the_lists_order() {
        val libraries = listOf(entry("a"), entry("b"), entry("c"))
        val groups = settingsGroups(LibrariesState(libraries, "http://b:4673"), shell("http://b:4673"))
        assertEquals(listOf("http://b:4673", "http://a:4673", "http://c:4673"), groups.map { it.id })
        val group = groups.first()
        assertEquals("Library b", group.library)
        assertEquals("b", group.address)
        assertEquals("Daniel", group.userName)
        assertEquals("Phone b", group.deviceName)
    }

    @Test
    fun a_library_that_needs_pairing_says_so_in_its_group() {
        val libraries = listOf(entry("a"), entry("b", needsPairing = true))
        val groups = settingsGroups(LibrariesState(libraries, "http://a:4673"), shell("http://a:4673"))
        assertEquals(listOf(false, true), groups.map { it.needsPairing })
    }

    @Test
    fun without_a_shown_library_the_list_is_as_it_is() {
        val libraries = listOf(entry("a"), entry("b"))
        val groups = settingsGroups(LibrariesState(libraries, null), shell(null))
        assertEquals(listOf("http://a:4673", "http://b:4673"), groups.map { it.id })
    }

    @Test
    fun the_shown_librarys_role_is_the_one_the_shell_read_else_the_kept_one_and_the_others_use_the_kept_one() {
        val libraries = listOf(
            entry("a", LibraryRole.VIEWER),
            entry("b", LibraryRole.EDITOR),
            entry("c", null),
        )
        val state = LibrariesState(libraries, "http://b:4673")
        val read = settingsGroups(state, shell("http://b:4673", LibraryRole.ADMIN)).associate { it.id to it.role }
        assertEquals(RoleLine.Admin, read["http://b:4673"])
        assertEquals(RoleLine.Viewer, read["http://a:4673"])
        assertEquals(RoleLine.Unknown, read["http://c:4673"])
        val kept = settingsGroups(state, shell("http://b:4673")).first()
        assertEquals(RoleLine.Editor, kept.role)
        val other = settingsGroups(LibrariesState(listOf(entry("a", LibraryRole.OTHER)), null), shell(null)).single()
        assertEquals(RoleLine.Unknown, other.role)
    }

    @Test
    fun save_is_unavailable_while_the_field_is_empty_or_unchanged() {
        assertFalse(canSave("", "Phone"))
        assertFalse(canSave("   ", "Phone"))
        assertFalse(canSave("Phone", "Phone"))
        assertFalse(canSave("  Phone ", "Phone"))
        assertTrue(canSave("Tablet", "Phone"))
        assertTrue(canSave(" Tablet ", "Phone"))
    }
}

/** The rename over the real core with canned HTTP, on the host's JVM. */
class RenameTest {
    private val http = CannedHttp()
    private val core = HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-rename-test").toString(), null)
    private val log = CopyOnWriteArrayList<String>()
    private val logic = SettingsLogic(core) { log.add(it) }
    private val id = libraryId("10.0.0.5")

    init {
        runBlocking { core.pair("hoard://pair?to=http%3A%2F%2F10.0.0.5%3A4673&code=${"ab".repeat(16)}", "Phone") }
    }

    @Test
    fun a_rename_is_saved_in_the_library_and_kept_in_the_list() {
        assertEquals(RenameResult.Saved, runBlocking { logic.rename(id, "  Tablet ") })
        assertEquals("Tablet", core.state().libraries.single().deviceName)
        assertTrue(http.paths.contains("/api/me/device"))
    }

    @Test
    fun a_name_the_library_refuses_is_refused_and_nothing_changes() {
        http.refusals["/api/me/device"] = 400 to "invalid_request"
        assertEquals(RenameResult.Refused, runBlocking { logic.rename(id, "Tablet") })
        http.refusals["/api/me/device"] = 409 to "name_taken"
        assertEquals(RenameResult.Refused, runBlocking { logic.rename(id, "Tablet") })
        assertEquals("Phone", core.state().libraries.single().deviceName)
    }

    @Test
    fun a_library_that_does_not_answer_is_no_answer_and_nothing_changes() {
        http.down = true
        assertEquals(RenameResult.NoAnswer, runBlocking { logic.rename(id, "Tablet") })
        assertEquals("Phone", core.state().libraries.single().deviceName)
    }

    @Test
    fun any_other_failure_is_no_answer_too_and_is_logged() {
        http.refusals["/api/me/device"] = 500 to "internal"
        assertEquals(RenameResult.NoAnswer, runBlocking { logic.rename(id, "Tablet") })
        assertEquals(1, log.size)
        assertEquals("Phone", core.state().libraries.single().deviceName)
    }
}

/** The rename dialog's state over the real core with canned HTTP. */
class RenamingTest {
    private val http = CannedHttp()
    private val core = HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-renaming-test").toString(), null)
    private val scope = kotlinx.coroutines.CoroutineScope(kotlinx.coroutines.Dispatchers.Default)
    private val renaming = Renaming(SettingsLogic(core), scope)
    private val id = libraryId("10.0.0.5")

    init {
        runBlocking { core.pair("hoard://pair?to=http%3A%2F%2F10.0.0.5%3A4673&code=${"ab".repeat(16)}", "Phone") }
    }

    @org.junit.After
    fun stop() {
        scope.cancel()
    }

    private fun group() = settingsGroups(core.state(), shellOf(core)).single()

    private fun shellOf(core: HoardCore) = core.shell().state()

    private fun waitUntil(condition: () -> Boolean) {
        val deadline = System.currentTimeMillis() + 20_000
        while (!condition()) {
            check(System.currentTimeMillis() < deadline) { "timed out waiting" }
            Thread.sleep(5)
        }
    }

    @Test
    fun an_error_keeps_the_dialog_and_its_text_open_until_the_next_edit() {
        http.down = true
        renaming.open(group())
        renaming.edit("Tablet")
        renaming.save()
        waitUntil { renaming.dialog?.error != null }
        assertEquals(RenameError.NoAnswer, renaming.dialog!!.error)
        assertEquals("Tablet", renaming.dialog!!.text)
        assertFalse(renaming.dialog!!.saving)
        renaming.edit("Tablet 2")
        assertEquals(null, renaming.dialog!!.error)
        assertEquals("Tablet 2", renaming.dialog!!.text)
    }

    @Test
    fun edits_and_giving_up_are_ignored_while_saving_and_saved_closes_the_dialog() {
        http.holdPath = "/api/me/device"
        renaming.open(group())
        renaming.edit("Tablet")
        renaming.save()
        runBlocking { http.reached.await() }
        assertTrue(renaming.dialog!!.saving)
        renaming.edit("Other")
        renaming.dismiss()
        renaming.save()
        assertEquals("Tablet", renaming.dialog!!.text)
        assertTrue(renaming.dialog!!.saving)
        http.release.complete(Unit)
        waitUntil { renaming.dialog == null }
        assertEquals("Tablet", core.state().libraries.single().deviceName)
        assertEquals(id, core.state().libraries.single().id)
    }

    @Test
    fun a_dialog_not_changed_cannot_be_saved_and_can_be_given_up() {
        renaming.open(group())
        renaming.save()
        assertFalse(renaming.dialog!!.saving)
        renaming.dismiss()
        assertEquals(null, renaming.dialog)
    }
}
