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
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.ui.MediumWidth
import dev.beaw.hoard.ui.PlaceOver
import dev.beaw.hoard.ui.overId
import dev.beaw.hoard.ui.grid.GridsViewModel
import dev.beaw.hoard.ui.grid.MissingThumbnails
import dev.beaw.hoard.ui.grid.TileSizeStore
import dev.beaw.hoard.ui.windowWidthDp
import dev.beaw.hoard.net.LocalNetworkAsker

/**
 * A tag's or a collection's place as a full-window page over the viewer it was followed from
 * (docs/design/android-screens.md, "Details"): its bar (back, the name, the parent's name
 * beneath) with the view options and no search, and its grid, with no navigation bar or rail,
 * in the app's own theme, under a banner while the library does not answer. It moves as a page does, which the navigation draws. [onOpenPlace]
 * opens a folder tile's place over it and [onOpenItem] a viewer at an item's position;
 * [onClose] pops it.
 */
@Composable
fun PlaceOverScreen(
    key: PlaceOver,
    /** The state the library's own pages read, for its connection's banner. */
    frame: FrameState,
    asker: LocalNetworkAsker,
    retryNow: () -> Unit,
    grids: GridsViewModel,
    missing: MissingThumbnails,
    tileSizes: TileSizeStore,
    onOpenPlace: (Place) -> Unit,
    onOpenItem: (Long) -> Unit,
    onClose: () -> Unit,
) {
    val place = remember(key.place) { placeOfToken(key.place) }
    LaunchedEffect(place) { if (place == null) onClose() }
    val generation = grids.generation
    // Where the grid is scrolled, kept with the page: a grid made again (process death) opens there.
    var resume by rememberSaveable { mutableIntStateOf(0) }
    // Its own grid, not the library's page of the same place: kept while the page is on the back stack,
    // however long a page over it covers it.
    val holder = remember(key, generation) { place?.let { grids.overHolder(key.library, key.overId, it, resume) } }
    DisposableEffect(holder) {
        holder?.let(grids::attach)
        onDispose { holder?.let(grids::release) }
    }
    LaunchedEffect(holder) {
        if (holder != null) snapshotFlow { holder.firstPosition() }.collect { resume = it }
    }
    val tileSize by tileSizes.size.collectAsState()
    val wide = windowWidthDp() >= MediumWidth
    val gestureBar = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))) {
        if (place != null) {
            PlacePage(
                holder = holder,
                pageFor = { frame.pageOver(key.library) },
                missing = missing,
                bottomPadding = gestureBar,
                nested = true,
                wide = wide,
                tileSize = tileSize,
                onTileSize = tileSizes::set,
                hasViewOptions = true,
                searchBar = { _, _ -> },
                banner = { Banner(frame.libraryName) },
                localNetworkBanner = { LocalNetworkBanner(localNetworkButton(asker, retryNow)) },
                connectionPage = { _, _ -> },
                onBack = onClose,
                onOpen = onOpenPlace,
                onOpenItem = onOpenItem,
            )
        }
    }
}
