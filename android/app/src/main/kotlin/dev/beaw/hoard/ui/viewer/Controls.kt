// A video's and a sound's pages, their controls and the menu's playback rows, over the Media3
// player the viewer holds (docs/design/android-screens.md, "Video", "Sound" and "The menu"). The
// rules are Playback.kt's.
package dev.beaw.hoard.ui.viewer

import android.os.SystemClock
import androidx.annotation.DrawableRes
import androidx.annotation.OptIn
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.MimeTypes
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.common.util.UnstableApi
import androidx.media3.ui.compose.ContentFrame
import androidx.media3.ui.compose.SURFACE_TYPE_TEXTURE_VIEW
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import dev.beaw.hoard.ui.Ask
import dev.beaw.hoard.ui.HeldPicture
import dev.beaw.hoard.ui.LocalPictureLibrary
import dev.beaw.hoard.ui.asked
import dev.beaw.hoard.ui.filePath
import dev.beaw.hoard.ui.pictureRequest
import dev.beaw.hoard.R
import dev.beaw.hoard.core.ViewerAttachment
import kotlinx.coroutines.delay

/** How often the time and the slider follow a playing file, in milliseconds. */
private const val TICK_MS = 250L

/** How long the number of a double tap stays, in milliseconds. */
private const val SEEK_SHOWN_MS = 700L

/** The monotonic clock the controls' rules are given. */
internal fun nowMs(): Long = SystemClock.uptimeMillis()

/** What the player is doing, as the viewer draws it: followed through the player's listener. */
@Stable
class PlayerState(val player: Player) : Player.Listener {
    var mediaId by mutableStateOf(player.currentMediaItem?.mediaId)
        private set
    var playWhenReady by mutableStateOf(player.playWhenReady)
        private set
    var playbackState by mutableIntStateOf(player.playbackState)
        private set
    var positionMs by mutableLongStateOf(player.currentPosition)
        private set
    var durationMs by mutableLongStateOf(player.duration)
        private set
    var speed by mutableFloatStateOf(player.playbackParameters.speed)
        private set
    var tracks by mutableStateOf(tracksOf(player.currentTracks))
        private set
    var error by mutableStateOf(player.playerError)
        private set

    /** The shape of the picture the player reports for what it holds ([videoAspect]); null while it reports none. */
    var videoAspect by mutableStateOf(aspectOf(player))
        private set

    /** The subtitles to show now, as text. */
    var cues by mutableStateOf(cuesOf(player))
        private set

    /** Playing or about to: it hides the controls by itself, and keeps the screen on. */
    val playing: Boolean get() = playWhenReady && playbackState != Player.STATE_ENDED && playbackState != Player.STATE_IDLE
    val ended: Boolean get() = playbackState == Player.STATE_ENDED

    override fun onEvents(player: Player, events: Player.Events) = refresh()

    fun refresh() {
        mediaId = player.currentMediaItem?.mediaId
        playWhenReady = player.playWhenReady
        playbackState = player.playbackState
        positionMs = player.currentPosition
        durationMs = player.duration
        speed = player.playbackParameters.speed
        tracks = tracksOf(player.currentTracks)
        error = player.playerError
        videoAspect = aspectOf(player)
        cues = cuesOf(player)
    }

    fun tick() {
        positionMs = player.currentPosition
    }
}

private fun aspectOf(player: Player): Float? =
    player.videoSize.let { videoAspect(it.width, it.height, it.pixelWidthHeightRatio) }

private fun cuesOf(player: Player): List<String> =
    player.currentCues.cues.mapNotNull { cue -> cue.text?.toString()?.takeIf { it.isNotBlank() } }

/** The state of [player], followed while composed; null without a player. */
@Composable
fun rememberPlayerState(player: Player?): PlayerState? {
    val state = remember(player) { player?.let(::PlayerState) }
    DisposableEffect(state) {
        state?.let {
            it.refresh()
            it.player.addListener(it)
        }
        onDispose { state?.let { it.player.removeListener(it) } }
    }
    LaunchedEffect(state, state?.playWhenReady, state?.playbackState) {
        while (state != null && state.playing) {
            state.tick()
            delay(TICK_MS)
        }
    }
    return state
}

