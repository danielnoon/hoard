// Playing a video or a sound in the viewer: what plays, what a failure means, the controls'
// rules, who reaches the player's session and what the media controls show, and the menu's
// model, with no Android or Media3 types so host tests run them (Media3's error codes, MIME types
// and player commands are constants, copied in at compile time)
// (docs/design/android-screens.md, "Video", "Sound", "The menu", "The viewer's states" and
// "Playing with Hoard out of sight").
package dev.beaw.hoard.ui.viewer

import java.io.IOException
import java.io.InterruptedIOException
import androidx.media3.common.C
import androidx.media3.common.MediaMetadata
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import dev.beaw.hoard.ui.filePath
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.ItemKind
import dev.beaw.hoard.core.LibrariesState
import dev.beaw.hoard.core.ShellState
import dev.beaw.hoard.flows.libraries
import dev.beaw.hoard.flows.states
import java.text.NumberFormat
import java.util.Locale
import kotlin.math.abs
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlin.math.roundToInt
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged

/** How far a double tap or the round buttons go back or forward, in milliseconds. */
const val SEEK_STEP_MS = 10_000L

/** How long the controls of a video that plays stay after the last touch, in milliseconds. */
const val CONTROLS_HIDE_MS = 3_000L

/** A subtitle attachment for the player: where it is, the core's headers for it, its type, and its name in the menu. */
data class SubtitleSource(val url: String, val headers: List<Pair<String, String>>, val mimeType: String?, val label: String?)

/**
 * What the player is to play for the item shown. [id] differs for another item and for each
 * Try again, so the player is set anew only then; [headers] are the core's, sent with every
 * request for the file and its subtitles.
 */
data class PlayRequest(
    val id: String,
    val itemId: String,
    val url: String,
    val headers: List<Pair<String, String>>,
    val mimeType: String?,
    val subtitles: List<SubtitleSource>,
)

/** What the player plays for [view]: a video's or a sound's file, else nothing. */
fun playRequest(view: ViewerView): PlayRequest? {
    val file = when (val page = view.page) {
        is ViewerPage.Video -> page.file
        is ViewerPage.Sound -> page.file
        is ViewerPage.SoundOfVideo -> page.file
        else -> return null
    }
    val item = view.state.item ?: return null
    return PlayRequest(
        id = "${item.id}#${view.attempt}",
        itemId = item.id,
        url = file.request.url,
        headers = file.request.headers.map { it.name to it.value },
        mimeType = file.mediaType,
        subtitles = item.subtitles.map {
            SubtitleSource(it.request.url, it.request.headers.map { h -> h.name to h.value }, subtitleType(it.mediaType, it.fileName), it.fileName)
        },
    )
}

/** The subtitle types Media3 reads from a file of their own. */
private val SIDE_SUBTITLE_TYPES = setOf(MimeTypes.APPLICATION_SUBRIP, MimeTypes.TEXT_VTT, MimeTypes.TEXT_SSA, MimeTypes.APPLICATION_TTML)

/**
 * A subtitle attachment's type: the library's when Media3 reads it, else told from the file's
 * name (a library may say `text/plain` or `application/octet-stream`); null when neither says.
 */
fun subtitleType(mediaType: String?, fileName: String?): String? {
    if (mediaType in SIDE_SUBTITLE_TYPES) return mediaType
    return when (fileName?.substringAfterLast('.', "")?.lowercase()) {
        "srt" -> MimeTypes.APPLICATION_SUBRIP
        "vtt" -> MimeTypes.TEXT_VTT
        "ass", "ssa" -> MimeTypes.TEXT_SSA
        "ttml", "dfxp" -> MimeTypes.APPLICATION_TTML
        else -> null
    }
}

/** What the player is to send: the address and headers set last for a file. */
data class PlayedFile(val url: String, val headers: Map<String, String>) {
    /** Whether it carries the device's token: the core gives it without while an address is being chosen. */
    val authorized get() = headers.keys.any { it.equals("authorization", ignoreCase = true) }
}

