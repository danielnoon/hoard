package dev.beaw.hoard.ui.viewer

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.ImageDecoder
import androidx.annotation.DrawableRes
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.VectorConverter
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.areStatusBarsVisible
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.PointerEvent
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.isCtrlPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.input.pointer.util.addPointerInputChange
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import androidx.core.content.FileProvider
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.currentStateAsState
import androidx.media3.common.C
import androidx.media3.common.Player
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.NavigationEventTransitionState
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import coil3.compose.AsyncImage
import coil3.gif.MovieDrawable
import coil3.gif.repeatCount
import coil3.request.ImageRequest
import dev.beaw.hoard.ui.Ask
import dev.beaw.hoard.ui.HeldPicture
import dev.beaw.hoard.ui.LocalPictureLibrary
import dev.beaw.hoard.ui.asked
import dev.beaw.hoard.ui.filePath
import dev.beaw.hoard.ui.pictureRequest
import dev.beaw.hoard.ui.sent
import dev.beaw.hoard.HoardApplication
import dev.beaw.hoard.R
import dev.beaw.hoard.core.ItemKind
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.Thumbnails
import dev.beaw.hoard.core.Tile
import dev.beaw.hoard.core.ViewerFile
import dev.beaw.hoard.core.ViewerItem
import dev.beaw.hoard.ui.EmphasizedEasing
import dev.beaw.hoard.ui.StatusButton
import dev.beaw.hoard.ui.StatusPage
import dev.beaw.hoard.ui.grid.GridHolder
import dev.beaw.hoard.ui.grid.text
import dev.beaw.hoard.ui.windowHeightDp
import dev.beaw.hoard.ui.windowWidthDp
import dev.beaw.hoard.ui.theme.HoardTheme
import java.text.NumberFormat
import kotlin.math.roundToInt
import kotlin.math.abs
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import me.saket.telephoto.zoomable.DoubleClickToZoomListener
import me.saket.telephoto.zoomable.HardwareShortcutDetector
import me.saket.telephoto.zoomable.HardwareShortcutDetector.ShortcutEvent
import me.saket.telephoto.zoomable.HardwareShortcutsSpec
import me.saket.telephoto.zoomable.ZoomSpec
import me.saket.telephoto.zoomable.coil3.ZoomableAsyncImage
import me.saket.telephoto.zoomable.rememberZoomableImageState
import me.saket.telephoto.zoomable.rememberZoomableState

/** How long the media grows from its tile and shrinks back into it, in milliseconds. */
private const val MOVE_MILLIS = 350

/** A uniform scale, then a translation, with the origin at the top start. */
private data class Xform(val scale: Float, val tx: Float, val ty: Float) {
    companion object {
        val Identity = Xform(1f, 0f, 0f)
    }
}

private fun lerp(a: Xform, b: Xform, t: Float) = Xform(lerp(a.scale, b.scale, t), lerp(a.tx, b.tx, t), lerp(a.ty, b.ty, t))

/** A picture of [aspect] (width over height) fitted whole into [box], centred. */
private fun fitted(aspect: Float, box: Rect): Rect {
    if (box.width / box.height > aspect) {
        val w = box.height * aspect
        return Rect(box.left + (box.width - w) / 2f, box.top, box.left + (box.width + w) / 2f, box.bottom)
    }
    val h = box.width / aspect
    return Rect(box.left, box.top + (box.height - h) / 2f, box.right, box.top + (box.height + h) / 2f)
}

/** The transform that takes a picture of [aspect] fitted in the page [w] × [h] onto the same picture fitted in [tile]. */
private fun toTile(aspect: Float, w: Float, h: Float, tile: Rect): Xform {
    val page = fitted(aspect, Rect(0f, 0f, w, h))
    val small = fitted(aspect, tile)
    val s = small.width / page.width
    return Xform(s, small.left - s * page.left, small.top - s * page.top)
}

/**
 * What Coil's failure was ([imageFailure] says what it means for the page): Android's decoder
 * could not read the data, the file ended early, or it did not come. Coil names a decoder it
 * could not find, or `BitmapFactory` giving nothing, in an `IllegalStateException`.
 */
private fun errorOf(t: Throwable): ImageError = when {
    t is ImageDecoder.DecodeException -> when (t.error) {
        ImageDecoder.DecodeException.SOURCE_INCOMPLETE -> ImageError.SourceIncomplete
        ImageDecoder.DecodeException.SOURCE_MALFORMED_DATA -> ImageError.CannotRead
        else -> ImageError.Network
    }
    t is coil3.network.HttpException || t is java.io.IOException -> ImageError.Network
    t is IllegalStateException && t.message.orEmpty().let { "decoder" in it || "BitmapFactory" in it } -> ImageError.CannotRead
    else -> ImageError.Unknown
}

/** Ctrl with the wheel zooms at the pointer; no key is Telephoto's, since Left and Right page. */
private object CtrlWheelZoom : HardwareShortcutDetector {
    override fun detectKey(event: androidx.compose.ui.input.key.KeyEvent): ShortcutEvent? = null

    override fun detectScroll(event: PointerEvent): ShortcutEvent? {
        if (!event.keyboardModifiers.isCtrlPressed) return null
        val y = event.changes.fold(0f) { sum, change -> sum + change.scrollDelta.y }
        if (y == 0f) return null
        val at = event.changes.firstOrNull()?.position ?: Offset.Unspecified
        return ShortcutEvent.Zoom(
            direction = if (y < 0f) ShortcutEvent.ZoomDirection.In else ShortcutEvent.ZoomDirection.Out,
            zoomFactor = ShortcutEvent.DefaultZoomFactor / 2f * abs(y),
            centroid = at,
        )
    }
}

/** A double tap or click per [doubleTap]: full size (or twice the fit) at the point, or back to the fit. */
private val DoubleTapZoom = DoubleClickToZoomListener { state, centroid ->
    val metadata = state.contentTransformation.scaleMetadata
    when (val tap = doubleTap(metadata.userZoom > 1.005f, metadata.initialScale.scaleX)) {
        DoubleTap.Fit -> state.resetZoom()
        is DoubleTap.Zoom -> state.zoomTo(tap.scale, centroid)
    }
}

private tailrec fun Context.activity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.activity()
    else -> null
}

