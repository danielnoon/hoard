// Settings' rules, with no Android types so host tests run them
// (docs/design/android.md, "The app's structure"; docs/design/android-screens.md, "Settings").
package dev.beaw.hoard.ui.settings

import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.LibrariesState
import dev.beaw.hoard.core.LibraryException
import dev.beaw.hoard.core.ShellState
import dev.beaw.hoard.flows.libraries
import dev.beaw.hoard.flows.states
import dev.beaw.hoard.ui.library.RoleLine
import dev.beaw.hoard.ui.library.addressShown
import dev.beaw.hoard.ui.library.roleLine
import dev.beaw.hoard.ui.library.shownRole
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine

/** What Settings shows of one paired library. */
data class SettingsGroup(
    /** The library's id, which names it in every command. */
    val id: String,
    val library: String,
    /** As the account list shows it. */
    val address: String,
    val userName: String,
    val deviceName: String,
    val role: RoleLine,
    /** The library holds no token for this device: it is to be paired again. */
    val needsPairing: Boolean,
)

/**
 * One group for each paired library: the one shown first, then the others in the list's
 * order. The shown library's role is the one the shell read, the others' the one their
 * entry kept.
 */
fun settingsGroups(libraries: LibrariesState, shell: ShellState): List<SettingsGroup> {
    val shown = libraries.libraries.filter { it.id == shell.library }
    val others = libraries.libraries.filter { it.id != shell.library }
    return (shown + others).map { entry ->
        SettingsGroup(
            id = entry.id,
            library = entry.name,
            address = addressShown(entry.address),
            userName = entry.userName,
            deviceName = entry.deviceName,
            role = roleLine(if (entry.id == shell.library) shownRole(shell.role, entry) else entry.role),
            needsPairing = entry.needsPairing,
        )
    }
}

/** Whether the rename dialog's Save is available: the name, trimmed, is not empty and is not [current]. */
fun canSave(field: String, current: String): Boolean = field.trim().let { it.isNotEmpty() && it != current }

/** How renaming this device went. */
enum class RenameResult {
    Saved,

    /** The library refused the name. */
    Refused,

    /** The library did not answer, or failed otherwise. */
    NoAnswer,
}

/** Settings' state and commands over the core. [log] gets a failure that is not a refusal. */
class SettingsLogic(private val core: HoardCore, private val log: (String) -> Unit = {}) {
    private val shell = core.shell()

    /** The groups as they are now, for the first frame. */
    fun initial() = settingsGroups(core.state(), shell.state())

    /** The groups now, then after each change. */
    fun states(): Flow<List<SettingsGroup>> =
        combine(shell.states(), core.libraries()) { s, l -> settingsGroups(l, s) }

    /** Renames this device in library [id] to [name], trimmed. */
    suspend fun rename(id: String, name: String): RenameResult = try {
        core.renameThisDevice(id, name.trim())
        RenameResult.Saved
    } catch (e: CancellationException) {
        throw e
    } catch (e: LibraryException.NameRefused) {
        RenameResult.Refused
    } catch (e: Exception) {
        // NoAnswer is the usual; the rest are said the same, and logged.
        if (e !is LibraryException.NoAnswer) log("renaming this device failed: $e")
        RenameResult.NoAnswer
    }
}