/** Play or pause; at the end, from the start again. */
fun Player.togglePlay() {
    when {
        playbackState == Player.STATE_ENDED -> {
            seekTo(0)
            play()
        }
        playWhenReady -> pause()
        else -> {
            if (playbackState == Player.STATE_IDLE) prepare()
            play()
        }
    }
}

/**
 * The media item for [request], as the session hands it out (docs/design/android-screens.md,
 * "Playing with Hoard out of sight"). Its file's and subtitles' URLs are in the item's local
 * configuration only, which no other process sees; the core's headers are not in it at all
 * ([PlaybackFiles], set before the item). Rule 1: no request metadata, no metadata extras, no
 * artwork URI. Rule 2: everything else is [publicItemOf]'s, the media id and of [nowPlaying] the
 * title, the library's name (as the artist) and the media type. Rule 3: the picture comes later,
 * as bytes the app fetched ([withArtwork]).
 */
fun mediaItemOf(request: PlayRequest, nowPlaying: NowPlaying?): MediaItem {
    val public = publicItemOf(request, nowPlaying)
    return MediaItem.Builder()
        .setMediaId(public.mediaId)
        .setUri(request.url)
        .setMimeType(request.mimeType)
        .setSubtitleConfigurations(
            request.subtitles.map {
                MediaItem.SubtitleConfiguration.Builder(android.net.Uri.parse(it.url))
                    .setMimeType(it.mimeType ?: MimeTypes.TEXT_UNKNOWN)
                    .setLabel(it.label)
                    .build()
            },
        )
        .setMediaMetadata(
            MediaMetadata.Builder()
                .setTitle(public.title)
                .setArtist(public.artist)
                .setMediaType(public.mediaType)
                .build(),
        )
        .build()
}

/**
 * [item] with the media controls' picture: [bytes] the app fetched and compressed, as the front
 * cover, and nothing else changed, so the player updates it in place (rule 3 of [mediaItemOf]).
 */
fun withArtwork(item: MediaItem, bytes: ByteArray): MediaItem = item.buildUpon()
    .setMediaMetadata(
        item.mediaMetadata.buildUpon()
            .setArtworkData(bytes, MediaMetadata.PICTURE_TYPE_FRONT_COVER)
            .build(),
    )
    .build()

/**
 * Sets the player to [request] from its start, with what the media controls show of it
 * ([nowPlaying]); another item at normal speed and with its own tracks, the same one tried again
 * with the choices made for it ([keepChoices]). It plays when [play], else waits paused at its
 * start (a viewer coming back to an item another viewer replaced meanwhile).
 */
fun Player.playAnew(request: PlayRequest, nowPlaying: NowPlaying?, keepChoices: Boolean, play: Boolean) {
    if (!keepChoices) {
        trackSelectionParameters = trackSelectionParameters.buildUpon()
            .clearOverrides()
            .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
            .build()
        setPlaybackSpeed(1f)
    }
    setMediaItem(mediaItemOf(request, nowPlaying))
    prepare()
    if (play) play() else pause()
}

/** The file's tracks as the rules read them. */
fun tracksOf(tracks: Tracks): List<TrackInfo> = tracks.groups.flatMapIndexed { g, group ->
    val type = when (group.type) {
        C.TRACK_TYPE_VIDEO -> TrackType.Video
        C.TRACK_TYPE_AUDIO -> TrackType.Audio
        C.TRACK_TYPE_TEXT -> TrackType.Text
        else -> TrackType.Other
    }
    (0 until group.length).map { i ->
        val format = group.getTrackFormat(i)
        // Subtitles parsed as the file is read are Media3's cues, their own type in codecs.
        val mime = if (format.sampleMimeType == MimeTypes.APPLICATION_MEDIA3_CUES) format.codecs else format.sampleMimeType
        // Exceeding what the decoder declares is tried; a decoder that then fails is an error.
        TrackInfo(type, g, i, mime, group.isTrackSupported(i, true), group.isTrackSelected(i), format.language, format.label)
    }
}

