package dev.beaw.hoard.ui.library

import androidx.compose.foundation.clickable
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import dev.beaw.hoard.R

/** The account list's content, for both of its forms. */
@Composable
private fun AccountContent(
    state: FrameState,
    onLibrary: (String) -> Unit,
    onPairAnother: () -> Unit,
    onSettings: () -> Unit,
    onAbout: () -> Unit,
) {
    // One surface with the sheet or the card, not a band of its own colour for each row.
    val transparent = ListItemDefaults.colors(containerColor = Color.Transparent)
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
            colors = transparent,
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
                modifier = Modifier.selectable(
                    selected = library.id == state.shell.library,
                    role = Role.RadioButton,
                    onClick = { onLibrary(library.id) },
                ),
                colors = transparent,
                supportingContent = { Text(addressShown(library.address)) },
                leadingContent = { Icon(painterResource(R.drawable.dns), null) },
                trailingContent = {
                    if (library.id == state.shell.library) Icon(painterResource(R.drawable.check), null)
                },
            ) { Text(library.name) }
        }
        ListItem(
            modifier = Modifier.clickable(onClick = onPairAnother),
            colors = transparent,
            leadingContent = { Icon(painterResource(R.drawable.qr_code_scanner), null) },
        ) { Text(stringResource(R.string.pair_with_another_library)) }
        HorizontalDivider()
        ListItem(
            modifier = Modifier.clickable(onClick = onSettings),
            colors = transparent,
            leadingContent = { Icon(painterResource(R.drawable.settings), null) },
        ) { Text(stringResource(R.string.settings)) }
        ListItem(
            modifier = Modifier.clickable(onClick = onAbout),
            colors = transparent,
            leadingContent = { Icon(painterResource(R.drawable.info), null) },
        ) { Text(stringResource(R.string.about_hoard)) }
    }
}

/**
 * The account list: a sheet from the bottom under 600 dp, from 600 dp a card under the
 * avatar, whose bounds in the window are [anchor]: it is drawn by the frame, once, not by
 * each page's search bar. Closed by back and a tap outside; a
 * library's tap closes it and, unless it is the one shown, switches.
 *
 * A row's action calls [onLeave] at once and its caller keeps the list drawn with [leaving]:
 * the sheet then slides away over what the action opened, and [onGone] says when it has.
 * The card has no animation of its own and goes at once.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AccountList(
    wide: Boolean,
    state: FrameState,
    leaving: Boolean,
    onLeave: () -> Unit,
    onGone: () -> Unit,
    onSwitch: (String) -> Unit,
    onPairAnother: () -> Unit,
    onSettings: () -> Unit,
    onAbout: () -> Unit,
    onClose: () -> Unit,
    anchor: IntRect,
) {
    val gapPx = with(LocalDensity.current) { 4.dp.roundToPx() }
    val bottomInsetPx = WindowInsets.navigationBars.getBottom(LocalDensity.current)
    // The room under the avatar, which the card's height is held to: known once placed.
    var available by remember { mutableIntStateOf(Int.MAX_VALUE) }
    val choose = { id: String ->
        onLeave()
        if (id != state.shell.library) onSwitch(id)
    }
    if (wide) {
        LaunchedEffect(leaving) { if (leaving) onGone() }
        Popup(
            popupPositionProvider = remember(gapPx, bottomInsetPx, anchor) { BelowEnd(anchor, gapPx, bottomInsetPx) { available = it } },
            onDismissRequest = onClose,
            properties = PopupProperties(focusable = true),
        ) {
            Surface(
                Modifier.width(360.dp).heightIn(max = with(LocalDensity.current) { available.toDp() }),
                shape = MaterialTheme.shapes.large,
                color = MaterialTheme.colorScheme.surfaceContainer,
                tonalElevation = 3.dp,
                shadowElevation = 3.dp,
            ) {
                AccountContent(state, choose, onPairAnother, onSettings, onAbout)
            }
        }
    } else {
        // Opens fully expanded, not half: About would sit behind the gesture bar. The state's
        // new constructor is for the sheet's new form, which this one is not.
        @Suppress("DEPRECATION")
        val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
        LaunchedEffect(leaving) {
            if (leaving) {
                sheetState.hide()
                onGone()
            }
        }
        ModalBottomSheet(onDismissRequest = onClose, sheetState = sheetState) {
            Column(Modifier.fillMaxWidth().navigationBarsPadding()) {
                AccountContent(state, choose, onPairAnother, onSettings, onAbout)
            }
        }
    }
}

/** The card's place: its top a little under the anchor's bottom, its end at the anchor's end. */
internal class BelowEnd(
    private val anchor: IntRect,
    private val gapPx: Int,
    private val bottomInsetPx: Int,
    private val onAvailable: (Int) -> Unit,
) : PopupPositionProvider {
    override fun calculatePosition(
        anchorBounds: IntRect,
        windowSize: IntSize,
        layoutDirection: LayoutDirection,
        popupContentSize: IntSize,
    ): IntOffset {
        val place = cardPlace(
            anchor.left, anchor.right, anchor.bottom, windowSize.width, windowSize.height,
            popupContentSize.width, gapPx, bottomInsetPx, layoutDirection == LayoutDirection.Ltr,
        )
        onAvailable(place.maxHeight)
        return IntOffset(place.x, place.y)
    }
}
