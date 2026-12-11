package dev.beaw.hoard.ui.library

import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import dev.beaw.hoard.R
import dev.beaw.hoard.ui.Notice
import dev.beaw.hoard.ui.text
import kotlinx.coroutines.launch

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
 * Acts, once, on how the last forgetting went, in the composition that is there when it
 * ends, after a turn too: a snackbar on [snackbar] for a library that could not be told,
 * unless none is left, when [onNoLibrary] gets that [Notice] to leave with.
 */
@Composable
fun ForgetEffect(forgetter: Forgetter, snackbar: SnackbarHostState, onNoLibrary: (Notice?) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val forgot = forgetter.forgot
    LaunchedEffect(forgot) {
        if (forgot == null) return@LaunchedEffect
        forgetter.consume()
        val notice = forgot.notice()
        if (!forgot.outcome.librariesLeft) {
            onNoLibrary(notice)
        } else {
            // Not in this effect: consuming the report restarts it, which would end the snackbar.
            notice?.let { scope.launch { snackbar.showSnackbar(it.text(context)) } }
        }
    }
}