/** Chooses the track [ref] of [type] (C.TRACK_TYPE_*), or none of it when null. */
fun Player.choose(type: Int, ref: TrackRef?) {
    val builder = trackSelectionParameters.buildUpon().clearOverridesOfType(type)
    if (ref == null) {
        builder.setTrackTypeDisabled(type, true)
    } else {
        val group = currentTracks.groups.getOrNull(ref.group) ?: return
        builder.setTrackTypeDisabled(type, false).setOverrideForType(TrackSelectionOverride(group.mediaTrackGroup, ref.index))
    }
    trackSelectionParameters = builder.build()
}

/**
 * A video's page: the picture fitted whole, drawn by Media3 over a `TextureView` so it shrinks
 * and fades with the viewer, over [shutter] until the first frame; a tap shows or hides the bars,
 * a click with a mouse plays or pauses, and a double tap goes back or forward ten seconds on its
 * half, with the number shown there briefly. The screen stays on while it plays.
 */
@OptIn(UnstableApi::class)
@Composable
fun VideoPage(
    player: Player?,
    playing: Boolean,
    cues: List<String>,
    onTap: () -> Unit,
    onClick: () -> Unit,
    onSeek: (Long) -> Unit,
    itemId: String?,
    aspect: Float?,
    shutter: @Composable BoxScope.() -> Unit,
) {
    val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    // The gesture outlives a composition: it calls what the latest one gave (a player that connected later).
    val tap by rememberUpdatedState(onTap)
    val click by rememberUpdatedState(onClick)
    val seek by rememberUpdatedState(onSeek)
    var pointer by remember { mutableStateOf(PointerType.Touch) }
    var seeked by remember { mutableLongStateOf(0L) }
    var seekedAt by remember { mutableLongStateOf(0L) }
    LaunchedEffect(seekedAt) {
        if (seekedAt == 0L) return@LaunchedEffect
        delay(SEEK_SHOWN_MS)
        seeked = 0L
    }
    // The texture view is an Android view: its new size lands a frame after Compose's. So the
    // shutter stays until the frame's laid-out size has the aspect's shape and a frame has been
    // drawn after it, or the one frame between would show the picture at the page's size.
    var frameSize by remember { mutableStateOf(IntSize.Zero) }
    var fitted by remember(itemId, aspect) { mutableStateOf(false) }
    LaunchedEffect(itemId, aspect, frameSize) {
        val shape = aspect ?: return@LaunchedEffect
        if (hasShape(frameSize.width, frameSize.height, shape)) {
            withFrameNanos { }
            withFrameNanos { }
            fitted = true
        }
    }
    Box(
        Modifier
            .fillMaxSize()
            .then(if (playing) Modifier.keepScreenOn() else Modifier)
            .pointerInput(Unit) {
                awaitPointerEventScope {
                    while (true) {
                        val event = awaitPointerEvent(PointerEventPass.Initial)
                        event.changes.firstOrNull { it.changedToDown() }?.let { pointer = it.type }
                    }
                }
            }
            .pointerInput(rtl) {
                detectTapGestures(
                    onTap = { if (pointer == PointerType.Mouse) click() else tap() },
                    onDoubleTap = { at ->
                        val by = doubleTapSeek(at.x, size.width.toFloat(), rtl)
                        seek(by)
                        seeked = by
                        seekedAt = nowMs()
                    },
                )
            },
    ) {
        // Fitted to the shape the player last reported for the item, which the page keeps when the
        // player is let go (a closing viewer), so the surface never fills the page with a frame.
        // Until the shape is known the surface is a dot under the middle of the shutter: the
        // first frame reaches the screen before its size reaches the page, and the shutter (the
        // thumbnail, fitted) hides only its own band, so a surface the page's size would show
        // that frame stretched around it.
        ContentFrame(
            player = player,
            modifier = (if (aspect != null) Modifier.align(Alignment.Center).aspectRatio(aspect) else Modifier.align(Alignment.Center).size(1.dp))
                .onSizeChanged { frameSize = it },
            surfaceType = SURFACE_TYPE_TEXTURE_VIEW,
            contentScale = ContentScale.Fit,
            shutter = { Box(Modifier.fillMaxSize()) { shutter() } },
        )
        // No frame is shown unfitted: until the shape is known and laid out the thumbnail covers it.
        if (aspect == null || !fitted) Box(Modifier.fillMaxSize()) { shutter() }
        // Subtitles, as text over the lower part of the picture.
        if (cues.isNotEmpty()) {
            Text(
                cues.joinToString("\n"),
                Modifier
                    .align(Alignment.BottomCenter)
                    .padding(start = 24.dp, end = 24.dp, bottom = 112.dp)
                    .background(Color.Black.copy(alpha = 0.6f), RoundedCornerShape(4.dp))
                    .padding(horizontal = 8.dp, vertical = 2.dp),
                color = Color.White,
                style = MaterialTheme.typography.titleMedium,
                textAlign = TextAlign.Center,
            )
        }
        // The number on the side that was double tapped.
        val start = seeked < 0
        AnimatedVisibility(
            seeked != 0L,
            Modifier.align(if (start) Alignment.CenterStart else Alignment.CenterEnd).padding(horizontal = 48.dp),
            enter = fadeIn(),
            exit = fadeOut(),
        ) {
            Box(
                Modifier.size(72.dp).background(Color.Black.copy(alpha = 0.5f), CircleShape),
                contentAlignment = Alignment.Center,
            ) {
                Text(stringResource(R.string.viewer_seek_seconds), style = MaterialTheme.typography.titleLarge)
            }
        }
    }
}