/**
 * The viewer (docs/design/android-screens.md, "The viewer"): over the whole window, always dark,
 * black behind the media, a pager over the grid's items with the title bar over it, and the
 * details: a sheet under 840 dp wide that leaves the media fitted above it, a pane at the end
 * from 840 dp. It grows from its tile when first shown and, once popped, [exits] runs its shrink
 * into the tile of the item last shown. [onOpenPlace] opens a tag's or a collection's place over
 * it; [onClose] pops it.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class, ExperimentalFoundationApi::class)
@Composable
fun ViewerScreen(model: ViewerViewModel, exits: ViewerExits, exitKey: Any, onOpenPlace: (Place) -> Unit, onClose: () -> Unit) {
    val view = model.view
    val holder = model.holder
    // The grids made anew (a device paired again): the viewer moves to the new grid.
    val generation = model.gridsGeneration
    LaunchedEffect(generation) { model.followGrids() }
    val spots = LocalTileSpots.current
    val context = LocalContext.current
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }

    var leaving by remember { mutableStateOf(false) }
    val close = {
        if (!leaving) {
            leaving = true
            onClose()
        }
    }

    // Playing (docs/design/android.md, "The viewer"): the viewer shown claims the app's one player
    // and sets it to the item it shows. Covered by a page (a tag's or collection's place opened
    // from the details) it stays on the back stack: what it plays pauses and it keeps the claim,
    // so coming back finds the item paused at its place. Gone for good, or leaving, it lets go and
    // what it played stops. A turn of the activity changes nothing, and out of sight (Home, the
    // screen off) what plays plays on, with Android's media controls (PlaybackService).
    val app = context.applicationContext as HoardApplication
    val connection = app.playback
    val activity = context.activity()
    DisposableEffect(model) {
        connection.claim(model)
        onDispose {
            if (activity?.isChangingConfigurations != true) {
                if (exits.onStack(exitKey)) connection.cover(model) else connection.unclaim(model)
            }
        }
    }
    LaunchedEffect(leaving) { if (leaving) connection.unclaim(model) }
    val player = connection.player?.takeIf { connection.claimedBy(model) && !leaving }
    val playerState = rememberPlayerState(player)
    val page = view?.page
    val plays = page is ViewerPage.Video || page is ViewerPage.Sound || page is ViewerPage.SoundOfVideo
    val isVideo = page is ViewerPage.Video
    val request = view?.let(::playRequest)
    // What the media controls show of it: the title, the library's name, the picture.
    val library by model.library.collectAsState()
    val nowPlaying = view?.let { nowPlayingOf(it, library) }
    val repeat by app.repeat.on.collectAsState()
    // Nothing starts out of sight: an item set while the activity is stopped (the controller came
    // late) starts once it is seen.
    val started = LocalLifecycleOwner.current.lifecycle.currentStateAsState().value.isAtLeast(Lifecycle.State.STARTED)
    LaunchedEffect(player, request?.id, started) {
        val p = player ?: return@LaunchedEffect
        when {
            request == null -> {
                if (p.mediaItemCount > 0) {
                    p.stop()
                    p.clearMediaItems()
                }
                // What it sets next plays, even the item it left.
                model.lastSet.clear()
            }
            p.currentMediaItem?.mediaId != request.id && started -> {
                // What the player may fetch, and with which headers, before the item that fetches it.
                // The newest of this item's requests: the core may have given one since this was composed.
                val newest = model.view?.let(::playRequest)?.takeIf { it.id == request.id } ?: request
                app.playbackFiles.set(request, model, now = newest)
                // The same request set by this viewer before: it came back to an item another viewer
                // replaced meanwhile, which waits paused at its start; anything else plays.
                val setting = model.lastSet.set(request)
                p.playAnew(request, nowPlaying, setting.keepChoices, setting.play)
            }
        }
    }
    // The media controls' picture, fetched by the app and handed to the session as bytes once the
    // item is set (rule 3 of mediaItemOf); an item set before (the activity was made anew) has it.
    val artwork = nowPlaying?.artwork
    val pictures = LocalPictureLibrary.current
    val itemSet = request != null && playerState?.mediaId == request.id
    var picture by remember(request?.id, artwork?.let { filePath(it.url) }) { mutableStateOf<ByteArray?>(null) }
    LaunchedEffect(player, request?.id, itemSet, artwork) {
        val p = player ?: return@LaunchedEffect
        val source = artwork ?: return@LaunchedEffect
        if (!itemSet || picture != null) return@LaunchedEffect
        picture = p.currentMediaItem?.takeIf { it.mediaId == request.id }?.mediaMetadata?.artworkData
            ?: artworkBytes(context, pictures, source)
    }
    // What the controls show of the item, kept up with it in place while it is still the player's:
    // a library's name that comes after the item was set, a rename, the picture once fetched.
    LaunchedEffect(player, request?.id, itemSet, nowPlaying, picture) {
        val p = player ?: return@LaunchedEffect
        val r = request ?: return@LaunchedEffect
        val current = p.currentMediaItem
        if (!itemSet || current?.mediaId != r.id) return@LaunchedEffect
        val bytes = picture ?: current.mediaMetadata.artworkData
        // The item is left as it was set: the player's files follow the core's addresses
        // (PlaybackFiles), and a new URL here would load it again.
        val item = mediaItemOf(app.playbackFiles.itemRequest(r), nowPlaying).let { if (bytes != null) withArtwork(it, bytes) else it }
        if (item.mediaMetadata != current.mediaMetadata) p.replaceMediaItem(p.currentMediaItemIndex, item)
    }
    LaunchedEffect(player, repeat) { player?.repeatMode = if (repeat) Player.REPEAT_MODE_ONE else Player.REPEAT_MODE_OFF }
    // What the player reports for the item is its page's concern (failureOf).
    val shownItem = view?.state?.item
    LaunchedEffect(playerState?.error, playerState?.tracks, playerState?.mediaId, playerState?.playbackState, request?.id) {
        val s = playerState ?: return@LaunchedEffect
        val r = request ?: return@LaunchedEffect
        if (s.mediaId != r.id) return@LaunchedEffect
        val video = shownItem?.kind == ItemKind.VIDEO
        val main = s.tracks.firstOrNull { it.type == if (video) TrackType.Video else TrackType.Audio }?.mime
        // The controller shows the new item at once but the item before's tracks until the player reports.
        val settled = s.playbackState == Player.STATE_READY || s.playbackState == Player.STATE_ENDED
        failureOf(video, s.error?.let { playErrorOf(it.errorCode, it.message, main) }, s.tracks, settled)
            ?.let { model.playFailed(r.itemId, it) }
    }
    val waiting = request != null &&
        (playerState == null || playerState.mediaId != request.id || playerState.playbackState == Player.STATE_BUFFERING)
    val ring = rememberWaitRing(waiting)

    // Turn: the screen held the other way up for the item it was pressed on, until pressed again,
    // another item or the viewer closing; then the phone's own turning applies again.
    val configuration = LocalConfiguration.current
    val upright = if (configuration.orientation == Configuration.ORIENTATION_LANDSCAPE) Orientation.Side else Orientation.Upright
    val turnHere = turnOffered(isVideo, activity?.isInMultiWindowMode == true, configuration.smallestScreenWidthDp)
    val itemId = shownItem?.id
    LaunchedEffect(itemId) {
        if (itemId != null && model.turned != null && model.turnedFor != itemId) model.turn(null, null)
    }
    val holding = model.turned?.takeIf { !leaving && model.turnedFor == itemId }
    LaunchedEffect(activity, holding) {
        activity?.requestedOrientation = when (holding) {
            null -> ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
            Orientation.Side -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
            Orientation.Upright -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT
        }
    }
    DisposableEffect(activity) {
        onDispose { if (activity?.isChangingConfigurations != true) activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED }
    }
    val turn = { if (holding != null) model.turn(null, null) else model.turn(turnedOrientation(upright), itemId) }

    // Android's bars: light icons over the black, hidden with the title bar, and shown again
    // when the viewer leaves.
    val window = activity?.window
    val androidView = LocalView.current
    val controller = remember(window) { window?.let { WindowCompat.getInsetsController(it, androidView) } }
    DisposableEffect(controller) {
        val wasStatus = controller?.isAppearanceLightStatusBars
        val wasNavigation = controller?.isAppearanceLightNavigationBars
        controller?.isAppearanceLightStatusBars = false
        controller?.isAppearanceLightNavigationBars = false
        onDispose {
            controller?.show(WindowInsetsCompat.Type.systemBars())
            if (wasStatus != null) controller.isAppearanceLightStatusBars = wasStatus
            if (wasNavigation != null) controller.isAppearanceLightNavigationBars = wasNavigation
        }
    }
    // The More menu, held here so a still pointer does not hide the bars under it.
    var menuOpen by remember { mutableStateOf(false) }
    val dialogOpen = model.openElsewhere.fetching.collectAsState().value != null
    // A sound's bars and controls do not hide.
    val alwaysBars = page is ViewerPage.Sound || page is ViewerPage.SoundOfVideo
    // A video's controls hide by themselves while it plays: that is not the person's choice, so it
    // is not carried to the next item; a tap's is.
    var autoHidden by remember { mutableStateOf(false) }
    LaunchedEffect(itemId) { autoHidden = false }
    val hiddenNow = model.barsHidden || autoHidden
    val showBars = {
        autoHidden = false
        model.hideBars(false)
    }
    val barsShown = (alwaysBars || !hiddenNow || menuOpen) && !leaving
    LaunchedEffect(controller, barsShown, leaving) {
        if (barsShown || leaving) {
            controller?.show(WindowInsetsCompat.Type.systemBars())
        } else {
            controller?.hide(WindowInsetsCompat.Type.systemBars())
        }
    }
    // A swipe in from an edge brings Android's bars back: the viewer's come with them.
    val systemBarsVisible = WindowInsets.areStatusBarsVisible
    val edgeSwipe = remember { EdgeSwipe() }
    LaunchedEffect(systemBarsVisible, hiddenNow) {
        if (edgeSwipe.barsVisible(systemBarsVisible, hiddenNow)) showBars()
    }
    val toggleBars = {
        if (!alwaysBars) {
            if (model.barsHidden || autoHidden) showBars() else model.hideBars(true)
        }
    }
    // Space, a click and the play button: a pause shows the controls again.
    val togglePlay = {
        if (plays) {
            player?.let {
                val pausing = it.playWhenReady && it.playbackState != Player.STATE_ENDED
                it.togglePlay()
                if (pausing) showBars()
            }
        }
    }
    // So does the end, where the button reads Play again.
    val ended = playerState?.ended == true && playerState.mediaId == request?.id
    LaunchedEffect(ended) { if (ended) showBars() }

    // A video's bars and controls hide three seconds after the last touch while it plays
    // (controlsShown); paused, under a menu or the fetch dialog, or with the slider held, they stay.
    var lastTouch by remember { mutableLongStateOf(nowMs()) }
    var seeking by remember { mutableStateOf(false) }
    val playing = playerState?.playing == true
    // Showing them, and letting go of a menu, the dialog or the slider, counts as a touch: a menu's
    // own touches are in its popup, which the viewer does not see.
    LaunchedEffect(barsShown, menuOpen, dialogOpen, seeking) { if (barsShown) lastTouch = nowMs() }
    LaunchedEffect(isVideo, barsShown, playing, menuOpen, dialogOpen, seeking, lastTouch) {
        if (!isVideo || !barsShown) return@LaunchedEffect
        val held = menuOpen || dialogOpen || seeking
        while (true) {
            val since = nowMs() - lastTouch
            if (!controlsShown(playing, held, false, since)) {
                autoHidden = true
                return@LaunchedEffect
            }
            if (!playing || held) return@LaunchedEffect
            delay(CONTROLS_HIDE_MS - since)
        }
    }

    // A pointer moving shows the bars and the previous and next buttons; they hide three
    // seconds after it stops.
    var pointerMoved by remember { mutableLongStateOf(0L) }
    var pointerMoving by remember { mutableStateOf(false) }
    LaunchedEffect(pointerMoved) {
        if (pointerMoved == 0L) return@LaunchedEffect
        pointerMoving = true
        delay(POINTER_IDLE_MS)
        pointerMoving = false
    }
    // Not under the More menu or the fetch dialog: once they close, a still pointer hides them. A
    // video's and a sound's follow their controls' rule instead, a moving pointer being a touch.
    val idleHides = idleHidesBars(menuOpen, dialogOpen, plays)
    LaunchedEffect(pointerMoving, idleHides) {
        if (pointerMoved != 0L && !pointerMoving && idleHides) model.hideBars(true)
    }

    // The back gesture shrinks the media with its progress; cancelled, it returns.
    val back = remember { Animatable(0f) }
    val backState = rememberNavigationEventState(NavigationEventInfo.None)
    // With the sheet open the first back closes the sheet, which the media does not follow.
    val width = windowWidthDp()
    val height = windowHeightDp()
    val pane = detailsAsPane(width.value)
    val hasHalf = sheetHasHalf(height.value)
    val detailsOpen = model.detailsOpen
    val sheetOpen = detailsOpen && !pane
    NavigationBackHandler(backState, isBackEnabled = !leaving && !sheetOpen, onBackCompleted = { close() })
    val detailsBack = rememberNavigationEventState(NavigationEventInfo.None)
    NavigationBackHandler(detailsBack, isBackEnabled = !leaving && sheetOpen, onBackCompleted = { model.openDetails(false) })
    // A sheet made when the layout changes to one starts where the details' state says, not where it was left.
    val sheet = remember(pane) { DetailsSheetState(initialStop(detailsOpen, hasHalf)) }
    val paneNow by rememberUpdatedState(pane)
    val barInsets = if (pane && detailsOpen) {
        // Beside the pane the bar pads only the media's side of the window.
        TopAppBarDefaults.windowInsets.only(WindowInsetsSides.Top + WindowInsetsSides.Start)
    } else {
        TopAppBarDefaults.windowInsets
    }
    val toggleDetails = { if (!leaving) model.openDetails(!model.detailsOpen) }
    LaunchedEffect(backState) {
        snapshotFlow { backState.transitionState }.collect { state ->
            if (state is NavigationEventTransitionState.InProgress) {
                back.snapTo(state.latestEvent.progress)
            } else if (!leaving) {
                back.animateTo(0f, tween(200))
            }
        }
    }

    // Where the media is: dragged down, grown from its tile, shrunk into it.
    var size by remember { mutableStateOf(IntSize.Zero) }
    var origin by remember { mutableStateOf(Offset.Zero) }
    val drag = remember { Animatable(Offset.Zero, Offset.VectorConverter) }
    val growAtStart = !model.grown
    val grow = remember { Animatable(if (growAtStart) 0f else 1f) }
    var growFrom by remember { mutableStateOf<Xform?>(null) }
    var growResolved by remember { mutableStateOf(!growAtStart) }
    // Set when the shrink starts, after the pop: until then the media stays where the finger left it.
    var exiting by remember { mutableStateOf(false) }
    val shrink = remember { Animatable(0f) }
    var shrinkFrom by remember { mutableStateOf(Xform.Identity) }
    var shrinkTo by remember { mutableStateOf<Xform?>(null) }
    var zoomed by remember { mutableStateOf(false) }

    /** The transform onto the tile of [item], when the tile and the picture's shape are known. */
    fun tileXform(item: ViewerItem?): Xform? {
        val id = item?.id ?: return null
        val spot = spots?.spot(id) ?: return null
        val loaded = spots.thumbnail(id)
        val aspect = loaded?.takeIf { it.width > 0 && it.height > 0 }?.let { it.width.toFloat() / it.height }
            ?: item.file?.let { f -> f.width?.let { w -> f.height?.takeIf { it > 0u }?.let { h -> w.toFloat() / h.toFloat() } } }
            ?: return null
        val w = size.width.toFloat()
        val h = size.height.toFloat()
        if (w <= 0f || h <= 0f) return null
        return toTile(aspect, w, h, spot.bounds.translate(-origin))
    }

    /** The media's transform with nothing animating: the drag and the back gesture. */
    fun live(): Xform {
        val w = size.width.toFloat()
        val h = size.height.toFloat()
        val d = drag.value
        val s = dragScale(d.y, h) * (1f - 0.2f * back.value)
        return Xform(s, w / 2f * (1f - s) + d.x, h / 2f * (1f - s) + d.y)
    }

    /** The media's transform and opacity now. */
    fun media(): Pair<Xform, Float> {
        if (exiting) {
            val to = shrinkTo
            return if (to != null) lerp(shrinkFrom, to, shrink.value) to 1f else shrinkFrom to 1f - shrink.value
        }
        val now = live()
        if (grow.value >= 1f) return now to 1f
        val from = growFrom ?: return now to if (growResolved) grow.value else 0f
        return lerp(from, now, grow.value) to 1f
    }

    fun backdrop(): Float {
        val h = size.height.toFloat()
        val dragged = dragBackdrop(drag.value.y, h) * (1f - back.value)
        return if (exiting) dragged * (1f - shrink.value) else dragged * grow.value
    }

    // The grow from the tile, once, when the viewer is first shown.
    LaunchedEffect(Unit) {
        if (!growAtStart) return@LaunchedEffect
        model.grown = true
        snapshotFlow { size }.first { it != IntSize.Zero }
        growFrom = tileXform(model.view?.state?.item)
        growResolved = true
        grow.animateTo(1f, tween(MOVE_MILLIS, easing = EmphasizedEasing))
    }

    // Once popped: the grid is scrolled so the item's tile is in view, and the media shrinks into it.
    val exit: suspend () -> Unit = remember {
        suspend {
            // The page as the finger left it, before anything the close sets changes what is drawn.
            val closing = model.view?.page
            leaving = true
            shrinkFrom = media().first
            exiting = true
            val state = model.view?.state
            state?.position?.let { model.holder?.reveal(it.toLong()) }
            // The grid lays the tile out where it now is.
            withFrameNanos { }
            withFrameNanos { }
            shrinkTo = if (shrinksIntoTile(closing, zoomed)) tileXform(state?.item) else null
            shrink.animateTo(1f, tween(MOVE_MILLIS, easing = EmphasizedEasing))
        }
    }
    DisposableEffect(exitKey) {
        exits.register(exitKey, exit)
        onDispose { exits.unregister(exitKey, exit) }
    }

    // The pager over the grid's items: its settled page is the viewer's item.
    val state = view?.state
    // Until the core knows where the item is, the pager keeps room for the page it starts on.
    val pages by rememberUpdatedState(
        maxOf(state?.let(::pageCount) ?: 0, if (state?.position == null) model.startPosition.toInt() + 1 else 0),
    )
    val pager = rememberPagerState(initialPage = model.startPosition.toInt()) { pages }
    LaunchedEffect(pager) {
        snapshotFlow { pager.settledPage }.collect { model.go(it.toLong()) }
    }
    val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    val step = { by: Int ->
        val target = pager.currentPage + by
        if (target in 0 until pages) scope.launch { pager.animateScrollToPage(target) }
    }
    val previous = { step(-1); Unit }
    val next = { step(1); Unit }

    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }

    // Open in another app pauses what is playing; coming back does not start it again by itself.
    val openFile = { which: Which ->
        player?.pause()
        model.openInAnotherApp(which)
    }
    val openElsewhere = { openFile(Which.Shown) }
    // Open in another app: the dialog while fetching, then Android's chooser.
    LaunchedEffect(model) {
        for (outcome in model.openElsewhere.outcomes) {
            when (outcome) {
                is OpenOutcome.Offer -> if (!offer(context, outcome)) {
                    snackbar.showSnackbar(context.getString(R.string.open_no_app))
                }
                is OpenOutcome.Failed -> snackbar.showSnackbar(
                    context.getString(R.string.open_fetch_failed, context.getString(outcome.reason.text())),
                )
            }
        }
    }

    // The menu's playback rows, for a video or a sound.
    val locale = configuration.locales[0]
    val playback = if (plays && playerState != null) playbackMenu(playerState.tracks, playerState.speed, repeat, locale) else null
    val choices = PlaybackChoices(
        onSubtitles = { player?.choose(C.TRACK_TYPE_TEXT, it) },
        onSpeed = { player?.setPlaybackSpeed(it) },
        onAudio = { player?.choose(C.TRACK_TYPE_AUDIO, it) },
        onRepeat = app.repeat::set,
    )

    // Text on the black takes the dark scheme's colour, as on a surface.
    HoardTheme(dark = true) { CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurface) {
        val slop = with(density) { DRAG_SLOP_DP.dp.toPx() }
        val closeDistance = with(density) { CLOSE_DISTANCE_DP.dp.toPx() }
        val flick = with(density) { FLICK_DP_PER_S.dp.toPx() }
        Box(
            Modifier
                .fillMaxSize()
                .onPreviewKeyEvent { event ->
                    if (event.type != KeyEventType.KeyDown || leaving) return@onPreviewKeyEvent false
                    when (event.key) {
                        Key.DirectionLeft -> { if (rtl) next() else previous(); true }
                        Key.DirectionRight -> { if (rtl) previous() else next(); true }
                        Key.Escape -> { if (sheetOpen) model.openDetails(false) else close(); true }
                        Key.I -> if (event.isCtrlPressed || event.isAltPressed || event.isMetaPressed) {
                            false
                        } else {
                            toggleDetails()
                            true
                        }
                        else -> false
                    }
                }
                // Space after the focused control has had it (a button, a chip), and once for a key held.
                .onKeyEvent { event ->
                    if (event.type != KeyEventType.KeyDown || event.key != Key.Spacebar || leaving || !plays || player == null) {
                        return@onKeyEvent false
                    }
                    if (event.nativeKeyEvent.repeatCount == 0) togglePlay()
                    true
                }
                .focusRequester(focus)
                .focusable()
                .pointerInput(Unit) {
                    awaitPointerEventScope {
                        while (true) {
                            val event = awaitPointerEvent(PointerEventPass.Initial)
                            if (event.type == PointerEventType.Press) lastTouch = nowMs()
                            if (event.type == PointerEventType.Move && event.changes.any { it.type == PointerType.Mouse }) {
                                lastTouch = nowMs()
                                if (model.barsHidden || autoHidden) showBars()
                                pointerMoved = System.nanoTime()
                            }
                        }
                    }
                },
        ) {
            // Black behind the media, fading as it is dragged down or shrinks away.
            Box(Modifier.fillMaxSize().graphicsLayer { alpha = backdrop() }.background(Color.Black))
            // The media: the pager over the items, the title bar and the buttons over it. It is fitted into
            // what the details leave: beside the pane, above the sheet.
            val mediaArea: @Composable BoxScope.() -> Unit = {
                HorizontalPager(
                    state = pager,
                    modifier = Modifier
                        .fillMaxSize()
                        .swipeToClose(
                            enabled = { !zoomed && !leaving },
                            detailsOpen = { model.detailsOpen },
                            detailsSheet = { !paneNow },
                            onDetails = { open -> model.openDetails(open) },
                            slopPx = slop,
                            onDrag = { delta -> scope.launch { drag.snapTo(drag.value + delta) } },
                            onRelease = { velocityY, distanceY ->
                                if (velocityY != null && closes(distanceY, closeDistance, velocityY, flick)) {
                                    close()
                                } else {
                                    scope.launch { drag.animateTo(Offset.Zero, tween(200)) }
                                }
                            },
                        )
                        .graphicsLayer {
                            val (x, a) = media()
                            transformOrigin = TransformOrigin(0f, 0f)
                            scaleX = x.scale
                            scaleY = x.scale
                            translationX = x.tx
                            translationY = x.ty
                            alpha = a
                            clip = true
                        },
                    beyondViewportPageCount = 1,
                    userScrollEnabled = !zoomed && !leaving,
                    key = { it },
                ) { page ->
                    // With no position (an empty grid's gone page) the page shown is the current one.
                    val current = state != null && page.toLong() == (state.position?.toLong() ?: pager.currentPage.toLong())
                    if (current && view != null) {
                        CurrentPage(
                            view = view,
                            onTap = toggleBars,
                            onZoomed = { zoomed = it },
                            onFailed = model::imageFailed,
                            onRetry = model::retry,
                            onOpenElsewhere = openElsewhere,
                            onNext = next,
                            onClose = close,
                            player = player,
                            playerState = playerState,
                            onPlayPause = togglePlay,
                        )
                    } else if (state != null) {
                        NeighbourPage(holder, neighbourTile(state, page), onTap = toggleBars)
                    }
                }
                // A video's or a sound's controls, over the media and not moved with it.
                if (plays && !leaving) {
                    if (playerState != null) {
                        PlaybackControls(
                            playerState,
                            video = isVideo,
                            shown = barsShown,
                            ring = ring,
                            lengthMs = state?.item?.file?.durationMs?.toLong(),
                            turn = if (turnHere) turn else null,
                            onSeeking = { seeking = it },
                        )
                    } else if (ring) {
                        CircularProgressIndicator(Modifier.align(Alignment.Center).size(72.dp))
                    }
                }
                // The title bar, on a gradient under the status bar.
                AnimatedVisibility(barsShown, Modifier.align(Alignment.TopCenter), enter = fadeIn(), exit = fadeOut()) {
                    TitleBar(
                        view,
                        menuOpen = menuOpen,
                        onMenu = { menuOpen = it },
                        onBack = close,
                        detailsOpen = detailsOpen,
                        insets = barInsets,
                        onDetails = toggleDetails,
                        onOpenElsewhere = openElsewhere,
                        onOpenOriginal = { openFile(Which.Original) },
                        playback = playback,
                        choices = choices,
                    )
                }
                val buttons = prevNextShown(state?.hasPrevious == true, state?.hasNext == true, barsShown, pointerMoving)
                if (buttons.previous) {
                    RoundButton(R.drawable.chevron_left, R.string.viewer_previous, Modifier.align(Alignment.CenterStart), previous)
                }
                if (buttons.next) {
                    RoundButton(R.drawable.chevron_right, R.string.viewer_next, Modifier.align(Alignment.CenterEnd), next)
                }
            }
            val chip = { c: DetailsChip -> onOpenPlace(if (c.kind == ChipKind.Tag) Place.Tag(c.id) else Place.Collection(c.id)); Unit }
            val copied = stringResource(R.string.copied)
            val details: @Composable () -> Unit = {
                DetailsContent(
                    viewer = state,
                    attempt = view?.attempt ?: 0,
                    onChip = chip,
                    onRetry = model::retry,
                    onCopied = { scope.launch { snackbar.showSnackbar(copied) } },
                )
            }
            val placed = Modifier.onGloballyPositioned {
                size = it.size
                origin = it.positionInWindow()
            }
            // The media keeps its place in the tree whichever way the details are laid out, so crossing
            // 840 dp does not make it again (and lose its zoom). Fitted beside the pane or above the sheet;
            // the details fade as the backdrop does, so they go with the media as it shrinks into its tile.
            Row(Modifier.fillMaxSize()) {
                Box(
                    Modifier
                        .weight(1f)
                        .fillMaxHeight()
                        .layout { measurable, constraints ->
                            // Above the sheet while it is shown, at the stop it opens at.
                            val bottom = if (pane) 0 else sheet.mediaBottom(constraints.maxHeight.toFloat(), hasHalf).roundToInt().coerceIn(0, constraints.maxHeight)
                            val fitted = measurable.measure(Constraints.fixed(constraints.maxWidth, constraints.maxHeight - bottom))
                            layout(constraints.maxWidth, constraints.maxHeight) { fitted.place(0, 0) }
                        }
                        .then(placed),
                ) { mediaArea() }
                // It stays while the media shrinks into its tile, so the media's place does not move.
                AnimatedVisibility(
                    pane && detailsOpen,
                    Modifier.graphicsLayer { alpha = backdrop() },
                    enter = expandHorizontally(expandFrom = Alignment.Start) + fadeIn(),
                    exit = shrinkHorizontally(shrinkTowards = Alignment.Start) + fadeOut(),
                ) {
                    DetailsPane(Modifier.fillMaxHeight()) { details() }
                }
            }
            if (!pane && (detailsOpen || sheet.showing)) {
                Box(Modifier.fillMaxSize().graphicsLayer { alpha = backdrop() }) {
                    DetailsSheet(sheet, detailsOpen, hasHalf, onMoved = model::openDetails) { details() }
                }
            }
            model.openElsewhere.fetching.collectAsState().value?.let { fetching ->
                val done by model.openElsewhere.fetched.collectAsState()
                FetchDialog(fetching, done, onCancel = model.openElsewhere::cancel)
            }
            SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter).windowInsetsPadding(WindowInsets.safeDrawing))
        }
    } }
}

