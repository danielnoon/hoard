package dev.beaw.hoard.ui

import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings as AndroidSettings
import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.navigation3.runtime.NavKey
import dev.beaw.hoard.ui.about.AboutLogic
import dev.beaw.hoard.ui.about.AboutScreen
import dev.beaw.hoard.ui.about.AboutViewModel
import dev.beaw.hoard.ui.about.LicenceScreen
import dev.beaw.hoard.ui.about.OpenSourceLicencesScreen
import dev.beaw.hoard.ui.library.Forgetter
import dev.beaw.hoard.ui.settings.SettingsScreen
import dev.beaw.hoard.ui.settings.SettingsViewModel
import dev.beaw.hoard.ui.settings.settingsOver
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.lifecycle.viewmodel.navigation3.rememberViewModelStoreNavEntryDecorator
import androidx.navigation3.runtime.entryProvider
import androidx.navigation3.runtime.rememberNavBackStack
import androidx.navigation3.runtime.rememberSaveableStateHolderNavEntryDecorator
import androidx.navigation3.ui.NavDisplay
import androidx.navigationevent.compose.LocalNavigationEventDispatcherOwner
import dev.beaw.hoard.HoardApplication
import dev.beaw.hoard.R
import dev.beaw.hoard.net.holdsLocalNetwork
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.ui.library.LibraryFrame
import dev.beaw.hoard.ui.grid.GridsViewModel
import dev.beaw.hoard.ui.library.LibraryViewModel
import dev.beaw.hoard.ui.library.PlaceOverScreen
import dev.beaw.hoard.ui.library.token
import dev.beaw.hoard.ui.library.frameOver
import dev.beaw.hoard.ui.search.SearchViewModel
import dev.beaw.hoard.ui.pairing.ConfirmPairingScreen
import dev.beaw.hoard.ui.pairing.ConfirmPairingViewModel
import dev.beaw.hoard.ui.pairing.FirstPairingScreen
import dev.beaw.hoard.ui.pairing.LinkViewModel
import dev.beaw.hoard.ui.pairing.afterPairing
import dev.beaw.hoard.ui.pairing.ScannerScreen
import dev.beaw.hoard.ui.pairing.ScannerViewModel
import dev.beaw.hoard.ui.pairing.closePairAnother
import dev.beaw.hoard.ui.pairing.leavePairing
import dev.beaw.hoard.ui.pairing.openPairAnother
import dev.beaw.hoard.ui.pairing.openScanner
import dev.beaw.hoard.ui.pairing.scanAnother
import dev.beaw.hoard.ui.pairing.showLook
import dev.beaw.hoard.ui.pairing.PairWithLinkScreen
import dev.beaw.hoard.ui.pairing.PairWithLinkViewModel
import dev.beaw.hoard.ui.pairing.PairingOrigin
import dev.beaw.hoard.ui.pairing.PairingProblemScreen
import dev.beaw.hoard.ui.pairing.PairingProblemViewModel
import dev.beaw.hoard.ui.pairing.Problem
import dev.beaw.hoard.ui.pairing.pairingOver
import dev.beaw.hoard.ui.viewer.LocalTileSpots
import dev.beaw.hoard.ui.viewer.OVERLAY_ENTRY
import dev.beaw.hoard.ui.viewer.OverlaySceneStrategy
import dev.beaw.hoard.ui.viewer.overlayContentKey
import dev.beaw.hoard.ui.viewer.TileSpots
import dev.beaw.hoard.ui.viewer.ViewerExits
import dev.beaw.hoard.ui.viewer.ViewerScreen
import dev.beaw.hoard.ui.viewer.ViewerViewModel
import dev.beaw.hoard.ui.viewer.libraryNames
import androidx.compose.runtime.CompositionLocalProvider
import androidx.lifecycle.createSavedStateHandle
import androidx.navigation3.scene.SinglePaneSceneStrategy

/**
 * The screens and the back stack. The app opens on the first pairing screen while no
 * library is paired, else on the library (docs/design/android-screens.md, "Opening the
 * app"). Back pops; the last back leaves the app. A pairing link opened from another app
 * is checked by [link] over whatever is shown. A [Notice] posted to [notices] is said once
 * over whatever is shown, which may be a screen other than the one that posted it.
 */
