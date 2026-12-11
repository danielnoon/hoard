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

private val ITEM = Regex("""^\s*(\d+\.|\([a-z0-9]+\))\s""")

private fun indent(line: String) = line.length - line.trimStart().length

/**
 * A licence file's text with the hard line breaks of its source joined, so it wraps at the
 * screen's width: inside a paragraph (a blank line ends one) a line joins the one before
 * it unless it starts a numbered or lettered item, or is level with a short indented line
 * (a heading), or is out-dented. Indentation is kept where a line starts its own.
 */
fun reflowLicence(text: String): String =
    text.trimStart('\n', '\r').trimEnd().split(Regex("\n\\s*\n")).joinToString("\n\n") { paragraph ->
        val lines = mutableListOf<String>()
        for (line in paragraph.lines()) {
            val previous = lines.lastOrNull()
            val joins = previous != null && !ITEM.containsMatchIn(line) && indent(line).let { here ->
                val before = indent(previous)
                here > before || (here == before && previous.trim().length >= 50)
            }
            if (joins) lines[lines.lastIndex] = previous.trimEnd() + " " + line.trim() else lines.add(line.trimEnd())
        }
        lines.joinToString("\n")
    }