/** Offers [outcome]'s file to Android with its chooser; false when no app opens it. */
private fun offer(context: Context, outcome: OpenOutcome.Offer): Boolean {
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", outcome.file)
    val type = outcome.mediaType ?: context.contentResolver.getType(uri) ?: "application/octet-stream"
    val view = Intent(Intent.ACTION_VIEW).setDataAndType(uri, type).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    if (context.packageManager.queryIntentActivities(view, PackageManager.MATCH_DEFAULT_ONLY).isEmpty()) return false
    return try {
        context.startActivity(Intent.createChooser(view, null).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
        true
    } catch (e: ActivityNotFoundException) {
        false
    }
}

/** The catalog's sentence for a failed fetch. */
private fun FetchFailure.text(): Int = when (this) {
    FetchFailure.NoRoom -> R.string.reason_no_room
    FetchFailure.NoAnswer -> R.string.grid_no_answer
    FetchFailure.Refused -> R.string.reason_file_refused
}

/**
 * The viewer's swipes on the media, by [Swipe]'s rules: one down follows the finger ([onDrag]),
 * one up opens the details, and one down with the details open as a sheet closes them. Once a
 * swipe is the viewer's, every finger's moves are taken before the pager and the picture see
 * them, until all are up. A swipe the media followed ends in exactly one [onRelease]: with the
 * finger's speed when it lifts and how far down it went, or with null when the gesture is taken away (Android's own
 * gesture, a call, the screen changing under it), after which the media returns.
 */
private fun Modifier.swipeToClose(
    enabled: () -> Boolean,
    detailsOpen: () -> Boolean,
    detailsSheet: () -> Boolean,
    onDetails: (open: Boolean) -> Unit,
    slopPx: Float,
    onDrag: (Offset) -> Unit,
    onRelease: (velocityY: Float?, distanceY: Float) -> Unit,
): Modifier = pointerInput(Unit) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        if (!enabled()) return@awaitEachGesture
        val swipe = Swipe(slopPx, mouse = down.type == PointerType.Mouse)
        val velocity = VelocityTracker()
        velocity.addPointerInputChange(down)
        var released = false
        try {
            while (true) {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                val change = event.changes.firstOrNull { it.id == down.id }
                val move = if (change != null && change.pressed && !released) {
                    val delta = change.positionChange()
                    val decidedNow = !swipe.follows
                    val move = swipe.moved(delta.x, delta.y, event.changes.count { it.pressed }, detailsOpen(), detailsSheet())
                    when (move) {
                        SwipeMove.Follow -> {
                            velocity.addPointerInputChange(change)
                            onDrag(if (decidedNow) Offset(swipe.gone.first, swipe.gone.second) else delta)
                        }
                        SwipeMove.OpenDetails -> onDetails(true)
                        SwipeMove.CloseDetails -> onDetails(false)
                        else -> Unit
                    }
                    move
                } else {
                    if (!released && swipe.follows) {
                        released = true
                        // Compose ends a gesture taken away with an up already consumed.
                        val lifted = change != null && !change.isConsumed
                        onRelease(if (lifted) velocity.calculateVelocity().y else null, swipe.gone.second)
                    }
                    released = true
                    if (swipe.holds) SwipeMove.Hold else SwipeMove.Leave
                }
                if (move == SwipeMove.Leave) return@awaitEachGesture
                if (move != SwipeMove.Watch) event.changes.forEach { it.consume() }
                if (event.changes.none { it.pressed }) return@awaitEachGesture
            }
        } finally {
            if (!released && swipe.follows) onRelease(null, swipe.gone.second)
        }
    }
}

