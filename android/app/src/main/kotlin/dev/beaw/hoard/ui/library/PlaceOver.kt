package dev.beaw.hoard.ui.library

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.ui.EmphasizedEasing
import dev.beaw.hoard.ui.PAGE_MOVE_MILLIS
import dev.beaw.hoard.ui.PAGE_OFFSET
import dev.beaw.hoard.ui.MediumWidth
import dev.beaw.hoard.ui.PlaceOver
import dev.beaw.hoard.ui.grid.GridsViewModel
import dev.beaw.hoard.ui.grid.MissingThumbnails
import dev.beaw.hoard.ui.grid.TileSizeStore
import dev.beaw.hoard.ui.viewer.ViewerExits
import dev.beaw.hoard.ui.windowWidthDp
import androidx.compose.runtime.collectAsState

private tailrec fun Context.activity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.activity()
    else -> null
}

/**
 * A tag's or a collection's place as a full-window page over the viewer it was followed from
 * (docs/design/android-screens.md, "Details"): its bar (back, the name, the parent's name
 * beneath) with the view options and no search, and its grid, with no navigation bar or rail.
 * It is an overlay entry like the viewer, which stays composed beneath it, and moves as a page
 * does: in from the end, and out again once popped ([exits]). [onOpenPlace] opens a folder
 * tile's place over it and [onOpenItem] a viewer at an item's position; [onClose] pops it.
 */
@Composable
fun PlaceOverScreen(
    key: PlaceOver,
    grids: GridsViewModel,
    missing: MissingThumbnails,
    tileSizes: TileSizeStore,
    exits: ViewerExits,
    exitKey: Any,
    onOpenPlace: (Place) -> Unit,
    onOpenItem: (Place, Long) -> Unit,
    onClose: () -> Unit,
) {
    val place = remember(key.place) { placeOfToken(key.place) }
    LaunchedEffect(place) { if (place == null) onClose() }
    val generation = grids.generation
    val holder = remember(key, generation) { place?.let { grids.holder(key.library, it, 0) } }
    // Its grid stays open while this page draws it, however it left the stacks.
    DisposableEffect(holder) {
        holder?.let(grids::attach)
        onDispose { holder?.let(grids::release) }
    }

    // Android's bars follow the app's theme over the viewer's black, and the viewer's again when this leaves.
    val context = LocalContext.current
    val window = context.activity()?.window
    val view = androidx.compose.ui.platform.LocalView.current
    val controller = remember(window) { window?.let { WindowCompat.getInsetsController(it, view) } }
    val dark = isSystemInDarkTheme()
    DisposableEffect(controller, dark) {
        val wasStatus = controller?.isAppearanceLightStatusBars
        val wasNavigation = controller?.isAppearanceLightNavigationBars
        controller?.isAppearanceLightStatusBars = !dark
        controller?.isAppearanceLightNavigationBars = !dark
        onDispose {
            if (wasStatus != null) controller.isAppearanceLightStatusBars = wasStatus
            if (wasNavigation != null) controller.isAppearanceLightNavigationBars = wasNavigation
        }
    }

    // The page's move: in from the end on opening, out again once popped. Not repeated by a turn.
    var entered by rememberSaveable { mutableStateOf(false) }
    val move = remember { Animatable(if (entered) 1f else 0f) }
    var leaving by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        if (move.value < 1f) move.animateTo(1f, tween(PAGE_MOVE_MILLIS, easing = EmphasizedEasing))
        entered = true
    }
    val exit: suspend () -> Unit = remember {
        suspend {
            leaving = true
            move.animateTo(0f, tween(PAGE_MOVE_MILLIS, easing = EmphasizedEasing))
        }
    }
    DisposableEffect(exitKey) {
        exits.register(exitKey, exit)
        onDispose { exits.unregister(exitKey, exit) }
    }
    val backState = rememberNavigationEventState(NavigationEventInfo.None)
    NavigationBackHandler(backState, isBackEnabled = !leaving, onBackCompleted = { onClose() })

    val density = LocalDensity.current
    val offset = with(density) { PAGE_OFFSET.toPx() }
    val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    val tileSize by tileSizes.size.collectAsState()
    val wide = windowWidthDp() >= MediumWidth
    val gestureBar = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Box(
        Modifier
            .fillMaxSize()
            .graphicsLayer {
                val p = move.value
                translationX = (1f - p) * offset * (if (rtl) -1f else 1f)
                alpha = (p * 6f).coerceAtMost(1f)
            }
            .background(MaterialTheme.colorScheme.surface)
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)),
    ) {
        if (place != null) {
            PlacePage(
                holder = holder,
                pageFor = { FramePage.None },
                missing = missing,
                bottomPadding = gestureBar,
                nested = true,
                wide = wide,
                tileSize = tileSize,
                onTileSize = tileSizes::set,
                hasViewOptions = true,
                searchBar = { _, _ -> },
                banner = {},
                connectionPage = { _, _ -> },
                onBack = onClose,
                onOpen = onOpenPlace,
                onOpenItem = { position -> onOpenItem(place, position) },
            )
        }
    }
}
