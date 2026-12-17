package dev.beaw.hoard.ui.library

import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.Badge
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScaffold
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteType
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.unit.IntRect
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.snapshotFlow
import androidx.compose.foundation.text.input.placeCursorAtEnd
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.produceState
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import dev.beaw.hoard.R
import dev.beaw.hoard.net.LocalNetworkAsker
import dev.beaw.hoard.net.holdsLocalNetwork
import dev.beaw.hoard.ui.MediumWidth
import dev.beaw.hoard.ui.StatusButton
import dev.beaw.hoard.ui.GridRef
import dev.beaw.hoard.ui.Notice
import dev.beaw.hoard.ui.StatusPage
import dev.beaw.hoard.ui.windowWidthDp
import dev.beaw.hoard.core.LastShown
import dev.beaw.hoard.core.GridFailure
import dev.beaw.hoard.core.GridStatus
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.ui.grid.GridHolder
import dev.beaw.hoard.ui.grid.GridsViewModel
import dev.beaw.hoard.core.GridState
import dev.beaw.hoard.ui.grid.MissingThumbnails
import dev.beaw.hoard.ui.grid.OptionsControls
import dev.beaw.hoard.ui.grid.TileSizeStore
import dev.beaw.hoard.ui.grid.text
import dev.beaw.hoard.ui.search.BarIcons
import dev.beaw.hoard.ui.search.HoardSearchBar
import dev.beaw.hoard.ui.search.ResultsHeader
import dev.beaw.hoard.ui.search.SEARCH_BAR_MAX_WIDTH
import dev.beaw.hoard.ui.search.SearchBars
import dev.beaw.hoard.ui.search.SearchLogic
import dev.beaw.hoard.ui.search.SearchViewModel
import dev.beaw.hoard.ui.search.Typing
import dev.beaw.hoard.ui.search.rememberSearchBars
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch

private val PlaceTab.label get() = when (this) {
    PlaceTab.All -> R.string.place_all
    PlaceTab.Inbox -> R.string.place_inbox
    PlaceTab.Collections -> R.string.place_collections
    PlaceTab.Tags -> R.string.place_tags
}

private val PlaceTab.icon get() = when (this) {
    PlaceTab.All -> R.drawable.photo_library
    PlaceTab.Inbox -> R.drawable.inbox
    PlaceTab.Collections -> R.drawable.folder
    PlaceTab.Tags -> R.drawable.sell
}

private val PlaceTab.filledIcon get() = when (this) {
    PlaceTab.All -> R.drawable.photo_library_fill
    PlaceTab.Inbox -> R.drawable.inbox_fill
    PlaceTab.Collections -> R.drawable.folder_fill
    PlaceTab.Tags -> R.drawable.sell_fill
}

/**
 * The active library's frame: the four places in a bar or a rail, the search bar with
 * the avatar, the account list, and the pages for a library that does not answer
 * (docs/design/android-screens.md, "The top level" and "A grid's states"). The places
 * of the four tabs are grids, each tab with its own back stack ([TabStacks], [PlacesArea]).
 */