/**
 * The files the player may fetch: the file and the subtitle attachments of the item set last,
 * each by the path of its URL, with the address and headers the core gave last. They live in
 * the app's process only, never in a media item, so no controller sees the core's headers, and
 * a file not here is not fetched. Set and updated on the main thread, read on the player's
 * loading threads, which wait up to [wait] for a file that has no token yet.
 */
class PlaybackFiles(private val wait: Duration = 10.seconds) {
    private val lock = ReentrantLock()
    private val changed = lock.newCondition()
    private var id: String? = null
    private var made: PlayRequest? = null
    private var owner: Any? = null
    private var files: Map<String, PlayedFile> = emptyMap()

    /** What [request] may fetch, in place of what was set before; null: nothing. */
    fun set(request: PlayRequest?, by: Any? = null, now: PlayRequest? = request) = lock.withLock {
        id = request?.id
        made = request
        owner = by
        files = now?.let(::filesOf).orEmpty()
        changed.signalAll()
    }

    /** Whether the file [url] names is one of those set, with or without a token. */
    fun holds(url: String): Boolean = lock.withLock { filePath(url) in files }

    /** The request the player's item was made from when it is [request]'s, else [request]. */
    fun itemRequest(request: PlayRequest): PlayRequest = lock.withLock { made?.takeIf { it.id == request.id } ?: request }

    /**
     * What the viewer [by] shows now to play, null when that is nothing. For the item set, its
     * newer addresses and headers; anything else from the viewer that [set] the files empties
     * them (its item is trashed or gone, or it shows another), until that viewer shows the item
     * again. What another viewer shows never empties them: a covered one is behind the one
     * that set them.
     */
    fun follow(by: Any, request: PlayRequest?) = lock.withLock {
        val same = id != null && request?.id == id
        files = when {
            same && (files.isNotEmpty() || by === owner) -> filesOf(request!!)
            !same && by === owner -> emptyMap()
            else -> return@withLock
        }
        changed.signalAll()
    }

    /**
     * Where to fetch [url] from, with what headers; null when the player may not fetch it, or
     * no token came for it in [wait]. While the core has no address in use it waits for one,
     * and ends at once, with [InterruptedException], when the thread is interrupted.
     */
    fun fileFor(url: String): PlayedFile? = lock.withLock {
        val path = filePath(url)
        var left = wait.inWholeNanoseconds
        var file = files[path]
        while (file != null && !file.authorized) {
            if (left <= 0) return null
            left = changed.awaitNanos(left)
            file = files[path]
        }
        file
    }
}

/**
 * What the player's data source sends for [url]: the address and the core's headers set for
 * that file, waiting for the token ([PlaybackFiles.fileFor]). A file not set, or one with no
 * address within the wait, is refused.
 */
fun playedFile(files: PlaybackFiles, url: String): PlayedFile {
    val file = try {
        files.fileFor(url)
    } catch (e: InterruptedException) {
        Thread.currentThread().interrupt()
        throw InterruptedIOException()
    }
    return file ?: throw IOException("Not a file the viewer set, or no address for it")
}

/** Each file [request] fetches, by its path; a header named twice is joined, as HTTP allows for a list. */
fun filesOf(request: PlayRequest): Map<String, PlayedFile> =
    (listOf(request.url to request.headers) + request.subtitles.map { it.url to it.headers })
        .associate { (url, headers) ->
            filePath(url) to PlayedFile(url, headers.groupBy({ it.first }, { it.second }).mapValues { it.value.joinToString(", ") })
        }

/** What a controller of the player's session may do ([controllerAccess]). */
enum class ControllerAccess {
    /** The app's own Media3 controllers: the viewer's, and the media notification's. */
    App,

    /** A controller through the platform session (Bluetooth, a car, the lock screen, an app with the token): [PLATFORM_COMMANDS]. */
    PlayPauseSeek,

    Refused,
}

/**
 * Who reaches the player's session, which is exported (docs/design/android-screens.md, "Playing
 * with Hoard out of sight"): a Media3 controller only from the app's package under its user id; a
 * controller through the platform session ([platform], Media3's controller version 0), whatever
 * its package, may play, pause and seek; anything else is refused.
 */
