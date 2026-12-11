package dev.beaw.hoard.ui.library

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupProperties
import dev.beaw.hoard.R

/** The account list's content, for both of its forms. */
@Composable
private fun AccountContent(
    state: FrameState,
    onLibrary: (String) -> Unit,
    onPairAnother: () -> Unit,
) {
    val entry = state.entry
    val device = entry?.deviceName.orEmpty()
    val role = when (roleLine(shownRole(state.shell.role, entry))) {
        RoleLine.Admin -> stringResource(R.string.role_admin_on, device)
        RoleLine.Editor -> stringResource(R.string.role_editor_on, device)
        RoleLine.Viewer -> stringResource(R.string.role_viewer_on, device)
        RoleLine.Unknown -> stringResource(R.string.role_unknown_on, device)
    }
    Column(Modifier.verticalScroll(rememberScrollState())) {
        ListItem(
            supportingContent = { Text(role) },
            leadingContent = { Avatar(state.shell.userName, 40.dp) },
        ) { Text(state.shell.userName) }
        Text(
            stringResource(R.string.libraries_heading),
            Modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 4.dp),
            style = MaterialTheme.typography.titleSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        for (library in state.libraries.libraries) {
            ListItem(
                modifier = Modifier.clickable { onLibrary(library.id) },
                supportingContent = { Text(addressShown(library.address)) },
                leadingContent = { Icon(painterResource(R.drawable.dns), null) },
                trailingContent = {
                    if (library.id == state.shell.library) Icon(painterResource(R.drawable.check), null)
                },
            ) { Text(library.name) }
        }
        ListItem(
            modifier = Modifier.clickable(onClick = onPairAnother),
            leadingContent = { Icon(painterResource(R.drawable.qr_code_scanner), null) },
        ) { Text(stringResource(R.string.pair_with_another_library)) }
    }
}

/**
 * The account list: a sheet from the bottom under 600 dp, from 600 dp a card under the
 * avatar, to be placed in a box with the avatar. Closed by back and a tap outside; a
 * library's tap closes it and, unless it is the one shown, switches.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AccountList(
    wide: Boolean,
    state: FrameState,
    anchorHeightPx: Int,
    onSwitch: (String) -> Unit,
    onPairAnother: () -> Unit,
    onClose: () -> Unit,
) {
    val choose = { id: String ->
        onClose()
        if (id != state.shell.library) onSwitch(id)
    }
    if (wide) {
        Popup(
            alignment = Alignment.TopEnd,
            offset = IntOffset(0, anchorHeightPx),
            onDismissRequest = onClose,
            properties = PopupProperties(focusable = true),
        ) {
            Surface(
                Modifier.width(360.dp),
                shape = MaterialTheme.shapes.large,
                color = MaterialTheme.colorScheme.surfaceContainer,
                tonalElevation = 3.dp,
                shadowElevation = 3.dp,
            ) {
                AccountContent(state, choose, onPairAnother)
            }
        }
    } else {
        ModalBottomSheet(onDismissRequest = onClose) {
            Column(Modifier.fillMaxWidth().navigationBarsPadding()) {
                AccountContent(state, choose, onPairAnother)
            }
        }
    }
}