/** Taps anywhere on a page that is not a picture's show or hide the bars. */
private fun Modifier.tapToToggle(onTap: () -> Unit): Modifier =
    pointerInput(onTap) { detectTapGestures(onTap = { onTap() }) }

/** The current item's page, per [ViewerView.page]. */
@Composable
private fun CurrentPage(
    view: ViewerView,
    onTap: () -> Unit,
    onZoomed: (Boolean) -> Unit,
    onFailed: (String, Ask, ImageFailure) -> Unit,
    onRetry: () -> Unit,
    onOpenElsewhere: () -> Unit,
    onNext: () -> Unit,
    onClose: () -> Unit,
    player: Player?,
    playerState: PlayerState?,
    onPlayPause: () -> Unit,
) {
    val item = view.state.item
    val pagePadding = Modifier.windowInsetsPadding(WindowInsets.safeDrawing).padding(top = 64.dp)
    // Only a picture zooms.
    if (view.page !is ViewerPage.Picture) LaunchedEffect(Unit) { onZoomed(false) }
    // The shape the player last reported for this item, kept when the player is let go.
    var aspect by remember(item?.id) { mutableStateOf<Float?>(null) }
    val reported = playerState?.takeIf { it.mediaId == playRequest(view)?.id }?.videoAspect
    if (reported != null && reported != aspect) aspect = reported
    when (val page = view.page) {
        ViewerPage.Waiting -> Box(Modifier.fillMaxSize().tapToToggle(onTap)) {
            Enlarged(item, view?.tokenless ?: 0)
            RingAfterASecond(waiting = true, key = item?.id)
        }
        is ViewerPage.Picture -> Picture(item!!.id, item.thumbnail, item.kind, page, view.attempt, view.tokenless, onTap, onZoomed, onFailed)
        is ViewerPage.Video -> VideoPage(
            player = player,
            playing = playerState?.playing == true,
            cues = playerState?.cues.orEmpty(),
            onTap = onTap,
            onClick = onPlayPause,
            onSeek = { by -> player?.let { it.seekTo((it.currentPosition + by).coerceAtLeast(0)) } },
            itemId = item?.id,
            aspect = aspect,
        ) { Enlarged(item, view.tokenless) }
        is ViewerPage.Sound -> SoundPage(view.title, view.state.details?.description, page.cover, noPicture = false, tokenless = view.tokenless, onTap = onTap)
        is ViewerPage.SoundOfVideo -> SoundPage(view.title, view.state.details?.description, null, noPicture = true, tokenless = view.tokenless, onTap = onTap)
        is ViewerPage.CannotPlay -> StatusPage(
            if (page.video) R.drawable.videocam else R.drawable.music_note,
            stringResource(if (page.video) R.string.viewer_cant_play_video else R.string.viewer_cant_play_sound),
            pagePadding.tapToToggle(onTap),
            body = if (page.decodingFailed) {
                page.format?.let { stringResource(R.string.viewer_couldnt_decode_named, it) }
                    ?: stringResource(R.string.viewer_couldnt_decode)
            } else {
                page.format?.let { stringResource(R.string.viewer_no_decoder_named, it) }
                    ?: stringResource(R.string.viewer_no_decoder)
            },
            first = StatusButton(stringResource(R.string.open_in_another_app), tonal = true, onClick = onOpenElsewhere),
        )
        is ViewerPage.CannotDecode -> StatusPage(
            if (item?.kind == ItemKind.OTHER) R.drawable.broken_image else R.drawable.image,
            stringResource(R.string.viewer_cant_show_image),
            pagePadding.tapToToggle(onTap),
            body = page.typeName?.let { stringResource(R.string.viewer_no_decoder_named, it) }
                ?: stringResource(R.string.viewer_no_decoder),
            first = StatusButton(stringResource(R.string.open_in_another_app), tonal = true, onClick = onOpenElsewhere),
        )
        is ViewerPage.Failed -> StatusPage(
            R.drawable.warning,
            stringResource(R.string.viewer_load_failed),
            pagePadding.tapToToggle(onTap),
            body = stringResource(page.reason.text()),
            first = if (page.canRetry) StatusButton(stringResource(R.string.try_again), tonal = true, onClick = onRetry) else null,
        )
        is ViewerPage.Gone -> StatusPage(
            R.drawable.delete,
            stringResource(R.string.viewer_gone),
            pagePadding.tapToToggle(onTap),
            body = stringResource(R.string.viewer_gone_body),
            first = if (page.hasNext) {
                StatusButton(stringResource(R.string.viewer_next_item), tonal = true, onClick = onNext)
            } else {
                StatusButton(stringResource(R.string.viewer_back_to_grid), tonal = true, onClick = onClose)
            },
        )
    }
}