fun controllerAccess(packageName: String, uid: Int, platform: Boolean, ownPackage: String, ownUid: Int): ControllerAccess = when {
    platform -> ControllerAccess.PlayPauseSeek
    packageName == ownPackage && uid == ownUid -> ControllerAccess.App
    else -> ControllerAccess.Refused
}

/**
 * The player commands of a controller through the platform session, and of the media
 * notification's controller, from which the platform session's actions are made: play and pause,
 * ten seconds back and forward, the seek bar, the current item's title and metadata, and stop.
 * Nothing that sets, adds or replaces an item (so no controller can point the player at a URL),
 * no queue (`COMMAND_GET_TIMELINE`, so the platform session publishes none), no next or previous.
 */
val PLATFORM_COMMANDS: Set<Int> = setOf(
    Player.COMMAND_PLAY_PAUSE,
    Player.COMMAND_SEEK_BACK,
    Player.COMMAND_SEEK_FORWARD,
    Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM,
    Player.COMMAND_GET_CURRENT_MEDIA_ITEM,
    Player.COMMAND_GET_METADATA,
    Player.COMMAND_STOP,
)

/** Where the media controls' picture is fetched from, by the app, with the core's [headers] for it. */
data class ArtworkSource(val url: String, val headers: List<Pair<String, String>>)

/**
 * What the media controls show of the item playing, and all the platform session publishes of it:
 * its [title], the [library]'s name beneath, whether it is a [video] or a sound, and the picture
 * the app fetches for it ([artwork]), handed over as bytes.
 */
data class NowPlaying(val title: String, val library: String, val video: Boolean, val artwork: ArtworkSource?)

/**
 * All a media item for the session holds outside its local configuration, so all that anyone
 * holding the session's token can read of it (docs/decisions/0069; rules 1 and 2 of
 * [mediaItemOf]): the request's id (an item's id and attempt), and of [NowPlaying] the title,
 * the library's name as the artist (none while it is not known), and the media type.
 */
data class PublicItem(val mediaId: String, val title: String?, val artist: String?, val mediaType: Int?)

/** What a media item for [request] shows anyone, with [nowPlaying]'s text when there is one. */
fun publicItemOf(request: PlayRequest, nowPlaying: NowPlaying?): PublicItem = PublicItem(
    mediaId = request.id,
    title = nowPlaying?.title,
    artist = nowPlaying?.library?.takeIf { it.isNotEmpty() },
    mediaType = when (nowPlaying?.video) {
        true -> MediaMetadata.MEDIA_TYPE_VIDEO
        false -> MediaMetadata.MEDIA_TYPE_MUSIC
        null -> null
    },
)

/**
 * What the media controls show for [view] in [library]: for a page that plays, its title, and a
 * sound's cover attachment or else the item's 512-pixel thumbnail; null for a page that does not.
 */
fun nowPlayingOf(view: ViewerView, library: String): NowPlaying? {
    val page = view.page
    if (page !is ViewerPage.Video && page !is ViewerPage.Sound && page !is ViewerPage.SoundOfVideo) return null
    val item = view.state.item ?: return null
    val request = (page as? ViewerPage.Sound)?.cover?.request ?: item.thumbnail?.large
    val artwork = request?.let { r -> ArtworkSource(r.url, r.headers.map { it.name to it.value }) }
    return NowPlaying(view.title, library, item.kind == ItemKind.VIDEO, artwork)
}

/**
 * The name of [library] beneath the title in the media controls, as the library's frame shows it:
 * the server's once read (the shell's, while it shows that library), else the entry's; empty for a
 * library no longer paired.
 */
fun libraryName(libraries: LibrariesState, shell: ShellState, library: String): String {
    val entry = libraries.libraries.firstOrNull { it.id == library } ?: return ""
    return shell.name.takeIf { shell.library == library }.orEmpty().ifEmpty { entry.name }
}

/** [library]'s name ([libraryName]) as it changes, the current one first. */
fun HoardCore.libraryNames(library: String): Flow<String> =
    combine(shell().states(), libraries()) { s, l -> libraryName(l, s, library) }.distinctUntilChanged()

