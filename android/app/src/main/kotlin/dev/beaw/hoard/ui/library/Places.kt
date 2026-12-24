package dev.beaw.hoard.ui.library

import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.zIndex
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.navigation3.runtime.NavKey
import androidx.navigation3.runtime.entryProvider
import androidx.navigation3.runtime.rememberSaveableStateHolderNavEntryDecorator
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.togetherWith
import androidx.navigation3.ui.NavDisplay
import androidx.navigationevent.compose.LocalNavigationEventDispatcherOwner
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.ui.BACK_MARGIN
import dev.beaw.hoard.ui.BackMotion
import dev.beaw.hoard.ui.PAGE_OFFSET
import dev.beaw.hoard.ui.PlaceKey
import dev.beaw.hoard.ui.SearchKey
import dev.beaw.hoard.ui.grid.GridArea
import dev.beaw.hoard.ui.grid.GridHolder
import dev.beaw.hoard.ui.grid.GridPage
import dev.beaw.hoard.ui.grid.GridView
import dev.beaw.hoard.ui.grid.MissingThumbnails
import dev.beaw.hoard.ui.grid.OptionsControls
import dev.beaw.hoard.ui.grid.TileSize
import dev.beaw.hoard.ui.grid.ViewOptions
import dev.beaw.hoard.ui.grid.ViewOptionsButton
import dev.beaw.hoard.ui.heldForBackGesture
import dev.beaw.hoard.ui.pageTransition
import dev.beaw.hoard.ui.rememberBackGestureDecorator
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

/** The metadata of the results screen's entry: it is pushed with no page move, under the search bar that collapses. */
private const val NO_PAGE_MOVE = "hoard.noPageMove"

/**
 * The shown tab's back stack, drawn in the place's area with the frame's own page motion:
 * Android's move between pages, and its back gesture, in this area only, so the navigation
 * bar or rail stays still (docs/design/android-screens.md, "Back"). Each tab has its own
 * display, so changing tab moves nothing. [onBack] is `TabStacks.back`; [page] draws a place,
 * and [results] a search over the tab's top place, which is pushed with no page move (the
 * expanded search collapses with the results already under it) and popped with the usual one.
 */
@Composable
fun PlacesArea(
    library: String,
    stacks: TabStacks,
    onBack: () -> Unit,
    results: @Composable (ShownSearch) -> Unit,
    page: @Composable (Place) -> Unit,
) {
    // Another library or tab is a new display, not a page move.
    key(library, stacks.tab) {
        val shownSearch = stacks.search
        val keys: List<NavKey> = stacks.stack.map { PlaceKey(library, token(it)) } +
            listOfNotNull(shownSearch?.let { SearchKey(library, it.id) })
        // A results page that is leaving has already left the stacks: what it draws is kept here.
        val searches = remember { HashMap<Long, ShownSearch>() }
        shownSearch?.let { searches[it.id] = it }
        val density = LocalDensity.current
        val pagePx = with(density) { PAGE_OFFSET.roundToPx() }
        val motion = remember { BackMotion() }
        val dispatcher = LocalNavigationEventDispatcherOwner.current?.navigationEventDispatcher
        // The page on top: a place, or the results' id.
        val top by rememberUpdatedState<Any>(shownSearch?.id ?: stacks.shown)
        LaunchedEffect(dispatcher) {
            dispatcher?.let { d -> motion.follow(d.transitionState) { top } }
        }
        val backGesture = rememberBackGestureDecorator<NavKey>(
            motion,
            offsetPx = with(density) { PAGE_OFFSET.toPx() },
            marginPx = with(density) { BACK_MARGIN.toPx() },
            dark = isSystemInDarkTheme(),
        )
        NavDisplay(
            backStack = keys,
            transitionSpec = {
                if (targetState.entries.lastOrNull()?.metadata?.containsKey(NO_PAGE_MOVE) == true) {
                    EnterTransition.None togetherWith ExitTransition.None
                } else {
                    pageTransition(forward = true, pagePx)
                }
            },
            popTransitionSpec = { pageTransition(forward = false, pagePx) },
            predictivePopTransitionSpec = { _ -> heldForBackGesture() },
            onBack = onBack,
            entryDecorators = listOf(rememberSaveableStateHolderNavEntryDecorator(), backGesture),
            entryProvider = entryProvider {
                entry<PlaceKey> { k -> placeOfToken(k.place)?.let { page(it) } }
                entry<SearchKey>(metadata = mapOf(NO_PAGE_MOVE to true)) { k ->
                    // Once the page has left and been disposed, what it drew is not kept.
                    DisposableEffect(k.id) { onDispose { searches.remove(k.id) } }
                    searches[k.id]?.let { results(it) }
                }
            },
        )
    }
}

/**
 * One place's page: its grid, or a connection's page in its place, under its bar. The bar
 * (the search bar at a top level, [PlaceBar] inside a place) and the [banner], which is drawn
 * above it with its colour under the status bar, slide away together as the grid scrolls down
 * and return as it scrolls up, so each page has its own. The [localNetworkBanner] is drawn in
 * the banner's position and stays, and the bar slides under it.
 */
