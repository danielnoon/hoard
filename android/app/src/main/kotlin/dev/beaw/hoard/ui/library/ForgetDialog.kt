package dev.beaw.hoard.ui.library

import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import dev.beaw.hoard.R
import dev.beaw.hoard.ui.Notice
import dev.beaw.hoard.ui.text

/** "Forget <library>?", for the frame and for Settings. */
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

/**
 * Acts on how the last forgetting went, in the composition that is showing when it ends:
 * a snackbar on [snackbar] for a library that could not be told, unless none is left,
 * when [onNoLibrary] gets that [Notice] to leave with. The report is consumed once acted
 * on, a snackbar's only after it has gone, so a turn shows it again.
 */
@Composable
fun ForgetEffect(forgetter: Forgetter, snackbar: SnackbarHostState, onNoLibrary: (Notice?) -> Unit) {
    val context = LocalContext.current
    val forgot = forgetter.forgot
    LaunchedEffect(forgot) {
        if (forgot == null) return@LaunchedEffect
        when (val action = forgetAction(forgot)) {
            ForgetAction.Nothing -> forgetter.consume(forgot)
            is ForgetAction.Say -> {
                snackbar.showSnackbar(action.notice.text(context))
                forgetter.consume(forgot)
            }
            // Consumed first: this screen is about to be left, and its effect with it.
            is ForgetAction.Leave -> {
                forgetter.consume(forgot)
                onNoLibrary(action.notice)
            }
        }
    }
}