@Composable
fun LibraryFrame(
    model: LibraryViewModel,
    grids: GridsViewModel,
    search: SearchViewModel,
    missing: MissingThumbnails,
    tileSizes: TileSizeStore,
    forgetter: Forgetter,
    asker: LocalNetworkAsker,
    onPairAnother: () -> Unit,
    onSettings: () -> Unit,
    onAbout: () -> Unit,
    onPairAgain: () -> Unit,
    onNoLibrary: (Notice?) -> Unit,
    /** Opens the viewer over a grid at a position among its items. */
    onOpenViewer: (library: String, grid: GridRef, position: Long) -> Unit = { _, _, _ -> },
) {
    val state = model.state
    val wide = windowWidthDp() >= MediumWidth
    val tileSize by tileSizes.size.collectAsState()
    val snackbar = remember { SnackbarHostState() }
    val libraryId = state.shell.library
    // A library opens at the place and position last shown in it, with its ancestors beneath.
    // Kept across a turn and process death, so that only the place kept at the app's start is
    // the one that may be lost, not whichever place is shown after a turn.
    val start = rememberSaveable(
        libraryId,
        saver = listSaver<StartPlace, Any>(
            save = { listOf(it.tab.name, token(it.place), it.position) },
            restore = {
                val place = placeOfToken(it[1] as String)
                if (place == null) startPlace(null) else StartPlace(PlaceTab.valueOf(it[0] as String), place, it[2] as Int)
            },
        ),
    ) { startPlace(model.lastShown()) }
    var stacks by rememberSaveable(
        libraryId,
        stateSaver = listSaver(save = { it.encode() }, restore = { TabStacks.decode(it) ?: TabStacks.fresh() }),
    ) { mutableStateOf(TabStacks.restore(start.place)) }
    // The library paired again after it ended: the grids that failed are closed and the pages
    // make new ones, which [generation] tells them to. The view model tells it, for the frame
    // may be off screen while pairing.
    val generation = grids.generation
    val connection = state.shell.connection
    LaunchedEffect(libraryId, connection) { if (libraryId != null) grids.follow(libraryId, connection) }
    fun holderOf(place: Place): GridHolder? =
        libraryId?.let { grids.holder(it, place, if (place == start.place) start.position else 0) }
    // The grids of places on no tab's stack are closed.
    LaunchedEffect(libraryId, stacks.places, stacks.searchIds) {
        if (libraryId != null) grids.retain(stacks.places, stacks.searchIds)
    }
    val shownHolder = if (libraryId != null) remember(libraryId, stacks.shown, generation) { holderOf(stacks.shown) } else null

    // Search: the field and bar the whole frame shares, and what is being typed.
    SideEffect { search.source.library = libraryId }
    val bars = rememberSearchBars()
    val typing by search.logic.typing.collectAsState()
    val results = stacks.search
    fun searchHolderOf(shown: ShownSearch): GridHolder? =
        libraryId?.let { grids.searchHolderFor(it, shown.id, shown.place, shown.text, shown.everywhere) }
    val resultsHolder = if (results != null) remember(libraryId, results.id, generation) { searchHolderOf(results) } else null
    // Typing is for the results' place while results are shown, else for the place shown.
    val typingPlace = results?.place ?: stacks.shown
    val typingState: GridState? = (if (results != null) resultsHolder else shownHolder)?.view?.state
    val scoped = typingState?.scopedSearch == true
    val inbox = stringResource(R.string.place_inbox)
    fun scopeNameOf(place: Place, of: GridState?): String? = when (place) {
        Place.Inbox -> inbox
        is Place.Collection, is Place.Tag -> of?.name
        else -> null
    }
    // While typing, a place the typing view took on (a recent search's) is named by its own grid's state.
    val typingScopeName = if (typing.place == typingPlace) scopeNameOf(typingPlace, typingState) else scopeNameOf(typing.place, null) ?: typing.placeName

    // The place the app opened at has its ancestors read from its first state, or is lost.
    val nestedStart = start.place is Place.Collection || start.place is Place.Tag
    val startHolder = if (libraryId != null && nestedStart && start.place in stacks.places) {
        remember(libraryId, start.place, generation) { holderOf(start.place) }
    } else {
        null
    }
    var startSettled by rememberSaveable(libraryId) { mutableStateOf(false) }
    val startState = startHolder?.view?.state
    LaunchedEffect(startState?.status, startState?.path, startSettled) {
        val read = startState ?: return@LaunchedEffect
        if (startSettled) return@LaunchedEffect
        when (val status = read.status) {
            is GridStatus.Ready, is GridStatus.Empty -> {
                stacks = stacks.withPath(start.place, read.path)
                startSettled = true
            }
            is GridStatus.Failed ->
                if (status.reason == GridFailure.Gone || status.reason == GridFailure.NotAllowed) {
                    stacks = stacks.lost(start.place)
                    startSettled = true
                }
            else -> Unit
        }
    }

    val scope = rememberCoroutineScope()
    val shownNow = { LastShown(stacks.shown, (shownHolder?.firstPosition() ?: 0).toULong()) }
    val keepPlace = { if (libraryId != null) shownNow().let { model.keepLastShown(it.place, it.position.toInt()) } }
    LaunchedEffect(libraryId, stacks.shown) { keepPlace() }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { keepPlace() }
    // Whether the page for a connection that does not answer is the local network's matters
    // only with nothing shown, so the network is asked about only then.
    val shownGrid = shownHolder?.view
    val local by produceState(false, state.shell.connection, shownGrid?.shownSomething, state.address, state.recheck) {
        value = model.localWithoutPermission(state.shell.connection, shownGrid?.shownSomething == true, state.address)
    }
    // While the banner shows, a tab switch or a request of the shown grid that succeeded asks the core
    // to try at once, so the banner does not wait out the core's backoff (`retryOnActivity`).
    val nudge by rememberUpdatedState {
        if (retryOnActivity(state.shell.connection, shownGrid?.shownSomething == true)) model.retryNow()
    }
    var firstTab by remember { mutableStateOf(true) }
    LaunchedEffect(stacks.tab) {
        if (firstTab) firstTab = false else nudge()
    }
    val gridStatus = shownGrid?.state?.status
    var previousStatus by remember { mutableStateOf<GridStatus?>(null) }
    LaunchedEffect(gridStatus) {
        if (gridStatus != null) {
            if (gridRequestSucceeded(previousStatus, gridStatus)) nudge()
            previousStatus = gridStatus
        }
    }
    var listOpen by rememberSaveable { mutableStateOf(false) }
    // A row's action closes the list at once as far as the saved state goes, and the sheet
    // slides away over what the action opens: it stays drawn while leaving, until hidden.
    var listLeaving by remember { mutableStateOf(false) }
    val leaveList = {
        listOpen = false
        listLeaving = true
    }
    // The avatar's bounds in the window, which the card under it is placed by.
    var anchor by remember { mutableStateOf(IntRect.Zero) }
    var confirming by rememberSaveable { mutableStateOf(false) }
    val many = stringResource(R.string.inbox_badge_many)
    val badge = inboxBadge(state.shell.inboxCount, many)
    val library = state.shell.name.ifEmpty { state.entry?.name.orEmpty() }
    // Back at the top of the Inbox, Collections or Tags shows All; at All nothing is handled
    // and back leaves the app. Deeper, the places' display handles it.
    BackHandler(enabled = stacks.stack.size == 1 && stacks.tab != PlaceTab.All && stacks.search == null && !bars.opening) {
        stacks.back()?.let { stacks = it }
    }
    // Back closes typing before it moves anything: the search bar's own handling is the first to see
    // it, and this is the same where a page's own back would otherwise come first.
    BackHandler(enabled = bars.opening) { bars.leave(search.logic, scope) }

    // The place bar's search puts the search bar in its place: expanded at once, and the place
    // bar returns when the bar has collapsed.
    var placeSearch by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(placeSearch) {
        if (placeSearch && !bars.opening) bars.expand()
    }
    LaunchedEffect(bars) {
        snapshotFlow { bars.settledCollapsed }.collect { if (it) placeSearch = false }
    }
    // The field to the logic: each change of the text and cursor, which the checks and suggestions follow.
    LaunchedEffect(bars) {
        snapshotFlow { bars.field.text.toString() to bars.field.selection.end }
            .collect { (text, cursor) -> search.logic.edit(text, cursor) }
    }
    // Typing opens in the place the results are of, or the place shown; closed, the field shows
    // the results' query (or nothing) and the scope they were made in.
    val settledResults = if (bars.opening) null else results
    LaunchedEffect(bars.opening, typingPlace, scoped, settledResults) {
        if (bars.opening) {
            // Opened from the results' query: the cursor goes to the end, not where the tap fell.
            if (!search.logic.isOpen && results != null) bars.field.edit { placeCursorAtEnd() }
            search.logic.open(
                typingPlace, scoped, bars.everywhere, bars.field.text.toString(), bars.field.selection.end,
            )
        } else {
            search.logic.close()
            bars.field.setTextAndPlaceCursorAtEnd(results?.text.orEmpty())
            bars.everywhere = results?.everywhere ?: false
        }
    }
    // A search the library answered is shown over the place: no page moves, and the bar collapses.
    // Keyed on the library too: the stacks written are this library's, not the first composition's.
    LaunchedEffect(search, libraryId) {
        for (answered in search.logic.answers) {
            // A grid closed meanwhile (the library changed, or the grids were started over) is not shown.
            if (!grids.accept(answered.pending.id)) continue
            // The bar starts to collapse before the results are drawn, so their bar never sees it expanded.
            val collapsing = launch(start = CoroutineStart.UNDISPATCHED) { bars.collapse() }
            stacks = stacks.withSearch(ShownSearch(answered.pending.id, answered.place, answered.text, answered.everywhere))
            collapsing.join()
        }
    }

    NavigationSuiteScaffold(
        navigationSuiteItems = {
            for (place in PlaceTab.entries) {
                val chosen = place == stacks.tab
                item(
                    selected = chosen,
                    onClick = {
                        val tapped = stacks.tap(place)
                        stacks = tapped.stacks
                        if (tapped.scrollToTop) scope.launch { shownHolder?.listState?.animateScrollToItem(0) }
                    },
                    icon = {
                        Icon(painterResource(if (chosen) place.filledIcon else place.icon), null)
                    },
                    label = { Text(stringResource(place.label)) },
                    alwaysShowLabel = true,
                    badge = if (place == PlaceTab.Inbox && badge != null) {
                        { Badge { Text(badge) } }
                    } else {
                        null
                    },
                )
            }
        },
        // A phone shows no navigation bar over the results: the keyboard and they need the room.
        layoutType = when {
            wide -> NavigationSuiteType.NavigationRail
            results != null -> NavigationSuiteType.None
            else -> NavigationSuiteType.NavigationBar
        },
    ) {
        // The grid draws under the status bar, and in the rail layout under the gesture bar;
        // only the sides are padded around it.
        val sides = if (wide) WindowInsetsSides.End else WindowInsetsSides.Horizontal
        val gestureBar =
            if (wide || results != null) WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() else 0.dp
        Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(sides))) {
            if (libraryId != null) {
                PlacesArea(
                    library = libraryId,
                    stacks = stacks,
                    onBack = {
                        if (bars.opening) bars.leave(search.logic, scope) else stacks.back()?.let { stacks = it }
                    },
                    results = { shown ->
                        val holder = remember(libraryId, shown.id, generation) { searchHolderOf(shown) }
                        DisposableEffect(holder) {
                            holder?.let(grids::attach)
                            onDispose { holder?.let(grids::release) }
                        }
                        val widen = { everywhere: Boolean ->
                            if (stacks.search?.id == shown.id) {
                                stacks = stacks.withScope(everywhere)
                                holder?.logic?.setSearch(shown.text, everywhere)
                            }
                            Unit
                        }
                        val leave = { stacks = stacks.leaveSearch(shown.id) }
                        PlacePage(
                            holder = holder,
                            pageFor = { grid -> state.pageFor(grid, local) },
                            missing = missing,
                            bottomPadding = gestureBar,
                            nested = false,
                            wide = wide,
                            tileSize = tileSize,
                            onTileSize = tileSizes::set,
                            hasViewOptions = true,
                            searchBar = { _, controls ->
                                val of = holder?.view?.state
                                ResultsHeader(
                                    bars = bars,
                                    typing = typing,
                                    logic = search.logic,
                                    scopeName = scopeNameOf(shown.place, of),
                                    everywhere = shown.everywhere,
                                    state = of,
                                    onLeave = leave,
                                    onScope = widen,
                                    controls = controls,
                                )
                            },
                            banner = { Banner(library) },
                            connectionPage = { connection, modifier ->
                                ConnectionPage(
                                    connection, modifier, model, asker, library, forgetter, onPairAgain,
                                    onForget = { confirming = true },
                                )
                            },
                            onBack = leave,
                            onOpen = {},
                            onSearchEverywhere = { widen(true) },
                            onOpenItem = { position ->
                                val ref = GridRef.OfSearch(shown.id, token(shown.place), shown.text, shown.everywhere)
                                onOpenViewer(libraryId, ref, position)
                            },
                        )
                    },
                ) { place ->
                    val holder = remember(libraryId, place, generation) { holderOf(place) }
                    // Its grid stays open while this page draws it, however it left the stacks.
                    DisposableEffect(holder) {
                        holder?.let(grids::attach)
                        onDispose { holder?.let(grids::release) }
                    }
                    PlacePage(
                        holder = holder,
                        pageFor = { grid -> state.pageFor(grid, local) },
                        missing = missing,
                        bottomPadding = gestureBar,
                        nested = place is Place.Collection || place is Place.Tag,
                        wide = wide,
                        tileSize = tileSize,
                        onTileSize = tileSizes::set,
                        // Not at the top levels of Collections and Tags.
                        hasViewOptions = place != Place.Collections && place != Place.Tags,
                        searchBar = { viewOptions, _ ->
                            FrameSearchBar(
                                bars = bars,
                                typing = typing,
                                logic = search.logic,
                                scopeName = typingScopeName,
                                userName = state.shell.userName,
                                wide = wide,
                                viewOptions = viewOptions,
                                onOpenList = {
                                    listLeaving = false
                                    listOpen = true
                                },
                                onAnchor = { anchor = it },
                            )
                        },
                        onSearch = {
                            placeSearch = true
                        },
                        searching = placeSearch && place == stacks.shown,
                        banner = { Banner(library) },
                        connectionPage = { connection, modifier ->
                            ConnectionPage(
                                connection, modifier, model, asker, library, forgetter, onPairAgain,
                                onForget = { confirming = true },
                            )
                        },
                        onBack = { stacks.back(from = place)?.let { stacks = it } },
                        onOpen = { opened -> stacks = stacks.open(opened, from = place) },
                        onOpenItem = { position -> onOpenViewer(libraryId, GridRef.OfPlace(token(place)), position) },
                    )
                }
            }
            SnackbarHost(
                snackbar,
                Modifier.align(Alignment.BottomCenter).padding(bottom = gestureBar),
            )
            // One account list for the frame, whichever page's search bar opened it, so it slides
            // away over what a row opens however the pages move.
            if (listOpen || listLeaving) {
                AccountList(
                    wide = wide,
                    state = state,
                    leaving = listLeaving && !listOpen,
                    onLeave = leaveList,
                    onGone = { listLeaving = false },
                    onSwitch = { id -> model.switch(id, shownNow()) },
                    onPairAnother = {
                        // Pairing may show another library: keep this one's place first.
                        keepPlace()
                        leaveList()
                        onPairAnother()
                    },
                    onSettings = {
                        leaveList()
                        onSettings()
                    },
                    onAbout = {
                        leaveList()
                        onAbout()
                    },
                    onClose = { listOpen = false },
                    anchor = anchor,
                )
            }
        }
    }

    // A reload the user asked for that failed says so, over the grid that stays.
    val context = LocalContext.current
    LaunchedEffect(shownHolder) {
        shownHolder?.logic?.failures?.collect {
            snackbar.showSnackbar(context.getString(R.string.couldnt_refresh, context.getString(it.reason.text())))
        }
    }

    val shown = state.shell.library
    if (confirming && shown != null && !forgetter.forgetting) {
        ForgetDialog(
            library = library,
            onDismiss = { confirming = false },
            onConfirm = {
                confirming = false
                forgetter.forget(shown, library)
            },
        )
    }

    ForgetEffect(forgetter, snackbar, onNoLibrary)
}

