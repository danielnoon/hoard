// Playing a video or a sound in the viewer: what plays, what a failure means, the controls'
// rules and the menu's model, with no Android or Media3 types so host tests run them
// (docs/design/android-screens.md, "Video", "Sound", "The menu" and "The viewer's states").
package dev.beaw.hoard.ui.viewer

import java.text.NumberFormat
import java.util.Locale
import kotlin.math.abs

/** How far a double tap or the round buttons go back or forward, in milliseconds. */
const val SEEK_STEP_MS = 10_000L

/** How long the controls of a video that plays stay after the last touch, in milliseconds. */
const val CONTROLS_HIDE_MS = 3_000L

/** A subtitle attachment for the player: where it is, its type, and its name in the menu. */
data class SubtitleSource(val url: String, val mimeType: String?, val label: String?)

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
        subtitles = item.subtitles.map { SubtitleSource(it.request.url, subtitleType(it.mediaType, it.fileName), it.fileName) },
    )
}

/** A subtitle attachment's type: the library's, else told from the file's name; null when neither says. */
fun subtitleType(mediaType: String?, fileName: String?): String? {
    if (mediaType != null) return mediaType
    return when (fileName?.substringAfterLast('.', "")?.lowercase()) {
        "srt" -> "application/x-subrip"
        "vtt" -> "text/vtt"
        "ass", "ssa" -> "text/x-ssa"
        "ttml", "dfxp" -> "application/ttml+xml"
        else -> null
    }
}

/** What went wrong with a video or a sound, as far as its page is concerned. */
sealed interface PlayFailure {
    /** Nothing in the file can be decoded here; [format] names what it uses, when known. */
    data class CannotPlay(val format: String?) : PlayFailure

    /** A video whose picture cannot be decoded here and whose sound can: it plays as a sound. */
    data object NoPicture : PlayFailure

    /** The stream failed: it can be tried again. */
    data object Stream : PlayFailure
}

/** What the player reported, read from Media3's error code. */
sealed interface PlayError {
    /** A decoder could not be made or could not decode; [mime] is the format's, when known. */
    data class Decoder(val mime: String?) : PlayError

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
 * plays. A decoder that fails names its format; a video whose picture has no decoder plays as a
 * sound when its sound has one; a file of which nothing decodes names the first format it cannot
 * play; any other error can be tried again.
 */
fun failureOf(video: Boolean, error: PlayError?, tracks: List<TrackInfo>): PlayFailure? {
    when (error) {
        is PlayError.Decoder -> return PlayFailure.CannotPlay(formatName(error.mime))
        PlayError.Unsupported -> return PlayFailure.CannotPlay(null)
        PlayError.Stream -> return PlayFailure.Stream
        null -> Unit
    }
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
 * The type of the format a renderer failed on, from the message of Media3's error: its
 * `Format(id, label, container type, sample type, …)`, which a `MediaController` carries over
 * where the error's own fields do not come. Null when the message names none.
 */
fun decoderMimeOf(message: String?): String? {
    val format = Regex("""format=Format\(([^,]*), ([^,]*), ([^,]*), ([^,]*),""").find(message ?: return null) ?: return null
    return format.groupValues[4].trim().takeIf { "/" in it }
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

/** The speeds offered, Normal among them. */
val SPEEDS = listOf(0.5f, 0.75f, 1f, 1.25f, 1.5f, 2f)

/**
 * The menu for a file of [tracks] at [speed] with [repeat] on or off, named in [locale]. A
 * subtitle attachment is among the tracks, since the player loads it as one. A track this device
 * cannot decode is not offered.
 */
fun playbackMenu(tracks: List<TrackInfo>, speed: Float, repeat: Boolean, locale: Locale): PlaybackMenu {
    val texts = tracks.filter { it.type == TrackType.Text && it.supported }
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