/** The longest side of the media controls' picture, whatever the session allows. */
const val ARTWORK_MAX_PX = 512

/**
 * The size of a [width] × [height] picture for the media controls: its long side fitted to the
 * session's [limit] and at most [ARTWORK_MAX_PX], never enlarged, never a side under one pixel.
 */
fun artworkScale(width: Int, height: Int, limit: Int): Pair<Int, Int> {
    val target = minOf(limit, ARTWORK_MAX_PX)
    val long = maxOf(width, height)
    if (long <= target) return width to height
    val scale = target.toDouble() / long
    return (width * scale).roundToInt().coerceAtLeast(1) to (height * scale).roundToInt().coerceAtLeast(1)
}

/**
 * Whether the choices made for the item playing (speed, tracks) stay for [next]: on Try again of
 * the same item; another item starts afresh.
 */
fun keepsChoices(previousItemId: String?, next: PlayRequest): Boolean = previousItemId == next.itemId

/** How a viewer sets an item on the player: keeping the choices made for it, and playing or not. */
data class Setting(val keepChoices: Boolean, val play: Boolean)

/**
 * What a viewer set the player to last. Try again keeps the choices made for the item
 * ([keepsChoices]). Setting the same request again means another viewer replaced it meanwhile,
 * so it waits paused at its start; anything else plays, and so does whatever the viewer sets
 * after it cleared the player itself (it moved to an item that does not play).
 */
class LastSet {
    private var last: PlayRequest? = null
    private var cleared = false

    fun set(request: PlayRequest): Setting {
        val setting = Setting(keepsChoices(last?.itemId, request), play = cleared || last?.id != request.id)
        last = request
        cleared = false
        return setting
    }

    /** The viewer cleared the player. */
    fun clear() {
        cleared = true
    }
}

/** What went wrong with a video or a sound, as far as its page is concerned. */
sealed interface PlayFailure {
    /** Nothing in the file can be decoded here; [format] names what it uses, when known. */
    data class CannotPlay(val format: String?) : PlayFailure

    /** A decoder this device has failed on this file; [format] names what it uses, when known. */
    data class CannotDecode(val format: String?) : PlayFailure

    /** A video whose picture cannot be decoded here and whose sound can: it plays as a sound. */
    data object NoPicture : PlayFailure

    /** The stream failed: it can be tried again. */
    data object Stream : PlayFailure
}

/** What the player reported, read from Media3's error code. */
sealed interface PlayError {
    /**
     * A decoder could not be made or does not take the format, or ([whileDecoding]) failed on
     * the file; [mime] is the format's, when known.
     */
    data class Decoder(val mime: String?, val whileDecoding: Boolean) : PlayError

    /** No extractor reads the file. */
    data object Unsupported : PlayError

    /** Anything else: the stream, the network, the library's answer. */
    data object Stream : PlayError
}

enum class TrackType { Video, Audio, Text, Other }

/** One of the file's tracks as the player reports it, [group] and [index] naming it there. */
data class TrackInfo(
    val type: TrackType,
    val group: Int,
    val index: Int,
    val mime: String?,
    /** Whether this device has a decoder for it. */
    val supported: Boolean,
    val selected: Boolean = false,
    val language: String? = null,
    val label: String? = null,
)

/**
 * What a player's [error] or the file's [tracks] mean for a [video] or a sound: null while it
 * plays. The tracks are read only once [settled]. A decoder that fails names its format; a video whose picture has no decoder plays as a
 * sound when its sound has one; a file of which nothing decodes names the first format it cannot
 * play; any other error can be tried again.
 */