/**
 * A sound's page (and a video's whose picture cannot be shown): its [cover] attachment or the
 * kind's tinted square, 280 dp with 16 dp corners, the title and the description beneath, two
 * lines at most each, above the room the controls take at the bottom. [noPicture] puts
 * `videocam_off` on the square and says why under the title.
 */
@Composable
fun SoundPage(title: String, description: String?, cover: ViewerAttachment?, noPicture: Boolean, tokenless: Int, onTap: () -> Unit) {
    Column(
        Modifier
            .fillMaxSize()
            .pointerInput(onTap) { detectTapGestures(onTap = { onTap() }) }
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .padding(top = 64.dp, bottom = CONTROLS_ROOM, start = 24.dp, end = 24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        val library = LocalPictureLibrary.current
        val context = LocalContext.current
        val held = remember(cover?.request?.let { filePath(it.url) }) { HeldPicture<ImageRequest>() }
        val drawn = cover?.request?.let {
            held.of(Ask(it.asked(), tokenless)) { ask -> pictureRequest(context, library, ask.asked, held::newest).build() }
        }
        var coverFailed by remember(drawn?.first) { mutableStateOf(false) }
        val square = Modifier.weight(1f, fill = false).widthIn(max = 280.dp).aspectRatio(1f).clip(RoundedCornerShape(16.dp))
        if (drawn != null && !coverFailed) {
            key(drawn.first) {
                AsyncImage(
                    drawn.second,
                    null,
                    square,
                    contentScale = ContentScale.Crop,
                    onSuccess = { held.shown = true },
                    onError = { coverFailed = true },
                )
            }
        } else {
            Box(square.background(MaterialTheme.colorScheme.surfaceContainerHigh), contentAlignment = Alignment.Center) {
                @DrawableRes val icon = if (noPicture) R.drawable.videocam_off else R.drawable.music_note
                Icon(painterResource(icon), null, Modifier.size(96.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Text(
            title,
            Modifier.padding(top = 24.dp),
            style = MaterialTheme.typography.titleLarge,
            textAlign = TextAlign.Center,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        if (noPicture) {
            Text(
                stringResource(R.string.viewer_no_picture),
                Modifier.padding(top = 4.dp),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
            )
        }
        if (!description.isNullOrBlank()) {
            Text(
                description,
                Modifier.padding(top = 8.dp),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** What a sound's page leaves at its bottom for the buttons and the seek row. */
private val CONTROLS_ROOM = 152.dp

/**
 * The controls over a video or a sound: for a video the play button in the middle with back and
 * forward either side and the seek row at the bottom, Turn at its end when [turn] is given; for
 * a sound the three buttons above the seek row. [shown] fades a video's away (a sound's stay).
 * Dragging the slider moves the time with the thumb and seeks where it is let go; [onSeeking]
 * says while it is held.
 * The ring of a wait for the stream circles the play button, or stands alone in the middle while
 * a video's controls are hidden.
 */
@Composable
fun BoxScope.PlaybackControls(
    state: PlayerState,
    video: Boolean,
    shown: Boolean,
    ring: Boolean,
    lengthMs: Long?,
    turn: (() -> Unit)?,
    onSeeking: (Boolean) -> Unit,
) {
    val player = state.player
    var dragging by remember { mutableStateOf<Float?>(null) }
    val duration = state.durationMs.takeIf { it != C.TIME_UNSET && it > 0 } ?: lengthMs ?: 0L
    val buttons: @Composable () -> Unit = {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(24.dp)) {
            FilledTonalIconButton({ player.seekBack() }, Modifier.size(40.dp)) {
                Icon(painterResource(R.drawable.replay_10), stringResource(R.string.viewer_back_10))
            }
            Box(contentAlignment = Alignment.Center) {
                if (ring) CircularProgressIndicator(Modifier.size(72.dp))
                FilledIconButton({ player.togglePlay() }, Modifier.size(56.dp)) {
                    val (icon, says) = when {
                        state.ended -> R.drawable.replay to R.string.viewer_play_again
                        state.playWhenReady -> R.drawable.pause to R.string.viewer_pause
                        else -> R.drawable.play_arrow to R.string.viewer_play
                    }
                    Icon(painterResource(icon), stringResource(says), Modifier.size(32.dp))
                }
            }
            FilledTonalIconButton({ player.seekForward() }, Modifier.size(40.dp)) {
                Icon(painterResource(R.drawable.forward_10), stringResource(R.string.viewer_forward_10))
            }
        }
    }
    if (video && ring && !shown) CircularProgressIndicator(Modifier.align(Alignment.Center).size(72.dp))
    AnimatedVisibility(shown || !video, Modifier.fillMaxSize(), enter = fadeIn(), exit = fadeOut()) {
        Box(Modifier.fillMaxSize()) {
            if (video) Box(Modifier.align(Alignment.Center)) { buttons() }
            Column(
                Modifier
                    .align(Alignment.BottomCenter)
                    .fillMaxWidth()
                    .background(Brush.verticalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = 0.6f))))
                    .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal))
                    .padding(horizontal = 16.dp, vertical = 8.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                if (!video) {
                    buttons()
                    Spacer(Modifier.size(16.dp))
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    val position = dragging?.toLong() ?: state.positionMs
                    Text(timeText(position), style = MaterialTheme.typography.labelLarge)
                    Slider(
                        value = position.coerceIn(0L, duration.coerceAtLeast(0L)).toFloat(),
                        // The time follows the thumb; the player seeks once, where it is let go.
                        onValueChange = {
                            if (dragging == null) onSeeking(true)
                            dragging = it
                        },
                        onValueChangeFinished = {
                            dragging?.let { player.seekTo(it.toLong()) }
                            dragging = null
                            onSeeking(false)
                        },
                        valueRange = 0f..duration.coerceAtLeast(1L).toFloat(),
                        enabled = duration > 0,
                        modifier = Modifier.weight(1f).padding(horizontal = 12.dp),
                    )
                    Text(timeText(duration), style = MaterialTheme.typography.labelLarge)
                    if (turn != null) {
                        IconButton(turn, Modifier.padding(start = 4.dp)) {
                            Icon(painterResource(R.drawable.screen_rotation), stringResource(R.string.viewer_turn))
                        }
                    }
                }
            }
        }
    }
}

/** Which submenu of the More menu is open. */
enum class Submenu { Subtitles, Speed, AudioTrack }

/** What choosing in the menu's playback rows does. */
class PlaybackChoices(
    val onSubtitles: (TrackRef?) -> Unit,
    val onSpeed: (Float) -> Unit,
    val onAudio: (TrackRef) -> Unit,
    val onRepeat: (Boolean) -> Unit,
)

/**
 * The More menu's playback rows ([playbackMenu]): Subtitles, Speed, Audio track, each showing
 * what is in force and opening its choices in the same menu, and Repeat with its tick. With
 * [open] a submenu, its choices under a first row that goes back. Choosing closes the menu.
 */
@Composable
fun ColumnScope.PlaybackMenuItems(
    menu: PlaybackMenu,
    open: Submenu?,
    onOpen: (Submenu?) -> Unit,
    choices: PlaybackChoices,
    close: () -> Unit,
) {
    when (open) {
        null -> {
            menu.subtitles?.let { s ->
                SubmenuRow(R.string.viewer_subtitles, s.current?.label ?: ChoiceLabel.Off) { onOpen(Submenu.Subtitles) }
            }
            SubmenuRow(R.string.viewer_speed, menu.speedNow) { onOpen(Submenu.Speed) }
            menu.audio?.let { a ->
                SubmenuRow(R.string.viewer_audio_track, a.current?.label) { onOpen(Submenu.AudioTrack) }
            }
            DropdownMenuItem(
                text = { Text(stringResource(R.string.viewer_repeat)) },
                trailingIcon = if (menu.repeat) ({ Icon(painterResource(R.drawable.check), null) }) else null,
                onClick = {
                    choices.onRepeat(!menu.repeat)
                    close()
                },
            )
        }
        Submenu.Subtitles -> menu.subtitles?.let { ChoiceRows(R.string.viewer_subtitles, it, onOpen, close, choices.onSubtitles) }
        Submenu.Speed -> ChoiceRows(R.string.viewer_speed, menu.speed, onOpen, close, choices.onSpeed)
        Submenu.AudioTrack -> menu.audio?.let { ChoiceRows(R.string.viewer_audio_track, it, onOpen, close, choices.onAudio) }
    }
}

@Composable
private fun SubmenuRow(name: Int, now: ChoiceLabel?, onClick: () -> Unit) {
    DropdownMenuItem(
        text = {
            Column {
                Text(stringResource(name))
                if (now != null) {
                    Text(labelText(now), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        },
        trailingIcon = { Icon(painterResource(R.drawable.chevron_right), null) },
        onClick = onClick,
    )
}

@Composable
private fun <T> ChoiceRows(name: Int, choices: Choices<T>, onOpen: (Submenu?) -> Unit, close: () -> Unit, choose: (T) -> Unit) {
    DropdownMenuItem(
        text = { Text(stringResource(name)) },
        leadingIcon = { Icon(painterResource(R.drawable.arrow_back), stringResource(R.string.back)) },
        onClick = { onOpen(null) },
    )
    for (choice in choices.choices) {
        DropdownMenuItem(
            text = { Text(labelText(choice.label)) },
            leadingIcon = {
                if (choice.inForce) Icon(painterResource(R.drawable.check), null) else Spacer(Modifier.size(24.dp))
            },
            onClick = {
                choose(choice.value)
                close()
            },
        )
    }
}

@Composable
private fun labelText(label: ChoiceLabel): String = when (label) {
    is ChoiceLabel.Text -> label.text
    is ChoiceLabel.Track -> stringResource(R.string.viewer_track, label.number)
    ChoiceLabel.Off -> stringResource(R.string.viewer_subtitles_off)
    ChoiceLabel.Normal -> stringResource(R.string.viewer_speed_normal)
    is ChoiceLabel.Speed -> stringResource(R.string.viewer_speed_value, label.speed)
}

/** The ring over a wait for the stream: shown once it has lasted more than a second ([ringShown]). */
@Composable
fun rememberWaitRing(waiting: Boolean): Boolean {
    var since by remember { mutableStateOf<Long?>(null) }
    var ring by remember { mutableStateOf(false) }
    LaunchedEffect(waiting) {
        since = if (waiting) nowMs() else null
        ring = false
        val from = since ?: return@LaunchedEffect
        while (!ringShown(from, nowMs())) delay(from + RING_AFTER_MS + 1 - nowMs())
        ring = true
    }
    return ring && waiting
}
