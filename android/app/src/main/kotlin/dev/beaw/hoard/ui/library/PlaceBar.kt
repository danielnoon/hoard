package dev.beaw.hoard.ui.library

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import dev.beaw.hoard.R

/**
 * The top bar inside a collection or tag, in the search bar's place (docs/design/android-screens.md,
 * "Collections and Tags"): back, the place's [name] and beneath it its [parent]'s, nothing
 * beneath at the first level, and the [actions] at its end (the view options button). The frame slides it away on scrolling as it does the search bar,
 * and pads the status bar above it.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PlaceBar(
    name: String?,
    parent: String?,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    onSearch: (() -> Unit)? = null,
    actions: @Composable RowScope.() -> Unit = {},
) {
    TopAppBar(
        title = {
            Column {
                Text(name.orEmpty(), maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (parent != null) {
                    Text(
                        parent,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        },
        modifier = modifier,
        navigationIcon = {
            IconButton(onBack) { Icon(painterResource(R.drawable.arrow_back), stringResource(R.string.back)) }
        },
        actions = {
            if (onSearch != null) {
                IconButton(onSearch) {
                    Icon(painterResource(R.drawable.search), stringResource(R.string.search_in, name.orEmpty()))
                }
            }
            actions()
        },
        windowInsets = WindowInsets(0, 0, 0, 0),
    )
}