fun failureOf(video: Boolean, error: PlayError?, tracks: List<TrackInfo>, settled: Boolean = true): PlayFailure? {
    when (error) {
        is PlayError.Decoder -> return formatName(error.mime).let {
            if (error.whileDecoding) PlayFailure.CannotDecode(it) else PlayFailure.CannotPlay(it)
        }
        PlayError.Unsupported -> return PlayFailure.CannotPlay(null)
        PlayError.Stream -> return PlayFailure.Stream
        null -> Unit
    }
    // Until the item set is ready (or has ended), the tracks may still be the item before's.
    if (!settled) return null
    val videos = tracks.filter { it.type == TrackType.Video }
    val audios = tracks.filter { it.type == TrackType.Audio }
    val audioPlays = audios.any { it.supported }
    if (video && videos.isNotEmpty() && videos.none { it.supported }) {
        return if (audioPlays) PlayFailure.NoPicture else PlayFailure.CannotPlay(formatName(videos.first().mime))
    }
    val picture = video && videos.isNotEmpty()
    if (!picture && audios.isNotEmpty() && !audioPlays) return PlayFailure.CannotPlay(formatName(audios.first().mime))
    return null
}

/**
 * What Media3's error code means ([failureOf]): a decoder that could not start or does not take
 * the format, or that failed on the file, with the format read from [message] or else [fallbackMime]; a file no extractor
 * reads; anything else is the stream's.
 */
fun playErrorOf(code: Int, message: String?, fallbackMime: String?): PlayError = when (code) {
    PlaybackException.ERROR_CODE_DECODER_INIT_FAILED,
    PlaybackException.ERROR_CODE_DECODER_QUERY_FAILED,
    PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED,
    PlaybackException.ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES,
    -> PlayError.Decoder(decoderMimeOf(message) ?: fallbackMime, whileDecoding = false)
    PlaybackException.ERROR_CODE_DECODING_FAILED -> PlayError.Decoder(decoderMimeOf(message) ?: fallbackMime, whileDecoding = true)
    PlaybackException.ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED -> PlayError.Unsupported
    else -> PlayError.Stream
}

/**
 * The format a renderer failed on reads `Format(id, label, container type, sample type, codecs,
 * bitrate, language, [width, …` in Media3's error message, which a `MediaController` carries over
 * where the error's own fields do not come. A label may hold commas, so the sample type is the
 * one the fields after it fit: codecs (no spaces), a bitrate, a language, then `[` and a width.
 */
private val FAILED_FORMAT = Regex("""format=Format\((.*?), ([^, ]*), ([^ ]*), (-?\d+), ([^,\[]*), \[(-?\d+), """)

/** The type of the format a renderer failed on, from Media3's error message; null when it names none. */
fun decoderMimeOf(message: String?): String? {
    val format = FAILED_FORMAT.find(message ?: return null) ?: return null
    return format.groupValues[2].takeIf { "/" in it }
}

/** A format's name from its type as Media3 reports it, for "It uses AV1…"; null when not known. */
fun formatName(mime: String?): String? = when (mime) {
    "video/av01" -> "AV1"
    "video/hevc" -> "HEVC"
    "video/avc" -> "H.264"
    "video/x-vnd.on2.vp9" -> "VP9"
    "video/x-vnd.on2.vp8" -> "VP8"
    "video/mpeg2" -> "MPEG-2"
    "video/mpeg" -> "MPEG-1"
    "video/mp4v-es" -> "MPEG-4"
    "video/3gpp" -> "H.263"
    "video/divx" -> "DivX"
    "video/dolby-vision" -> "Dolby Vision"
    "video/apv" -> "APV"
    "audio/opus" -> "Opus"
    "audio/flac" -> "FLAC"
    "audio/ac3" -> "AC-3"
    "audio/eac3", "audio/eac3-joc" -> "E-AC-3"
    "audio/ac4" -> "AC-4"
    "audio/true-hd" -> "TrueHD"
    "audio/vnd.dts" -> "DTS"
    "audio/vnd.dts.hd", "audio/vnd.dts.hd;profile=lbr" -> "DTS-HD"
    "audio/vnd.dts.uhd;profile=p2" -> "DTS:X"
    "audio/mp4a-latm" -> "AAC"
    "audio/mpeg" -> "MP3"
    "audio/mpeg-L1" -> "MP1"
    "audio/mpeg-L2" -> "MP2"
    "audio/vorbis" -> "Vorbis"
    "audio/alac" -> "ALAC"
    "audio/3gpp" -> "AMR"
    "audio/amr-wb" -> "AMR-WB"
    "audio/mha1", "audio/mhm1" -> "MPEG-H"
    "audio/iamf" -> "IAMF"
    else -> null
}

