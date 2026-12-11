// About Hoard's rules, with no Android types so host tests run them
// (docs/design/android.md, "The app's structure"; docs/design/android-screens.md, "About Hoard").
package dev.beaw.hoard.ui.about

import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.LibrariesState
import dev.beaw.hoard.core.ShellState
import dev.beaw.hoard.flows.libraries
import dev.beaw.hoard.flows.states
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine

/** The project's page. */
const val WEBSITE_URL = "https://github.com/danielnoon/hoard"

/** The project's issue tracker, at a new issue. */
const val NEW_ISSUE_URL = "https://github.com/danielnoon/hoard/issues/new"

/**
 * The text Copy details puts on the clipboard, for a bug report: the app's version, the
 * library's, the phone's model and its Android version. Not translated.
 */
fun copyDetails(
    appVersion: String,
    serverVersion: String?,
    manufacturer: String,
    model: String,
    release: String,
    sdk: Int,
): String = listOf(
    "Hoard $appVersion",
    if (serverVersion != null) "Hoard server $serverVersion" else "Hoard server: not known",
    "$manufacturer $model",
    "Android $release (API $sdk)",
).joinToString("\n")

/** The library About shows a row for: its [name], and the [serverVersion] once read. */
data class AboutLibrary(val name: String, val serverVersion: String?)

/** The library shown, or `null` with none. */
fun aboutLibrary(libraries: LibrariesState, shell: ShellState): AboutLibrary? {
    val entry = libraries.libraries.firstOrNull { it.id == shell.library } ?: return null
    return AboutLibrary(shell.name.ifEmpty { entry.name }, shell.serverVersion)
}

/** About's state over the core. */
class AboutLogic(private val core: HoardCore) {
    private val shell = core.shell()

    fun initial() = aboutLibrary(core.state(), shell.state())

    fun states(): Flow<AboutLibrary?> =
        combine(shell.states(), core.libraries()) { s, l -> aboutLibrary(l, s) }
}
