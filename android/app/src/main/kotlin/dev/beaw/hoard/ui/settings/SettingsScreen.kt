package dev.beaw.hoard.ui.settings

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import dev.beaw.hoard.R
import dev.beaw.hoard.ui.Notice
import dev.beaw.hoard.ui.SettingsColumn
import dev.beaw.hoard.ui.library.ForgetDialog
import dev.beaw.hoard.ui.library.ForgetEffect
import dev.beaw.hoard.ui.library.Forgetter
import dev.beaw.hoard.ui.library.RoleLine
import dev.beaw.hoard.ui.pairing.PairingTopBar

/**
 * Settings: a group for each paired library (docs/design/android-screens.md, "Settings").
 * [onNoLibrary] is called, with what is to be told, when the last library was forgotten.
 */
@Composable
fun SettingsScreen(
    model: SettingsViewModel,
    forgetter: Forgetter,
    onBack: () -> Unit,
    onPairAgain: () -> Unit,
    onNoLibrary: (Notice?) -> Unit,
) {
    val snackbar = remember { SnackbarHostState() }
    // The library whose forgetting is asked about.
    var confirming by rememberSaveable { mutableStateOf<String?>(null) }

    Scaffold(
        topBar = { PairingTopBar(stringResource(R.string.settings), onBack) },
        snackbarHost = { SnackbarHost(snackbar) },
    ) { padding ->
        SettingsColumn(Modifier.padding(padding)) {
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                for (group in model.groups) {
                    Group(
                        group,
                        forgetEnabled = !forgetter.forgetting,
                        onRename = { model.renaming.open(group) },
                        onPairAgain = onPairAgain,
                        onForget = { confirming = group.id },
                    )
                }
            }
        }
    }

    model.renaming.dialog?.let { dialog ->
        val renaming = model.renaming
        RenameDialog(dialog, onEdit = renaming::edit, onSave = renaming::save, onDismiss = renaming::dismiss)
    }

    val asked = model.groups.firstOrNull { it.id == confirming }
    if (asked != null && !forgetter.forgetting) {
        ForgetDialog(
            library = asked.library,
            onDismiss = { confirming = null },
            onConfirm = {
                confirming = null
                forgetter.forget(asked.id, asked.library)
            },
        )
    }

    ForgetEffect(forgetter, snackbar, onNoLibrary)
}

/** One library's heading and its three rows: the name row is Pair again for a library that needs it. */
@Composable
private fun Group(
    group: SettingsGroup,
    forgetEnabled: Boolean,
    onRename: () -> Unit,
    onPairAgain: () -> Unit,
    onForget: () -> Unit,
) {
    val error = MaterialTheme.colorScheme.error
    val role = when (group.role) {
        RoleLine.Admin -> stringResource(R.string.you_are_admin, group.userName)
        RoleLine.Editor -> stringResource(R.string.you_are_editor, group.userName)
        RoleLine.Viewer -> stringResource(R.string.you_are_viewer, group.userName)
        RoleLine.Unknown -> stringResource(R.string.you_are, group.userName)
    }
    Text(
        group.library,
        Modifier.padding(start = 16.dp, end = 16.dp, top = 24.dp, bottom = 4.dp),
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    // Not a button: it is read, not pressed.
    ListItem(
        supportingContent = { Text(role) },
        leadingContent = { Icon(painterResource(R.drawable.dns), null) },
    ) { Text(group.address) }
    if (group.needsPairing) {
        // Without its token this device cannot be named there: pair again instead.
        ListItem(
            modifier = Modifier.clickable(onClick = onPairAgain),
            supportingContent = { Text(stringResource(R.string.no_longer_paired_title)) },
            leadingContent = { Icon(painterResource(R.drawable.qr_code_scanner), null) },
        ) { Text(stringResource(R.string.pair_again)) }
    } else {
        ListItem(
            modifier = Modifier.clickable(onClick = onRename),
            supportingContent = { Text(group.deviceName) },
            leadingContent = { Icon(painterResource(R.drawable.devices), null) },
        ) { Text(stringResource(R.string.this_devices_name)) }
    }
    ListItem(
        modifier = Modifier.clickable(enabled = forgetEnabled, onClick = onForget),
        leadingContent = { Icon(painterResource(R.drawable.close), null, tint = error) },
    ) { Text(stringResource(R.string.forget_this_library), color = error) }
}

/** "This device's name": the field, and Save, which is unavailable until the name is new. */
@Composable
private fun RenameDialog(dialog: RenameDialogState, onEdit: (String) -> Unit, onSave: () -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.this_devices_name)) },
        text = {
            OutlinedTextField(
                value = dialog.text,
                onValueChange = onEdit,
                label = { Text(stringResource(R.string.name_field)) },
                supportingText = {
                    Text(
                        when (dialog.error) {
                            RenameError.NoAnswer -> stringResource(R.string.rename_no_answer, dialog.library)
                            RenameError.Refused -> stringResource(R.string.rename_refused, dialog.library)
                            null -> stringResource(R.string.name_supporting, dialog.library)
                        },
                    )
                },
                isError = dialog.error != null,
                readOnly = dialog.saving,
                singleLine = true,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { onSave() }),
            )
        },
        dismissButton = {
            TextButton(onClick = onDismiss, enabled = !dialog.saving) { Text(stringResource(R.string.cancel)) }
        },
        confirmButton = {
            TextButton(onClick = onSave, enabled = dialog.saveAvailable) {
                if (dialog.saving) {
                    CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                } else {
                    Text(stringResource(R.string.save))
                }
            }
        },
    )
}
