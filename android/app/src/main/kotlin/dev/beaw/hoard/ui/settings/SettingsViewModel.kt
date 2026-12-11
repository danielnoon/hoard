package dev.beaw.hoard.ui.settings

import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.ui.library.ForgetLogic
import dev.beaw.hoard.ui.library.Forgetter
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

/** Settings' groups, the rename dialog and forgetting, kept across rotation. */
class SettingsViewModel(private val logic: SettingsLogic, forgetLogic: ForgetLogic) : ViewModel() {
    var groups by mutableStateOf(logic.initial())
        private set

    /** The rename dialog, while it is open. */
    var rename by mutableStateOf<RenameDialogState?>(null)
        private set

    val forgetter = Forgetter(forgetLogic, viewModelScope)

    init {
        logic.states().onEach { groups = it }.launchIn(viewModelScope)
    }

    fun openRename(group: SettingsGroup) {
        rename = RenameDialogState(group.id, group.library, group.deviceName, group.deviceName)
    }

    /** The field was edited; what was wrong with the old text is no longer said. */
    fun edit(text: String) {
        rename = rename?.let { if (it.saving) it else it.copy(text = text, error = null) }
    }

    /** The dialog is given up; not while it is saving. */
    fun dismissRename() {
        if (rename?.saving == false) rename = null
    }

    fun save() {
        val dialog = rename?.takeIf { it.saveAvailable } ?: return
        rename = dialog.copy(saving = true, error = null)
        viewModelScope.launch {
            rename = when (logic.rename(dialog.id, dialog.text)) {
                RenameResult.Saved -> null
                RenameResult.Refused -> dialog.copy(error = RenameError.Refused)
                RenameResult.NoAnswer -> dialog.copy(error = RenameError.NoAnswer)
            }
        }
    }
}