/** What the frame draws in a place's area for a connection that does not answer or is refused. */
@Composable
private fun ConnectionPage(
    page: FramePage,
    modifier: Modifier,
    model: LibraryViewModel,
    asker: LocalNetworkAsker,
    library: String,
    forgetter: Forgetter,
    onPairAgain: () -> Unit,
    onForget: () -> Unit,
) {
    when (page) {
        FramePage.None, FramePage.Banner -> Unit
        is FramePage.CantReach -> StatusPage(
            R.drawable.cloud_off,
            stringResource(R.string.cant_reach_title, library),
            modifier,
            body = stringResource(R.string.cant_reach_body, page.host, page.port),
            first = StatusButton(stringResource(R.string.try_again), onClick = model::retryNow),
        )
        is FramePage.LocalNetwork -> Box(modifier) { LocalNetworkPage(model, asker, library) }
        FramePage.NoLongerPaired -> StatusPage(
            R.drawable.devices,
            stringResource(R.string.no_longer_paired_title),
            modifier,
            body = stringResource(R.string.no_longer_paired_body, library),
            first = StatusButton(stringResource(R.string.pair_again), onClick = onPairAgain),
            second = StatusButton(stringResource(R.string.forget_this_library), enabled = !forgetter.forgetting, onClick = onForget),
        )
        FramePage.CouldntOpen -> StatusPage(
            R.drawable.warning,
            stringResource(R.string.couldnt_open_title, library),
            modifier,
            body = stringResource(R.string.couldnt_pair_body),
        )
    }
}