/** A picture, zoomable, over its tile's thumbnail until the file has loaded. */
@Composable
private fun Picture(
    itemId: String,
    thumbnail: Thumbnails?,
    kind: ItemKind,
    page: ViewerPage.Picture,
    attempt: Int,
    tokenless: Int,
    onTap: () -> Unit,
    onZoomed: (Boolean) -> Unit,
    onFailed: (String, Ask, ImageFailure) -> Unit,
) {
    val context = LocalContext.current
    val spots = LocalTileSpots.current
    val failed by rememberUpdatedState(onFailed)
    val library = LocalPictureLibrary.current
    val path = filePath(page.file.request.url)
    val held = remember(path, attempt) { HeldPicture<ImageRequest>() }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        // Telephoto's limit is a multiple of full size: twice the fit when that is more (a small picture).
        val width = page.file.width?.toFloat() ?: 0f
        val height = page.file.height?.toFloat() ?: 0f
        val bounded = constraints.hasBoundedWidth && constraints.hasBoundedHeight
        val limit = if (width > 0f && height > 0f && bounded) {
            zoomLimit(fitScale(width, height, constraints.maxWidth.toFloat(), constraints.maxHeight.toFloat()))
        } else {
            MAX_ZOOM
        }
        val zoom = rememberZoomableState(
            zoomSpec = ZoomSpec(maxZoomFactor = limit),
            hardwareShortcutsSpec = HardwareShortcutsSpec(shortcutDetector = CtrlWheelZoom),
        )
        val image = rememberZoomableImageState(zoom)
        if (image.isImageDisplayed) held.shown = true
        val (ask, request) = held.of(Ask(page.file.request.asked(), tokenless)) { ask ->
            pictureRequest(context, library, ask.asked, held::newest)
                .placeholderMemoryCacheKey(spots?.thumbnail(itemId)?.key)
                .apply { if (page.animated) repeatCount(MovieDrawable.REPEAT_INFINITE) }
                .listener(onError = { _, result -> failed(itemId, result.request.sent ?: ask, imageFailure(errorOf(result.throwable))) })
                .build()
        }
        LaunchedEffect(zoom) { snapshotFlow { zoomedIn(zoom.zoomFraction) }.collect(onZoomed) }
        // The thumbnail at once, enlarged, until the file is drawn.
        if (!image.isImageDisplayed) EnlargedThumbnail(itemId, thumbnail, kind, tokenless)
        // A new request while nothing is shown is a new picture: Coil does not compare headers.
        key(ask) {
            ZoomableAsyncImage(
                model = request,
                contentDescription = null,
                modifier = Modifier.fillMaxSize(),
                state = image,
                onClick = { onTap() },
                onDoubleClick = DoubleTapZoom,
            )
        }
        RingAfterASecond(waiting = !image.isImageDisplayed, key = path to attempt)
    }
}

