package dev.beaw.hoard.ui.library

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.background
import dev.beaw.hoard.R
import dev.beaw.hoard.ui.StatusButton

/**
 * At the very top of the page, above the search bar or the place bar, while the library does not
 * answer with something on screen. Its colour runs under the status bar. No button: the app keeps trying.
 */
@Composable
fun Banner(library: String, modifier: Modifier = Modifier) {
    BannerRow(stringResource(R.string.cant_reach_banner, library), 12.dp, modifier)
}

/**
 * The banner of a library Android has not let the app reach, its page put aside: in the plain
 * banner's colour and position, with the page's button at its end. It does not slide away.
 */
@Composable
fun LocalNetworkBanner(button: StatusButton, modifier: Modifier = Modifier) {
    // Less room above and below: the button brings its own 48 dp.
    BannerRow(stringResource(R.string.local_network_title), 4.dp, modifier) {
        TextButton(
            button.onClick,
            colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.onErrorContainer),
        ) {
            Text(button.label)
        }
    }
}

@Composable
private fun BannerRow(text: String, vertical: Dp, modifier: Modifier, end: @Composable () -> Unit = {}) {
    Row(
        modifier
            .semantics { liveRegion = LiveRegionMode.Polite }
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.errorContainer)
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top))
            .padding(horizontal = 16.dp, vertical = vertical),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(painterResource(R.drawable.cloud_off), null, Modifier.size(24.dp), tint = MaterialTheme.colorScheme.onErrorContainer)
        Spacer(Modifier.size(12.dp))
        Text(
            text,
            Modifier.weight(1f),
            color = MaterialTheme.colorScheme.onErrorContainer,
            style = MaterialTheme.typography.bodyMedium,
        )
        end()
    }
}