/** The local network's page in the frame, as the pairing screens have it. */
@Composable
private fun LocalNetworkPage(model: LibraryViewModel, asker: LocalNetworkAsker, library: String) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val settings = asker.openSettings
    // Returning from settings with the permission carries on.
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        if (holdsLocalNetwork(context)) {
            model.recheckLocalNetwork()
            model.retryNow()
        }
    }
    StatusPage(
        R.drawable.cloud_off,
        stringResource(R.string.local_network_title),
        body = stringResource(R.string.local_network_body, library),
        first = StatusButton(stringResource(if (settings) R.string.open_settings else R.string.allow)) {
            if (settings) {
                context.startActivity(
                    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)),
                )
            } else {
                scope.launch {
                    val granted = asker.ask()
                    model.recheckLocalNetwork()
                    if (granted) model.retryNow()
                }
            }
        },
        second = StatusButton(stringResource(R.string.try_again), onClick = model::retryNow),
    )
}

/**
 * The search bar, with the avatar in it, which opens typing when tapped. Fills the width in 16 dp
 * margins under 600 dp; from 600 dp, 720 dp at most and centred.
 */
@Composable
private fun FrameSearchBar(
    bars: SearchBars,
    typing: Typing,
    logic: SearchLogic,
    scopeName: String?,
    userName: String,
    wide: Boolean,
    viewOptions: (@Composable () -> Unit)?,
    onOpenList: () -> Unit,
    onAnchor: (IntRect) -> Unit,
) {
    val icons = BarIcons(
        leading = { Icon(painterResource(R.drawable.search), null) },
        trailing = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                viewOptions?.invoke()
                Box(
                    Modifier.size(48.dp).onGloballyPositioned {
                        val bounds = it.boundsInWindow()
                        onAnchor(IntRect(bounds.left.roundToInt(), bounds.top.roundToInt(), bounds.right.roundToInt(), bounds.bottom.roundToInt()))
                    },
                ) {
                    AvatarButton(userName, onOpenList)
                }
            }
        },
    )
    Box(Modifier.fillMaxWidth().padding(16.dp), contentAlignment = Alignment.TopCenter) {
        HoardSearchBar(
            bars, typing, logic, scopeName, icons,
            Modifier.widthIn(max = if (wide) SEARCH_BAR_MAX_WIDTH else Dp.Unspecified).fillMaxWidth(),
        )
    }
}