/** A page next to the current one: its tile's thumbnail, enlarged. */
@Composable
private fun NeighbourPage(holder: GridHolder?, tile: Long?, onTap: () -> Unit) {
    val version = holder?.view?.state?.tilesVersion
    val item = remember(holder, tile, version) {
        if (holder == null || tile == null || tile < 0) null else (holder.logic.tiles(tile.toInt(), 1).firstOrNull() as? Tile.Item)?.item
    }
    Box(Modifier.fillMaxSize().tapToToggle(onTap)) {
        if (item != null) EnlargedThumbnail(item.id, item.thumbnail, item.kind, holder?.tokenless ?: 0)
    }
}

/** The current item before its file: its thumbnail enlarged, or its kind's square. */
@Composable
private fun BoxScope.Enlarged(item: ViewerItem?, tokenless: Int) {
    if (item != null) EnlargedThumbnail(item.id, item.thumbnail, item.kind, tokenless)
}

/**
 * The 512-pixel thumbnail, fitted whole, from the tile's own in Coil's memory at once; the
 * kind's square when the item has none or it does not come (a sound's thumbnail is a 404).
 */
@Composable
private fun BoxScope.EnlargedThumbnail(itemId: String, thumbnails: Thumbnails?, kind: ItemKind, tokenless: Int) {
    val request = thumbnails?.large
    val library = LocalPictureLibrary.current
    val context = LocalContext.current
    val spots = LocalTileSpots.current
    val held = remember(request?.let { filePath(it.url) }) { HeldPicture<ImageRequest>() }
    val drawn = request?.let {
        held.of(Ask(it.asked(), tokenless)) { ask ->
            pictureRequest(context, library, ask.asked, held::newest).placeholderMemoryCacheKey(spots?.thumbnail(itemId)?.key).build()
        }
    }
    var failed by remember(drawn?.first) { mutableStateOf(false) }
    if (drawn == null || failed) {
        KindSquare(kind)
        return
    }
    key(drawn.first) {
        AsyncImage(
            model = drawn.second,
            contentDescription = null,
            modifier = Modifier.fillMaxSize(),
            contentScale = ContentScale.Fit,
            onSuccess = { held.shown = true },
            onError = { failed = true },
        )
    }
}