/**
 * Whether a video's title bar and controls stay shown [sinceTouchMs] after the last touch: while
 * it plays they hide after [CONTROLS_HIDE_MS]; paused, under a menu or with the slider held they
 * stay.
 */
fun controlsShown(playing: Boolean, menuOpen: Boolean, seeking: Boolean, sinceTouchMs: Long): Boolean =
    !playing || menuOpen || seeking || sinceTouchMs < CONTROLS_HIDE_MS

/** Whether a wait for the stream since [waitingSinceMs] (null: none) shows the ring at [nowMs]: more than a second. */
fun ringShown(waitingSinceMs: Long?, nowMs: Long): Boolean =
    waitingSinceMs != null && nowMs - waitingSinceMs > RING_AFTER_MS

/** A time in the seek row: "1:05", or "1:02:03" with hours. */
fun timeText(ms: Long): String {
    val total = ms.coerceAtLeast(0) / 1000
    val hours = total / 3600
    val minutes = total / 60 % 60
    val seconds = total % 60
    return if (hours > 0) {
        "%d:%02d:%02d".format(Locale.ROOT, hours, minutes, seconds)
    } else {
        "%d:%02d".format(Locale.ROOT, minutes, seconds)
    }
}

/** The seek row's times in milliseconds: the time played, the total it reads, and where the slider ends. */
data class SeekTimes(val played: Long, val total: Long, val range: Long)

/**
 * The seek row at [positionMs]. The total is the library's measured length, [libraryMs], so that a
 * file has one length wherever it is shown, else the player's, [playerMs] ([C.TIME_UNSET] while it
 * has none); the time played is held to it. A library length of 0 counts as none. The slider ends where the player does, or at the
 * library's length until the player has one.
 */
fun seekTimes(positionMs: Long, libraryMs: Long?, playerMs: Long): SeekTimes {
    val player = playerMs.takeIf { it != C.TIME_UNSET && it > 0 }
    val total = libraryMs?.takeIf { it > 0 } ?: player ?: 0L
    val played = if (total > 0) positionMs.coerceAtMost(total) else positionMs
    return SeekTimes(played, total, player ?: total)
}

/** Where a double tap at [x] on a video [width] wide goes: back on the start half, forward on the end half. */
fun doubleTapSeek(x: Float, width: Float, rtl: Boolean): Long {
    val startHalf = if (rtl) x >= width / 2f else x < width / 2f
    return if (startHalf) -SEEK_STEP_MS else SEEK_STEP_MS
}

/**
 * Whether Turn is offered: on a video, where Android turns the screen for an app. It does not
 * in a window that shares the screen, nor from 600 dp smallest width, where Android 16 and
 * later ignore an app's orientation.
 */
fun turnOffered(video: Boolean, inMultiWindow: Boolean, smallestWidthDp: Int): Boolean =
    video && !inMultiWindow && smallestWidthDp < 600

/** Which way up the screen is. */
enum class Orientation { Upright, Side }

/** Where Turn puts the screen: upright to its side, its side to upright. */
fun turnedOrientation(current: Orientation): Orientation = when (current) {
    Orientation.Upright -> Orientation.Side
    Orientation.Side -> Orientation.Upright
}

// --- The menu ---

/** A track to choose, by its place in the player's tracks. */
data class TrackRef(val group: Int, val index: Int)

/** What a choice in the menu says; the screen words it from the catalog. */
sealed interface ChoiceLabel {
    /** A language's name or a track's own name. */
    data class Text(val text: String) : ChoiceLabel

    /** "Track 3", for a track with no language or name, counted from 1 in its list. */
    data class Track(val number: Int) : ChoiceLabel

    data object Off : ChoiceLabel

    data object Normal : ChoiceLabel

    /** "1.5×", the number already in the locale's form. */
    data class Speed(val speed: String) : ChoiceLabel
}

