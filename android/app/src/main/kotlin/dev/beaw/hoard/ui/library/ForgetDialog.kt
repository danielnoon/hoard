package dev.beaw.hoard.ui.library

import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import dev.beaw.hoard.R

/** "Forget <library>?", for the frame and, in the next slice, for Settings. */
@Composable
fun ForgetDialog(library: String, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.forget_title, library)) },
        text = { Text(stringResource(R.string.forget_body)) },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
        confirmButton = {
            TextButton(onClick = onConfirm) {
                Text(stringResource(R.string.forget), color = MaterialTheme.colorScheme.error)
            }
        },
    )
}