/** A tinted square with the kind's icon, for an item with no thumbnail: a sound's `music_note`. */
@Composable
private fun BoxScope.KindSquare(kind: ItemKind) {
    @DrawableRes val icon = when (kind) {
        ItemKind.AUDIO -> R.drawable.music_note
        ItemKind.VIDEO -> R.drawable.videocam
        ItemKind.OTHER -> R.drawable.broken_image
        ItemKind.IMAGE, ItemKind.ANIMATION -> R.drawable.image
    }
    Box(
        Modifier
            .align(Alignment.Center)
            .padding(horizontal = 24.dp)
            .widthIn(max = 280.dp)
            .fillMaxWidth()
            .aspectRatio(1f)
            .background(MaterialTheme.colorScheme.surfaceContainerHigh, RoundedCornerShape(16.dp)),
        contentAlignment = Alignment.Center,
    ) {
        Icon(painterResource(icon), null, Modifier.size(96.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** A progress ring in the middle once [waiting] has lasted more than a second ([ringShown]). */
@Composable
private fun BoxScope.RingAfterASecond(waiting: Boolean, key: Any?) {
    var ring by remember(key) { mutableStateOf(false) }
    LaunchedEffect(key, waiting) {
        ring = false
        if (!waiting) return@LaunchedEffect
        val start = System.nanoTime()
        while (!ringShown((System.nanoTime() - start) / 1_000_000)) delay(RING_AFTER_MS + 1)
        ring = true
    }
    if (ring && waiting) CircularProgressIndicator(Modifier.align(Alignment.Center))
}

/**
 * The title bar: Back, the title and "12 of 1,204", and More with Open in another app, and
 * under it Open original in another app for an item with an original.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TitleBar(
    view: ViewerView?,
    menuOpen: Boolean,
    onMenu: (Boolean) -> Unit,
    onBack: () -> Unit,
    detailsOpen: Boolean,
    insets: WindowInsets,
    onDetails: () -> Unit,
    onOpenElsewhere: () -> Unit,
    onOpenOriginal: () -> Unit,
    playback: PlaybackMenu?,
    choices: PlaybackChoices,
) {
    // A submenu of the playback rows, shown in the same menu; closed with it.
    var submenu by remember { mutableStateOf<Submenu?>(null) }
    LaunchedEffect(menuOpen) { if (!menuOpen) submenu = null }
    val locale = LocalConfiguration.current.locales[0]
    val numbers = remember(locale) { NumberFormat.getInstance(locale) }
    val resources = LocalResources.current
    val line = view?.state?.let { s ->
        positionLine(s, { numbers.format(it) }) { a, b -> resources.getString(R.string.viewer_position, a, b) }
    }
    Box(
        Modifier
            .fillMaxWidth()
            .background(Brush.verticalGradient(listOf(Color.Black.copy(alpha = 0.6f), Color.Transparent))),
    ) {
        TopAppBar(
            title = {
                Column {
                    Text(view?.title.orEmpty(), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (line != null) {
                        Text(line, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                    }
                }
            },
            navigationIcon = {
                IconButton(onBack) { Icon(painterResource(R.drawable.arrow_back), stringResource(R.string.back)) }
            },
            actions = {
                IconButton(onDetails) {
                    Icon(
                        painterResource(R.drawable.info),
                        stringResource(R.string.details),
                        tint = if (detailsOpen) MaterialTheme.colorScheme.primary else LocalContentColor.current,
                    )
                }
                Box {
                    IconButton({ onMenu(true) }) { Icon(painterResource(R.drawable.more_vert), stringResource(R.string.viewer_more)) }
                    DropdownMenu(menuOpen, onDismissRequest = { onMenu(false) }) {
                        if (playback != null) PlaybackMenuItems(playback, submenu, { submenu = it }, choices) { onMenu(false) }
                        if (submenu == null) {
                            DropdownMenuItem(
                                text = { Text(stringResource(R.string.open_in_another_app)) },
                                enabled = view?.state?.item?.file != null,
                                onClick = {
                                    onMenu(false)
                                    onOpenElsewhere()
                                },
                            )
                            if (offersOriginal(view?.state?.item)) {
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.open_original_in_another_app)) },
                                    onClick = {
                                        onMenu(false)
                                        onOpenOriginal()
                                    },
                                )
                            }
                        }
                    }
                }
            },
            windowInsets = insets,
            colors = TopAppBarDefaults.topAppBarColors(containerColor = Color.Transparent),
        )
    }
}

/** A round 48 dp button at the middle of an edge, shown with a mouse. */
@Composable
private fun RoundButton(@DrawableRes icon: Int, says: Int, modifier: Modifier, onClick: () -> Unit) {
    FilledTonalIconButton(onClick, modifier.padding(horizontal = 16.dp).size(48.dp)) {
        Icon(painterResource(icon), stringResource(says))
    }
}

/** The dialog while a file is fetched for another app: a progress bar, its name and Cancel. */
@Composable
private fun FetchDialog(fetching: Fetching, done: Long, onCancel: () -> Unit) {
    AlertDialog(
        onDismissRequest = {},
        title = { Text(stringResource(R.string.open_fetching)) },
        text = {
            Column {
                Text(fetching.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                LinearProgressIndicator(
                    progress = { if (fetching.total > 0) (done.toFloat() / fetching.total).coerceIn(0f, 1f) else 0f },
                    modifier = Modifier.fillMaxWidth().padding(top = 16.dp),
                )
            }
        },
        confirmButton = {},
        dismissButton = { TextButton(onCancel) { Text(stringResource(R.string.cancel)) } },
    )
}
