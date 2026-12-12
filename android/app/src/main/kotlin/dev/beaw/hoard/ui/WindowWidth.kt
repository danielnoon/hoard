package dev.beaw.hoard.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** Material's medium window width, where the layout first changes. */
val MediumWidth = 600.dp

/**
 * The width of the app's window, which on a phone is the screen and elsewhere may be any
 * part of it (docs/design/android-screens.md, "What changes with width").
 */
@Composable
fun windowWidthDp(): Dp = with(LocalDensity.current) {
    LocalWindowInfo.current.containerSize.width.toDp()
}

/**
 * A pairing screen's content: the whole width under 600 dp, else a column 480 dp wide in
 * the middle.
 */
@Composable
fun PairingColumn(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val wide = windowWidthDp() >= MediumWidth
    Box(modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
        Box(if (wide) Modifier.width(480.dp) else Modifier.fillMaxWidth()) { content() }
    }
}

/**
 * Settings' and About's content: the whole width under 600 dp, else a column 600 dp wide
 * in the middle.
 */
@Composable
fun SettingsColumn(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val wide = windowWidthDp() >= MediumWidth
    Box(modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
        Box(if (wide) Modifier.width(600.dp) else Modifier.fillMaxWidth()) { content() }
    }
}

/** The height of the app's window, which the search's panel is chosen by (docs/design/android-screens.md, "Typing"). */
@Composable
fun windowHeightDp(): Dp = with(LocalDensity.current) {
    LocalWindowInfo.current.containerSize.height.toDp()
}