data class Choice<T>(val label: ChoiceLabel, val value: T, val inForce: Boolean)

/** A submenu's choices; [current] is the one in force, ticked. */
data class Choices<T>(val choices: List<Choice<T>>) {
    val current: Choice<T>? get() = choices.firstOrNull { it.inForce }
}

/**
 * The menu's playback rows: Subtitles when the file has any (Off first, null as its value),
 * Speed, Audio track when the file has more than one, and Repeat. [speedNow] is what the Speed
 * row shows.
 */
data class PlaybackMenu(
    val subtitles: Choices<TrackRef?>?,
    val speed: Choices<Float>,
    val speedNow: ChoiceLabel,
    val audio: Choices<TrackRef>?,
    val repeat: Boolean,
)

/**
 * The subtitle formats the viewer draws, as text: a bitmap one (PGS, VobSub, DVB) or one not
 * known is not offered. A track's type is its own, not Media3's parsed cues'.
 */
val DRAWN_SUBTITLES = setOf(
    MimeTypes.APPLICATION_SUBRIP,
    MimeTypes.TEXT_VTT,
    MimeTypes.TEXT_SSA,
    MimeTypes.APPLICATION_TTML,
    MimeTypes.APPLICATION_MP4VTT,
    MimeTypes.APPLICATION_TX3G,
    MimeTypes.APPLICATION_CEA608,
    MimeTypes.APPLICATION_CEA708,
    MimeTypes.APPLICATION_MP4CEA608,
)

/** The speeds offered, Normal among them. */
val SPEEDS = listOf(0.5f, 0.75f, 1f, 1.25f, 1.5f, 2f)

/**
 * The menu for a file of [tracks] at [speed] with [repeat] on or off, named in [locale]. A
 * subtitle attachment is among the tracks, since the player loads it as one. A track this device
 * cannot decode, or a subtitle the viewer does not draw, is not offered.
 */
fun playbackMenu(tracks: List<TrackInfo>, speed: Float, repeat: Boolean, locale: Locale): PlaybackMenu {
    val texts = tracks.filter { it.type == TrackType.Text && it.supported && it.mime in DRAWN_SUBTITLES }
    val audios = tracks.filter { it.type == TrackType.Audio && it.supported }
    val subtitles = if (texts.isEmpty()) {
        null
    } else {
        Choices(
            listOf(Choice<TrackRef?>(ChoiceLabel.Off, null, texts.none { it.selected })) +
                texts.mapIndexed { i, t -> Choice<TrackRef?>(trackLabel(t, i, locale), TrackRef(t.group, t.index), t.selected) },
        )
    }
    val audio = if (audios.size < 2) {
        null
    } else {
        Choices(audios.mapIndexed { i, t -> Choice(trackLabel(t, i, locale), TrackRef(t.group, t.index), t.selected) })
    }
    val speeds = Choices(SPEEDS.map { Choice(speedLabel(it, locale), it, abs(it - speed) < 0.001f) })
    return PlaybackMenu(subtitles, speeds, speedLabel(speed, locale), audio, repeat)
}

private fun speedLabel(speed: Float, locale: Locale): ChoiceLabel {
    if (abs(speed - 1f) < 0.001f) return ChoiceLabel.Normal
    val format = NumberFormat.getInstance(locale).apply {
        minimumFractionDigits = 0
        maximumFractionDigits = 2
    }
    return ChoiceLabel.Speed(format.format(speed.toDouble()))
}

/** A track by its language in [locale], else its own name, else its number in its list. */
private fun trackLabel(track: TrackInfo, index: Int, locale: Locale): ChoiceLabel {
    val language = track.language?.takeIf { it.isNotBlank() && it != "und" }
        ?.let { Locale.forLanguageTag(it).getDisplayName(locale) }
        ?.takeIf { it.isNotBlank() }
    if (language != null) return ChoiceLabel.Text(language)
    track.label?.takeIf { it.isNotBlank() }?.let { return ChoiceLabel.Text(it) }
    return ChoiceLabel.Track(index + 1)
}