@Composable
fun PlacePage(
    holder: GridHolder?,
    pageFor: (GridView?) -> FramePage,
    missing: MissingThumbnails,
    bottomPadding: Dp,
    nested: Boolean,
    wide: Boolean,
    tileSize: TileSize,
    onTileSize: (TileSize) -> Unit,
    hasViewOptions: Boolean,
    searchBar: @Composable (viewOptions: (@Composable () -> Unit)?, controls: OptionsControls?) -> Unit,
    banner: @Composable () -> Unit,
    localNetworkBanner: @Composable () -> Unit,
    connectionPage: @Composable (FramePage, Modifier) -> Unit,
    onBack: () -> Unit,
    onOpen: (Place) -> Unit,
    /** Inside a place: the place bar's `search`, which puts the search bar in its place. */
    onSearch: (() -> Unit)? = null,
    /** The search bar is in the place bar's place: it is expanded or collapsing. */
    searching: Boolean = false,
    /** What "Search everywhere" does on the page of a search that matched nothing. */
    onSearchEverywhere: () -> Unit = {},
    /** Opens the viewer at the item at this position among the grid's items. */
    onOpenItem: (Long) -> Unit = {},
) {
    val density = LocalDensity.current
    val bar = remember { BarScroll() }
    var topPx by remember { mutableIntStateOf(0) }
    var staysPx by remember { mutableIntStateOf(0) }
    val topDp = with(density) { topPx.toDp() }
    val barBottom = { (topPx - bar.hidden).coerceAtLeast(0f).roundToInt() }
    val gridView = holder?.view
    // The view options: open or not is kept across a turn; the card is placed by the button's bounds.
    var optionsOpen by rememberSaveable { mutableStateOf(false) }
    var optionsAnchor by remember { mutableStateOf(IntRect.Zero) }
    val scope = rememberCoroutineScope()
    val controls = if (hasViewOptions) OptionsControls({ optionsOpen = true }, { optionsAnchor = it }) else null
    val optionsButton: (@Composable () -> Unit)? = controls?.let { c -> { ViewOptionsButton(c.open, c.anchor) } }
    // Each page has its own: one leaving during a move does not follow the one arriving.
    val page = pageFor(gridView)
    val bannerShown = page == FramePage.Banner
    val bannerStays = page == FramePage.LocalNetworkBanner
    val showsGrid = page == FramePage.None || bannerShown || bannerStays
    val resizeBar = { bar.resize(topPx.toFloat(), if (bannerStays) staysPx.toFloat() else 0f) }
    // For one banner in another's place that leaves the column as tall as it was.
    SideEffect { resizeBar() }
    val listPage = showsGrid && gridView?.page == GridPage.Grid
    LaunchedEffect(listPage) { bar.reset() }
    // At the very top the bar is shown in full, however the grid got there.
    LaunchedEffect(holder) {
        holder?.let { h -> snapshotFlow { !h.listState.canScrollBackward }.collect { if (it) bar.reset() } }
    }
    // Opaque, so during a page move or the back gesture the page beneath does not show through.
    Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface)) {
        Box(Modifier.fillMaxSize().then(if (showsGrid) Modifier.nestedScroll(bar) else Modifier)) {
            if (showsGrid) {
                if (holder != null) {
                    key(holder) {
                        GridArea(
                            holder = holder,
                            missing = missing,
                            tileSize = tileSize,
                            topPadding = topDp,
                            barBottom = barBottom,
                            bottomPadding = bottomPadding,
                            onToTop = bar::reset,
                            onOpen = onOpen,
                            onSearchEverywhere = onSearchEverywhere,
                            onOpenItem = onOpenItem,
                        )
                    }
                }
            } else {
                connectionPage(page, Modifier.padding(top = topDp, bottom = bottomPadding))
            }
        }
        Column(
            Modifier
                .offset { IntOffset(0, -bar.hidden.roundToInt()) }
                .onSizeChanged {
                    topPx = it.height
                    // Now, not after the next composition: a hidden bar would show for a frame.
                    // The banner in the column is measured before it.
                    resizeBar()
                },
        ) {
            if (bannerShown) banner()
            if (bannerStays) {
                // Moved back by what the column has slid, and over the bar that slides under it.
                Box(
                    Modifier
                        .zIndex(1f)
                        .offset { IntOffset(0, bar.hidden.roundToInt()) }
                        .onSizeChanged { staysPx = it.height }
                        // A touch beside the button is the banner's, not the hidden bar's or a tile's under it.
                        .pointerInput(Unit) {},
                ) { localNetworkBanner() }
            }
            // Under a banner the status bar is already covered.
            val barInsets = if (bannerShown || bannerStays) Modifier else Modifier.windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top))
            if (nested && !searching) {
                val state = gridView?.state
                Box(
                    Modifier
                        .background(MaterialTheme.colorScheme.surface)
                        .then(barInsets),
                ) {
                    PlaceBar(
                        state?.name,
                        state?.path?.lastOrNull()?.name,
                        onBack,
                        onSearch = onSearch.takeIf { state?.searchable == true },
                        actions = { optionsButton?.invoke() },
                    )
                }
            } else {
                Box(barInsets) {
                    searchBar(optionsButton, controls)
                }
            }
        }
        val optionsState = gridView?.state
        if (optionsOpen && hasViewOptions && holder != null && optionsState != null) {
            ViewOptions(
                wide = wide,
                state = optionsState,
                tileSize = tileSize,
                anchor = optionsAnchor,
                // The core reads the place again in the new order, and the grid goes to its top behind the sheet.
                onOrder = { order -> scope.launch { holder.setOrder(order) } },
                onTileSize = onTileSize,
                onClose = { optionsOpen = false },
            )
        }
    }
}
