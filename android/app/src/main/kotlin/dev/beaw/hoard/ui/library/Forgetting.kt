package dev.beaw.hoard.ui.library

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.LibraryException
import dev.beaw.hoard.ui.Notice
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import kotlinx.coroutines.launch

/** How forgetting a library went. */
enum class ForgetResult {
    /** Forgotten here and the library told. */
    Done,

    /** Forgotten here; the library could not be told. */
    NotTold,

    /** Nothing was forgotten. */
    Failed,
}

data class ForgetOutcome(val result: ForgetResult, val librariesLeft: Boolean)

/** How forgetting [library] went, for the screen to act on once. */
data class ForgetReport(val library: String, val outcome: ForgetOutcome)

/** What the person is told about [this] when the screen that forgot is not the one that stays, else `null`. */
fun ForgetReport.notice(): Notice? = when (outcome.result) {
    ForgetResult.Done -> null
    ForgetResult.NotTold -> Notice.ForgetNotTold(library)
    ForgetResult.Failed -> Notice.ForgetFailed(library)
}

/** What a screen does when a forgetting ends. */
sealed interface ForgetAction {
    /** Nothing to say. */
    data object Nothing : ForgetAction

    /** Say [notice] where the screen stays. */
    data class Say(val notice: Notice) : ForgetAction

    /** No library is left: leave for the first pairing screen, telling [notice] there. */
    data class Leave(val notice: Notice?) : ForgetAction
}

fun forgetAction(report: ForgetReport): ForgetAction {
    val notice = report.notice()
    return when {
        !report.outcome.librariesLeft -> ForgetAction.Leave(notice)
        notice != null -> ForgetAction.Say(notice)
        else -> ForgetAction.Nothing
    }
}

/**
 * Forgetting a library, which the frame and Settings share, with no Android types
 * (docs/design/android.md, "Screen state"). [log] gets what went wrong.
 */
class ForgetLogic(private val core: HoardCore, private val log: (String) -> Unit = {}) {
    private fun switch(id: String) {
        try {
            core.switch(id)
        } catch (e: LibraryException) {
            log("switching to a library failed: $e")
        }
    }

    /**
     * Forgets [id], telling its library. When the one shown is forgotten and another
     * remains, the one after it in the list as it was is shown first, so the first of the
     * list does not flash; if the forgetting fails, the library is shown again.
     */
    suspend fun forget(id: String): ForgetOutcome {
        val before = core.state()
        val shownFirst = before.active == id && before.libraries.size > 1
        if (shownFirst) shownAfterForget(before.libraries, id)?.let(::switch)
        val told = try {
            core.forget(id)
        } catch (e: Exception) {
            // Also when cancelled: the library that was shown is shown again.
            withContext(NonCancellable) {
                if (shownFirst && core.state().libraries.any { it.id == id }) switch(id)
            }
            if (e is CancellationException) throw e
            log("forgetting a library failed: $e")
            return ForgetOutcome(ForgetResult.Failed, core.state().libraries.isNotEmpty())
        }
        return ForgetOutcome(if (told) ForgetResult.Done else ForgetResult.NotTold, core.state().libraries.isNotEmpty())
    }
}

/**
 * The app's one forgetting: one at a time across the frame and Settings, its work
 * finishing whichever screen is left, and its end kept for the screen that is showing to
 * act on once, after a turn too. [scope] is the activity's `ViewModel`'s.
 */
class Forgetter(private val logic: ForgetLogic, private val scope: CoroutineScope) {
    /** A forgetting is in flight: another is not started. */
    var forgetting by mutableStateOf(false)
        private set

    /** The last forgetting's end, for the screen to act on and then [consume]. */
    var forgot by mutableStateOf<ForgetReport?>(null)
        private set

    /** Forgets [id], named [library] in what it tells. A second is ignored while one is in flight. */
    fun forget(id: String, library: String) {
        if (forgetting) return
        forgetting = true
        scope.launch {
            try {
                forgot = ForgetReport(library, logic.forget(id))
            } finally {
                forgetting = false
            }
        }
    }

    /** [report] was acted on; a later report is not touched. */
    fun consume(report: ForgetReport) {
        if (forgot == report) forgot = null
    }
}

/** Holds the app's [Forgetter] for as long as the activity lives. */
class ForgetViewModel(logic: ForgetLogic) : ViewModel() {
    val forgetter = Forgetter(logic, viewModelScope)
}
