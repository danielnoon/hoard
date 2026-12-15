package dev.beaw.hoard.ui.library

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.ui.MediumWidth
import dev.beaw.hoard.ui.PlaceOver
import dev.beaw.hoard.ui.grid.GridsViewModel
import dev.beaw.hoard.ui.grid.MissingThumbnails
import dev.beaw.hoard.ui.grid.TileSizeStore
import dev.beaw.hoard.ui.windowWidthDp

/**
 * A tag's or a collection's place as a full-window page over the viewer it was followed from
 * (docs/design/android-screens.md, "Details"): its bar (back, the name, the parent's name
 * beneath) with the view options and no search, and its grid, with no navigation bar or rail,
 * in the app's own theme. It moves as a page does, which the navigation draws. [onOpenPlace]
 * opens a folder tile's place over it and [onOpenItem] a viewer at an item's position;
 * [onClose] pops it.
 */
@Composable
fun PlaceOverScreen(
    key: PlaceOver,
    grids: GridsViewModel,
    missing: MissingThumbnails,
    tileSizes: TileSizeStore,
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
    val tileSize by tileSizes.size.collectAsState()
    val wide = windowWidthDp() >= MediumWidth
    val gestureBar = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))) {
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
