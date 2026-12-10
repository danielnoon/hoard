package dev.beaw.hoard.ui.pairing

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.beaw.hoard.R
import dev.beaw.hoard.core.LibraryEntry
import dev.beaw.hoard.ui.PairingColumn

/**
 * The confirmation ([docs/design/android-screens.md], "The confirmation"): what the
 * code says, whether this device is paired there already, and the device's name.
 */
@Composable
fun ConfirmPairingScreen(
    look: LookedCode,
    alreadyPaired: LibraryEntry?,
    working: Boolean,
    nameRefused: Boolean,
    initialName: String,
    onNameEdited: () -> Unit,
    onPair: (String) -> Unit,
    onBack: () -> Unit,
) {
    var name by rememberSaveable { mutableStateOf(initialName) }
    val address = addressInWords(look.address)
    // Leaving would cancel the pairing, and a code already used would be lost.
    BackHandler(enabled = working) {}
    Scaffold(topBar = { PairingTopBar(stringResource(R.string.confirm_pairing_title), onBack, backEnabled = !working) }) { padding ->
        PairingColumn(Modifier.padding(padding)) {
            Column(Modifier.fillMaxSize().imePadding().padding(horizontal = 16.dp, vertical = 8.dp)) {
                Column(
                    Modifier.weight(1f).verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(16.dp),
                ) {
                    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerHigh)) {
                        val none = ListItemDefaults.colors(containerColor = androidx.compose.ui.graphics.Color.Transparent)
                        ListItem(
                            colors = none,
                            leadingContent = { Icon(painterResource(R.drawable.dns), null) },
                            supportingContent = {
                                Text(stringResource(R.string.library_address, address.host, address.port))
                            },
                        ) { Text(look.libraryName) }
                        ListItem(
                            colors = none,
                            leadingContent = { Icon(painterResource(R.drawable.person), null) },
                            supportingContent = { Text(userLine(look)) },
                        ) { Text(look.userName) }
                    }
                    if (alreadyPaired != null) {
                        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            Icon(painterResource(R.drawable.info), null, Modifier.size(24.dp))
                            Text(
                                stringResource(
                                    R.string.already_paired,
                                    alreadyPaired.name,
                                    alreadyPaired.userName,
                                ),
                                style = MaterialTheme.typography.bodyMedium,
                            )
                        }
                    }
                    OutlinedTextField(
                        value = name,
                        onValueChange = {
                            name = it
                            onNameEdited()
                        },
                        modifier = Modifier.fillMaxWidth(),
                        readOnly = working,
                        singleLine = true,
                        label = { Text(stringResource(R.string.device_name_label)) },
                        isError = nameRefused,
                        supportingText = {
                            Text(
                                if (nameRefused) {
                                    stringResource(R.string.device_name_refused, look.libraryName)
                                } else {
                                    stringResource(R.string.device_name_hint)
                                },
                            )
                        },
                    )
                }
                Spacer(Modifier.height(16.dp))
                Button(
                    onClick = { onPair(name.trim()) },
                    enabled = name.isNotBlank() && !working,
                    modifier = Modifier.fillMaxWidth().height(56.dp),
                ) {
                    if (working) {
                        CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
                    } else {
                        Text(stringResource(R.string.pair))
                    }
                }
            }
        }
    }
}

@Composable
private fun userLine(look: LookedCode): String = when (look.kind) {
    LookedKind.Device -> stringResource(R.string.user_of_device_code, look.userName)
    LookedKind.Invite -> stringResource(
        when (look.role) {
            LookedRole.Viewer -> R.string.user_of_invite_viewer
            LookedRole.Editor -> R.string.user_of_invite_editor
            LookedRole.Admin -> R.string.user_of_invite_admin
            LookedRole.Other -> R.string.user_of_invite_other
        },
    )
}
