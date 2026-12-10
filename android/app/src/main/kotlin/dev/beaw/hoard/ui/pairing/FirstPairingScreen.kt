package dev.beaw.hoard.ui.pairing

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.beaw.hoard.R
import dev.beaw.hoard.ui.PairingColumn

/**
 * The first pairing screen, bottom-aligned so both buttons are under the thumb
 * (docs/design/android-screens.md, "The first screen"). With no camera it offers only a
 * link. In a window too short for it, it scrolls.
 *
 * [onClose] is for the screen opened from the account list, whose top bar with a close
 * button comes with the library's frame; without it there is no top bar.
 */
@Composable
fun FirstPairingScreen(
    hasCamera: Boolean,
    onScan: () -> Unit,
    onPairWithLink: () -> Unit,
    @Suppress("UNUSED_PARAMETER") onClose: (() -> Unit)? = null,
) {
    Scaffold { padding ->
        PairingColumn(Modifier.padding(padding)) {
            // At least the window's height, so the content sits at the bottom when it
            // fits, and scrolls in a window too short for it.
            BoxWithConstraints(Modifier.fillMaxSize()) {
                Column(
                    Modifier
                        .verticalScroll(rememberScrollState())
                        .heightIn(min = maxHeight)
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 24.dp),
                    verticalArrangement = Arrangement.Bottom,
                ) {
                    Text(
                        stringResource(R.string.app_name),
                        style = MaterialTheme.typography.displayMedium,
                    )
                    Spacer(Modifier.height(16.dp))
                    Text(
                        stringResource(
                            if (hasCamera) R.string.first_pairing_body else R.string.first_pairing_body_no_camera,
                        ),
                        style = MaterialTheme.typography.bodyLarge,
                    )
                    Spacer(Modifier.height(32.dp))
                    if (hasCamera) {
                        Button(onClick = onScan, modifier = Modifier.fillMaxWidth().height(56.dp)) {
                            Icon(
                                painterResource(R.drawable.qr_code_scanner),
                                contentDescription = null,
                                modifier = Modifier.size(ButtonDefaults.IconSize),
                            )
                            Spacer(Modifier.size(ButtonDefaults.IconSpacing))
                            Text(stringResource(R.string.scan_a_code))
                        }
                        Spacer(Modifier.height(8.dp))
                        TextButton(
                            onClick = onPairWithLink,
                            modifier = Modifier.align(Alignment.CenterHorizontally),
                        ) {
                            Text(stringResource(R.string.paste_a_link_instead))
                        }
                    } else {
                        Button(
                            onClick = onPairWithLink,
                            modifier = Modifier.fillMaxWidth().height(56.dp),
                        ) {
                            Text(stringResource(R.string.pair_with_a_link))
                        }
                    }
                }
            }
        }
    }
}
