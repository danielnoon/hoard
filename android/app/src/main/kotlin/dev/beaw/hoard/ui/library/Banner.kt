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
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.background
import dev.beaw.hoard.R

/**
 * At the very top of the page, above the search bar or the place bar, while the library does not
 * answer with something on screen. Its colour runs under the status bar. No button: the app keeps trying.
 */
@Composable
fun Banner(library: String, modifier: Modifier = Modifier) {
    Row(
        modifier
            .semantics { liveRegion = LiveRegionMode.Polite }
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.errorContainer)
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top))
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(painterResource(R.drawable.cloud_off), null, Modifier.size(24.dp), tint = MaterialTheme.colorScheme.onErrorContainer)
        Spacer(Modifier.size(12.dp))
        Text(
            stringResource(R.string.cant_reach_banner, library),
            color = MaterialTheme.colorScheme.onErrorContainer,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}