@Composable
fun HoardNavigation(core: HoardCore, link: LinkViewModel, notices: NoticeViewModel, forgetter: Forgetter) {
    val context = LocalContext.current
    val asker = (context.applicationContext as HoardApplication).localNetworkAsker
    val ask = asker::ask
    val start = remember { if (core.state().libraries.isEmpty()) FirstPairing else Library }
    val backStack = rememberNavBackStack(start)
    // The grids are the activity's, so the viewer reaches those of the library under it.
    val grids: GridsViewModel = viewModel { GridsViewModel(core) }
    // The frame's state is the activity's too: every page shows the same connection.
    val libraryCheck = (context.applicationContext as HoardApplication).libraryCheck
    val frame = viewModel { LibraryViewModel(frameOver(core, context.applicationContext), libraryCheck::ask) }
    // Only while the app is on screen: nobody sees the banner otherwise, and it costs battery.
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(lifecycle, frame) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { frame.keepChecking() }
    }
    val inLibrary = Library in backStack
    LaunchedEffect(inLibrary) { if (!inLibrary) grids.closeAll() }
    // The grids of the places over a viewer are kept while their pages are on the stack.
    val overIds = backStack.filterIsInstance<PlaceOver>().map { it.overId }.toSet()
    LaunchedEffect(overIds) { grids.retainOver(overIds) }
    val spots = remember { TileSpots() }
    val exits = remember { ViewerExits() }
    exits.onStack = { contentKey -> backStack.any { overlayContentKey(it) == contentKey } }
    val opener = (context.applicationContext as HoardApplication).openElsewhere
    val hasCamera = remember {
        context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)
    }

    val snackbar = remember { SnackbarHostState() }
    val notice = notices.notice
    LaunchedEffect(notice) {
        if (notice == null) return@LaunchedEffect
        snackbar.showSnackbar(notice.text(context))
        // Once it has gone: a turn before that shows it again.
        notices.consume(notice)
    }
    val leaveForPairing = { told: Notice? ->
        told?.let(notices::post)
        backStack.clear()
        backStack.add(FirstPairing)
        Unit
    }
    val pop = { key: NavKey -> if (backStack.lastOrNull() == key) backStack.removeLastOrNull(); Unit }

    link.outcome?.let { (text, looked) ->
        LaunchedEffect(looked) {
            backStack.showLook(text, looked, PairingOrigin.External, replace = false)
            link.consume()
        }
    }

    val density = LocalDensity.current
    val pagePx = with(density) { PAGE_OFFSET.roundToPx() }
    val backMotion = remember { BackMotion() }
    val dispatcher = LocalNavigationEventDispatcherOwner.current?.navigationEventDispatcher
    LaunchedEffect(dispatcher) {
        dispatcher?.let { d -> backMotion.follow(d.transitionState) { backStack.lastOrNull() } }
    }
    val backGesture = rememberBackGestureDecorator<NavKey>(
        backMotion,
        offsetPx = with(density) { PAGE_OFFSET.toPx() },
        marginPx = with(density) { BACK_MARGIN.toPx() },
        dark = isSystemInDarkTheme(),
    )
    Box(Modifier.fillMaxSize()) {
      CompositionLocalProvider(LocalTileSpots provides spots) {
        NavDisplay(
            backStack = backStack,
            sceneStrategies = listOf(OverlaySceneStrategy(exits), SinglePaneSceneStrategy()),
            transitionSpec = { pageTransition(forward = true, pagePx) },
            popTransitionSpec = { pageTransition(forward = false, pagePx) },
            predictivePopTransitionSpec = { _ -> heldForBackGesture() },
            onBack = {
                when (val last = backStack.lastOrNull()) {
                    is PairingProblem -> backStack.leavePairing(last.origin)
                    is PairAnother -> backStack.closePairAnother()
                    else -> backStack.removeLastOrNull()
                }
            },
            entryDecorators = listOf(
                rememberSaveableStateHolderNavEntryDecorator(),
                rememberViewModelStoreNavEntryDecorator(),
                backGesture,
            ),
            entryProvider = entryProvider {
                entry<FirstPairing> {
                    FirstPairingScreen(
                        hasCamera = hasCamera,
                        onScan = { backStack.openScanner() },
                        onPairWithLink = { if (backStack.lastOrNull() !is PairWithLink) backStack.add(PairWithLink) },
                    )
                }
                entry<Scanner> {
                    val model = viewModel { ScannerViewModel(pairingOver(core, context.applicationContext)) }
                    model.outcome?.let { (text, looked) ->
                        LaunchedEffect(looked) {
                            backStack.showLook(text, looked, PairingOrigin.Scanner, replace = false)
                            model.consume()
                        }
                    }
                    ScannerScreen(
                        scan = model.scan,
                        checking = model.working,
                        onLink = { model.look(it, ask) },
                        onCancelCheck = model::cancel,
                        onPasteLink = { if (backStack.lastOrNull() !is PairWithLink) backStack.add(PairWithLink) },
                        onClose = { if (backStack.lastOrNull() is Scanner) backStack.removeLastOrNull() },
                    )
                }
                entry<PairWithLink> {
                    val model = viewModel { PairWithLinkViewModel(pairingOver(core, context.applicationContext)) }
                    model.outcome?.let { (text, looked) ->
                        LaunchedEffect(looked) {
                            backStack.showLook(text, looked, PairingOrigin.Link, replace = false)
                            model.consume()
                        }
                    }
                    PairWithLinkScreen(
                        looking = model.working,
                        onContinue = { model.look(it, ask) },
                        // A second tap during the fade must not pop what is beneath.
                        onBack = { if (backStack.lastOrNull() is PairWithLink) backStack.removeLastOrNull() },
                    )
                }
                entry<ConfirmPairing>(clazzContentKey = ::pairingContentKey) { key ->
                    val model = viewModel { ConfirmPairingViewModel(pairingOver(core, context.applicationContext)) }
                    model.outcome?.let { paired ->
                        LaunchedEffect(paired) {
                            backStack.afterPairing(paired, key.link, key.look, key.origin, model.attempted)
                            model.consume()
                        }
                    }
                    ConfirmPairingScreen(
                        look = key.look,
                        alreadyPaired = remember(key) { model.alreadyPaired(key.look.replaces) },
                        working = model.working,
                        nameRefused = model.nameRefused || (key.refusedName != null && !model.refusedCleared),
                        initialName = key.refusedName ?: Build.MODEL,
                        onNameEdited = { model.nameRefused = false; model.refusedCleared = true },
                        onPair = { model.pair(key.link, key.look, it, ask) },
                        onBack = { if (backStack.lastOrNull() == key) backStack.removeLastOrNull() },
                    )
                }
                entry<PairingProblem>(clazzContentKey = ::pairingContentKey) { key ->
                    val model = viewModel { PairingProblemViewModel(pairingOver(core, context.applicationContext)) }
                    model.outcome?.let { result ->
                        LaunchedEffect(result) {
                            when (result) {
                                is PairingProblemViewModel.Result.Looked ->
                                    backStack.showLook(key.link, result.looked, key.origin, replace = true)
                                is PairingProblemViewModel.Result.Paired ->
                                    backStack.afterPairing(result.paired, key.link, key.look, key.origin, key.deviceName.orEmpty())
                            }
                            model.consume()
                        }
                    }
                    val leave = { backStack.leavePairing(key.origin) }
                    val elsewhere = if (key.origin == PairingOrigin.External) {
                        { backStack.scanAnother(hasCamera) }
                    } else {
                        leave
                    }
                    val again = { model.again(key.link, key.deviceName, key.look, ask) }
                    // After a second refusal Android shows no prompt; then Allow is the
                    // app's page in settings, and returning with the permission carries on.
                    val settings = asker.openSettings
                    if (key.problem is Problem.LocalNetwork) {
                        LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
                            if (holdsLocalNetwork(context)) again()
                        }
                    }
                    PairingProblemScreen(
                        problem = key.problem,
                        origin = key.origin,
                        retrying = model.working,
                        blockBack = model.working && key.deviceName != null,
                        openSettings = settings,
                        onTryAgain = if (key.problem is Problem.LocalNetwork) {
                            {
                                if (settings) {
                                    context.startActivity(
                                        Intent(AndroidSettings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)),
                                    )
                                } else {
                                    again()
                                }
                            }
                        } else if (key.problem is Problem.NoAnswer || key.problem is Problem.Failed) {
                            again
                        } else {
                            null
                        },
                        hasCamera = hasCamera,
                        onElsewhere = elsewhere,
                        onBack = leave,
                    )
                }
                entry<PairAnother> {
                    FirstPairingScreen(
                        hasCamera = hasCamera,
                        onScan = { backStack.openScanner() },
                        onPairWithLink = { if (backStack.lastOrNull() !is PairWithLink) backStack.add(PairWithLink) },
                        onClose = { backStack.closePairAnother() },
                    )
                }
                entry<Library> {
                    val search = viewModel { SearchViewModel(core, grids) }
                    LibraryFrame(
                        model = frame,
                        grids = grids,
                        search = search,
                        missing = (context.applicationContext as HoardApplication).missingThumbnails,
                        tileSizes = (context.applicationContext as HoardApplication).tileSizes,
                        forgetter = forgetter,
                        asker = asker,
                        onPairAnother = { backStack.openPairAnother() },
                        onSettings = { if (backStack.lastOrNull() == Library) backStack.add(Settings) },
                        onAbout = { if (backStack.lastOrNull() == Library) backStack.add(About) },
                        onPairAgain = {
                            if (hasCamera) backStack.openScanner() else if (backStack.lastOrNull() !is PairWithLink) backStack.add(PairWithLink)
                        },
                        onNoLibrary = leaveForPairing,
                        onOpenViewer = { library, grid, position ->
                            if (backStack.lastOrNull() == Library) backStack.add(viewerOver(backStack, library, grid, position))
                        },
                    )
                }
                // Over the library, which stays drawn under it (ui/viewer/ViewerScene.kt).
                entry<Viewer>(clazzContentKey = ::overlayContentKey, metadata = mapOf(OVERLAY_ENTRY to true)) { key ->
                    val model = viewModel {
                        val app = context.applicationContext as HoardApplication
                        ViewerViewModel(
                            grids, key, createSavedStateHandle(), opener, app.detailsOpen,
                            players = app.playback, libraryNames = core.libraryNames(key.library), files = app.playbackFiles,
                        )
                    }
                    CompositionLocalProvider(LocalPictureLibrary provides key.library) {
                        ViewerScreen(
                            model,
                            exits,
                            exitKey = overlayContentKey(key),
                            // A chip opens its place over the viewer, which stays under it.
                            onOpenPlace = { place -> if (backStack.lastOrNull() == key) backStack.add(placeOver(backStack, key.library, token(place))) },
                            onClose = { pop(key) },
                        )
                    }
                }
                // A tag's or collection's place over the viewer it was followed from: a page like any other, which
                // covers the viewer (its entry stays on the stack, and runs no exit).
                entry<PlaceOver> { key ->
                    PlaceOverScreen(
                        key,
                        frame.state,
                        asker,
                        frame::retryNow,
                        grids,
                        missing = (context.applicationContext as HoardApplication).missingThumbnails,
                        tileSizes = (context.applicationContext as HoardApplication).tileSizes,
                        onOpenPlace = { place -> if (backStack.lastOrNull() == key) backStack.add(placeOver(backStack, key.library, token(place))) },
                        onOpenItem = { position ->
                            if (backStack.lastOrNull() == key) {
                                backStack.add(viewerOver(backStack, key.library, GridRef.OfOver(key.overId, key.place), position))
                            }
                        },
                        onClose = { pop(key) },
                    )
                }
                entry<Settings> {
                    val model = viewModel { SettingsViewModel(settingsOver(core)) }
                    SettingsScreen(
                        model,
                        forgetter,
                        onBack = { pop(Settings) },
                        onPairAgain = {
                            if (hasCamera) backStack.openScanner() else if (backStack.lastOrNull() !is PairWithLink) backStack.add(PairWithLink)
                        },
                        onNoLibrary = leaveForPairing,
                    )
                }
                entry<About> {
                    val model = viewModel { AboutViewModel(AboutLogic(core)) }
                    AboutScreen(
                        model,
                        onBack = { pop(About) },
                        onLicence = { if (backStack.lastOrNull() == About) backStack.add(Licence) },
                        onOpenSource = { if (backStack.lastOrNull() == About) backStack.add(OpenSourceLicences) },
                    )
                }
                entry<Licence> { LicenceScreen(onBack = { pop(Licence) }) }
                entry<OpenSourceLicences> { OpenSourceLicencesScreen(onBack = { pop(OpenSourceLicences) }) }
            },
        )
      }
        SnackbarHost(
            snackbar,
            Modifier.align(Alignment.BottomCenter).windowInsetsPadding(WindowInsets.safeDrawing),
        )
        if (link.working) {
            // Back gives up the check and leaves what is beneath as it was.
            BackHandler { link.cancel() }
            CheckingTheCode()
        }
    }
}

/** A scrim with a progress ring over the screen while a link from another app is checked. */
@Composable
private fun CheckingTheCode() {
    Surface(
        Modifier.fillMaxSize().clickable(enabled = true, onClick = {}),
        color = Color.Black.copy(alpha = 0.5f),
    ) {
        Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = androidx.compose.foundation.layout.Arrangement.Center) {
            CircularProgressIndicator(Modifier.size(48.dp), color = Color.White)
            Text(
                stringResource(R.string.checking_the_code),
                Modifier.padding(top = 16.dp),
                color = Color.White,
                style = MaterialTheme.typography.bodyLarge,
            )
        }
    }
}
