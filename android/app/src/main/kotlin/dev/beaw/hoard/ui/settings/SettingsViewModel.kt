package dev.beaw.hoard.ui.settings

import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.beaw.hoard.core.HoardCore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.launch

private const val TAG = "Settings"

fun settingsOver(core: HoardCore) = SettingsLogic(core) { Log.w(TAG, it) }

/** Why a rename was not saved, said under the dialog's field. */
enum class RenameError { NoAnswer, Refused }

/** The dialog that renames this device in [library], open. */
data class RenameDialogState(
    val id: String,
    val library: String,
    /** The name now. */
    val current: String,
    /** What the field holds. */
    val text: String,
    /** The rename is being saved. */
    val saving: Boolean = false,
    val error: RenameError? = null,
) {
    val saveAvailable get() = !saving && canSave(text, current)
}

/**
 * The rename dialog's state and commands. [scope] is the screen's `ViewModel`'s, so a turn
 * keeps the dialog, its text and its error.
 */
class Renaming(private val logic: SettingsLogic, private val scope: CoroutineScope) {
    /** The dialog, while it is open. */
    var dialog by mutableStateOf<RenameDialogState?>(null)
        private set

    fun open(group: SettingsGroup) {
        dialog = RenameDialogState(group.id, group.library, group.deviceName, group.deviceName)
    }

    /** The field was edited; what was wrong with the old text is no longer said. Not while saving. */
    fun edit(text: String) {
        dialog = dialog?.let { if (it.saving) it else it.copy(text = text, error = null) }
    }

    /** The dialog is given up; not while it is saving. */
    fun dismiss() {
        if (dialog?.saving == false) dialog = null
    }

    fun save() {
        val open = dialog?.takeIf { it.saveAvailable } ?: return
        dialog = open.copy(saving = true, error = null)
        scope.launch {
            dialog = when (logic.rename(open.id, open.text)) {
                RenameResult.Saved -> null
                RenameResult.Refused -> open.copy(error = RenameError.Refused)
                RenameResult.NoAnswer -> open.copy(error = RenameError.NoAnswer)
            }
        }
    }
}

/** Settings' groups and the rename dialog, kept across rotation. */
class SettingsViewModel(logic: SettingsLogic) : ViewModel() {
    var groups by mutableStateOf(logic.initial())
        private set

    val renaming = Renaming(logic, viewModelScope)

    init {
        logic.states().onEach { groups = it }.launchIn(viewModelScope)
    }
}
