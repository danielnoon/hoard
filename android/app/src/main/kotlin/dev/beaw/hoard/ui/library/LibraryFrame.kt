package dev.beaw.hoard.ui.library

import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Badge
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.SearchBar
import androidx.compose.material3.SearchBarDefaults
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScaffold
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteType
import androidx.compose.material3.rememberSearchBarState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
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
import dev.beaw.hoard.ui.Notice
import dev.beaw.hoard.ui.StatusPage
import dev.beaw.hoard.ui.windowWidthDp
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
 * are empty until the grid.
 */
@Composable
fun LibraryFrame(
    model: LibraryViewModel,
    forgetter: Forgetter,
    asker: LocalNetworkAsker,
    onPairAnother: () -> Unit,
    onSettings: () -> Unit,
    onAbout: () -> Unit,
    onPairAgain: () -> Unit,
    onNoLibrary: (Notice?) -> Unit,
) {
    val state = model.state
    val wide = windowWidthDp() >= MediumWidth
    val snackbar = remember { SnackbarHostState() }
    // The place is All again when another library is shown.
    var tab by rememberSaveable(state.shell.library) { mutableStateOf(PlaceTab.All) }
    var listOpen by rememberSaveable { mutableStateOf(false) }
    // A row's action closes the list at once as far as the saved state goes, and the sheet
    // slides away over what the action opens: it stays drawn while leaving, until hidden.
    var listLeaving by remember { mutableStateOf(false) }
    val leaveList = {
        listOpen = false
        listLeaving = true
    }
    var confirming by rememberSaveable { mutableStateOf(false) }
    val many = stringResource(R.string.inbox_badge_many)
    val badge = inboxBadge(state.shell.inboxCount, many)
    val library = state.shell.name.ifEmpty { state.entry?.name.orEmpty() }

    NavigationSuiteScaffold(
        navigationSuiteItems = {
            for (place in PlaceTab.entries) {
                val chosen = place == tab
                item(
                    selected = chosen,
                    onClick = { tab = place },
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
        layoutType = if (wide) NavigationSuiteType.NavigationRail else NavigationSuiteType.NavigationBar,
    ) {
        val sides = if (wide) WindowInsetsSides.Top + WindowInsetsSides.End else WindowInsetsSides.Top + WindowInsetsSides.Horizontal
        Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(sides))) {
            Column(Modifier.fillMaxSize()) {
                FrameSearchBar(
                    state = state,
                    wide = wide,
                    listOpen = listOpen,
                    listLeaving = listLeaving,
                    onOpenList = {
                        listLeaving = false
                        listOpen = true
                    },
                    onCloseList = { listOpen = false },
                    onLeaveList = leaveList,
                    onListGone = { listLeaving = false },
                    onSwitch = model::switch,
                    onPairAnother = {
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
                )
                val page = state.page
                if (page == FramePage.Banner) Banner(library)
                Box(Modifier.fillMaxWidth().weight(1f)) {
                    when (page) {
                        FramePage.None, FramePage.Banner -> Unit
                        is FramePage.CantReach -> StatusPage(
                            R.drawable.cloud_off,
                            stringResource(R.string.cant_reach_title, library),
                            body = stringResource(R.string.cant_reach_body, page.host, page.port),
                            first = StatusButton(stringResource(R.string.try_again), onClick = model::retryNow),
                        )
                        is FramePage.LocalNetwork -> LocalNetworkPage(model, asker, library)
                        FramePage.NoLongerPaired -> StatusPage(
                            R.drawable.devices,
                            stringResource(R.string.no_longer_paired_title),
                            body = stringResource(R.string.no_longer_paired_body, library),
                            first = StatusButton(stringResource(R.string.pair_again), onClick = onPairAgain),
                            second = StatusButton(stringResource(R.string.forget_this_library), enabled = !forgetter.forgetting) { confirming = true },
                        )
                        FramePage.CouldntOpen -> StatusPage(
                            R.drawable.warning,
                            stringResource(R.string.couldnt_open_title, library),
                            body = stringResource(R.string.couldnt_pair_body),
                        )
                    }
                    SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter))
                }
            }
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
 * The search bar, drawn and inert until search is built, with the avatar in it. Fills the
 * width in 16 dp margins under 600 dp; from 600 dp, 720 dp at most and centred.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun FrameSearchBar(
    state: FrameState,
    wide: Boolean,
    listOpen: Boolean,
    listLeaving: Boolean,
    onOpenList: () -> Unit,
    onCloseList: () -> Unit,
    onLeaveList: () -> Unit,
    onListGone: () -> Unit,
    onSwitch: (String) -> Unit,
    onPairAnother: () -> Unit,
    onSettings: () -> Unit,
    onAbout: () -> Unit,
) {
    val searchState = rememberSearchBarState()
    // The field's taps expand the state it is given: a state no bar draws, so nothing
    // expands. The field is read-only, not disabled, so TalkBack does not read it as off.
    val tapped = rememberSearchBarState()
    val text = rememberTextFieldState()
    Box(Modifier.fillMaxWidth().padding(16.dp), contentAlignment = Alignment.TopCenter) {
        SearchBar(
            state = searchState,
            modifier = Modifier.widthIn(max = if (wide) 720.dp else Dp.Unspecified).fillMaxWidth(),
            inputField = {
                SearchBarDefaults.InputField(
                    textFieldState = text,
                    searchBarState = tapped,
                    onSearch = {},
                    readOnly = true,
                    placeholder = { Text(stringResource(R.string.search)) },
                    leadingIcon = { Icon(painterResource(R.drawable.search), null) },
                    trailingIcon = {
                        Box(Modifier.size(48.dp)) {
                            AvatarButton(state.shell.userName, onOpenList)
                            if (listOpen || listLeaving) {
                                AccountList(
                                    wide = wide,
                                    state = state,
                                    leaving = listLeaving && !listOpen,
                                    onLeave = onLeaveList,
                                    onGone = onListGone,
                                    onSwitch = onSwitch,
                                    onPairAnother = onPairAnother,
                                    onSettings = onSettings,
                                    onAbout = onAbout,
                                    onClose = onCloseList,
                                )
                            }
                        }
                    },
                )
            },
        )
    }
}
