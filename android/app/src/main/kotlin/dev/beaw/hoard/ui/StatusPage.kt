package dev.beaw.hoard.ui

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp

/** A button of a [StatusPage]. */
class StatusButton(val label: String, val enabled: Boolean = true, val tonal: Boolean = false, val onClick: () -> Unit)

/**
 * A page in place of a screen's content, centred: an icon 48 dp, a title in the headline
 * style, a body, and up to two buttons, the first filled and the second a text button
 * (docs/design/android-screens.md, "A grid's states").
 */
@Composable
fun StatusPage(
    @DrawableRes icon: Int,
    title: String,
    modifier: Modifier = Modifier,
    body: String? = null,
    first: StatusButton? = null,
    second: StatusButton? = null,
) {
    Column(
        modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Icon(painterResource(icon), null, Modifier.size(48.dp), tint = MaterialTheme.colorScheme.outline)
        Spacer(Modifier.height(16.dp))
        Text(title, style = MaterialTheme.typography.headlineSmall, textAlign = TextAlign.Center)
        if (body != null) {
            Spacer(Modifier.height(8.dp))
            Text(body, style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center)
        }
        if (first != null || second != null) Spacer(Modifier.height(24.dp))
        if (first != null) {
            if (first.tonal) {
                FilledTonalButton(onClick = first.onClick, enabled = first.enabled) { Text(first.label) }
            } else {
                Button(onClick = first.onClick, enabled = first.enabled) { Text(first.label) }
            }
        }
        if (second != null) TextButton(onClick = second.onClick, enabled = second.enabled) { Text(second.label) }
    }
}
