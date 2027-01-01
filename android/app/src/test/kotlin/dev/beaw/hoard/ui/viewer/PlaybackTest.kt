package dev.beaw.hoard.ui.viewer

import dev.beaw.hoard.core.HttpHeader
import dev.beaw.hoard.core.HttpMethod
import dev.beaw.hoard.core.HttpRequest
import dev.beaw.hoard.core.ItemKind
import dev.beaw.hoard.core.ViewerAttachment
import dev.beaw.hoard.core.ViewerFile
import dev.beaw.hoard.core.ViewerItem
import dev.beaw.hoard.core.ViewerState
import dev.beaw.hoard.core.ViewerStatus
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import dev.beaw.hoard.core.Thumbnails
import dev.beaw.hoard.core.Abilities
import dev.beaw.hoard.core.LibrariesState
import dev.beaw.hoard.core.LibraryEntry
import dev.beaw.hoard.core.ShellConnection
import dev.beaw.hoard.core.ShellState
import dev.beaw.hoard.core.TrashEmptying
import dev.beaw.hoard.ui.grid.GridReason
import java.util.Locale
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.concurrent.thread
import java.util.concurrent.TimeUnit
import java.util.concurrent.ExecutionException
import java.util.concurrent.CompletableFuture
import org.junit.Assert.assertThrows

/**
 * Playing a video or a sound in the viewer (docs/design/android-screens.md, "Video", "Sound",
 * "The menu" and "The viewer's states"): what plays, the pages a failure makes, and the
 * controls' rules, on states and given times only.
 */
class PlaybackTest {
    private fun request(url: String) =
        HttpRequest(HttpMethod.GET, url, listOf(HttpHeader("Authorization", "Bearer t")), ByteArray(0))

    // One request, since a request's body is an array and compares by identity.
    private val fileRequest = request("http://x/f")

    private fun file(type: String? = "MP4", media: String? = "video/mp4") =
        ViewerFile(fileRequest, "a.mp4", media, type, 10uL, 1920u, 1080u, 65_000uL)

    private val subtitleRequest = HttpRequest(HttpMethod.GET, "http://x/s", listOf(HttpHeader("Authorization", "Bearer s")), ByteArray(0))
    private val subtitle = ViewerAttachment(subtitleRequest, "French.srt", null)

    private fun item(
        kind: ItemKind = ItemKind.VIDEO,
        id: String = "a",
        file: ViewerFile? = file(),
        subtitles: List<ViewerAttachment> = emptyList(),
        cover: ViewerAttachment? = null,
    ) = ViewerItem(id, kind, "Clip", null, file, subtitles, cover, null, true, false, false)

    private fun state(item: ViewerItem?, status: ViewerStatus = ViewerStatus.Ready) =
        ViewerState(0uL, 3uL, 0uL, 0uL, false, true, item, status, null)

    private fun view(item: ViewerItem?, attempt: Int = 0, failed: PlayFailure? = null): ViewerView {
        val s = state(item)
        return ViewerView(s, viewerPage(s, null, failed), viewerTitle(item), attempt)
    }

    // --- What plays ---

    @Test
    fun a_video_plays_its_file_with_the_cores_headers_and_its_subtitle_attachments() {
        val play = playRequest(view(item(subtitles = listOf(subtitle))))!!
        assertEquals("a", play.itemId)
        assertEquals("http://x/f", play.url)
        assertEquals(listOf("Authorization" to "Bearer t"), play.headers)
        assertEquals("video/mp4", play.mimeType)
        // An attachment has its own headers, and its type is told from its name when the library sent none.
        assertEquals(listOf(SubtitleSource("http://x/s", listOf("Authorization" to "Bearer s"), "application/x-subrip", "French.srt")), play.subtitles)
    }

    @Test
    fun the_player_may_fetch_only_the_files_set_last_each_with_its_own_headers() {
        val files = PlaybackFiles()
        assertNull(files.fileFor("http://x/f"))
        val play = playRequest(view(item(subtitles = listOf(subtitle))))!!
        files.set(play)
        assertEquals(PlayedFile("http://x/f", mapOf("Authorization" to "Bearer t")), files.fileFor("http://x/f"))
        assertEquals(PlayedFile("http://x/s", mapOf("Authorization" to "Bearer s")), files.fileFor("http://x/s"))
        assertNull(files.fileFor("http://elsewhere/f"))
        // Another item's files replace them; nothing set, nothing fetched.
        files.set(play.copy(url = "http://x/g", subtitles = emptyList()))
        assertNull(files.fileFor("http://x/f"))
        assertNull(files.fileFor("http://x/s"))
        assertEquals("http://x/g", files.fileFor("http://x/g")?.url)
        files.set(null)
        assertNull(files.fileFor("http://x/g"))
    }

    private val oldUrl = "http://10.0.0.5:4673/api/items/a/files/ab"
    private val newUrl = "http://100.64.0.1:4673/api/items/a/files/ab"

    private fun playing(url: String, token: String? = "t") = playRequest(view(item()))!!
        .copy(url = url, headers = token?.let { listOf("authorization" to "Bearer $it") }.orEmpty())

    @Test
    fun a_new_address_for_the_item_set_is_where_the_players_next_request_goes() {
        val files = PlaybackFiles()
        files.set(playing(oldUrl))
        files.follow(this, playing(newUrl, "u"))
        // The item still has the URL it was set with.
        assertEquals(PlayedFile(newUrl, mapOf("authorization" to "Bearer u")), files.fileFor(oldUrl))
        assertNull(files.fileFor("http://10.0.0.5:4673/api/items/b/files/cd"))
        // Another request's files are not taken: they are set with its item.
        files.follow(this, playing(oldUrl).copy(id = "b#0"))
        assertEquals(newUrl, files.fileFor(oldUrl)?.url)
    }

    /** A loader thread asking for [url], once it waits for the file to have a token. */
    private fun waitingFor(files: PlaybackFiles, url: String, result: CompletableFuture<PlayedFile?>): Thread {
        val loader = thread {
            try {
                result.complete(files.fileFor(url))
            } catch (e: InterruptedException) {
                result.completeExceptionally(e)
            }
        }
        val deadline = System.nanoTime() + 20_000_000_000
        while (loader.state != Thread.State.TIMED_WAITING) {
            check(!result.isDone && System.nanoTime() < deadline) { "the loader did not wait" }
            Thread.yield()
        }
        return loader
    }

    @Test
    fun a_read_while_an_address_is_chosen_waits_for_one_with_the_token() {
        val files = PlaybackFiles(wait = 20.seconds)
        files.set(playing(oldUrl))
        // The choice begins: the old token goes to the old address no more.
        files.follow(this, playing(oldUrl, token = null))
        val result = CompletableFuture<PlayedFile?>()
        waitingFor(files, oldUrl, result)
        files.follow(this, playing(newUrl))
        assertEquals(newUrl, result.get(20, TimeUnit.SECONDS)?.url)
    }

    @Test
    fun a_waiting_read_ends_at_once_when_its_thread_is_interrupted() {
        val files = PlaybackFiles(wait = 60.seconds)
        files.set(playing(oldUrl, token = null))
        val result = CompletableFuture<PlayedFile?>()
        waitingFor(files, oldUrl, result).interrupt()
        val failed = assertThrows(ExecutionException::class.java) { result.get(20, TimeUnit.SECONDS) }
        assertTrue(failed.cause is InterruptedException)
    }

    @Test
    fun a_read_that_gets_no_token_in_time_fails() {
        val files = PlaybackFiles(wait = 1.milliseconds)
        files.set(playing(oldUrl, token = null))
        assertNull(files.fileFor(oldUrl))
    }

    @Test
    fun a_header_named_twice_is_sent_once_with_both_values() {
        val play = playRequest(view(item()))!!.copy(headers = listOf("Accept" to "a", "Authorization" to "Bearer t", "Accept" to "b"))
        assertEquals(mapOf("Accept" to "a, b", "Authorization" to "Bearer t"), filesOf(play)["http://x/f"]?.headers)
    }

    // --- Who reaches the session ---

    @Test
    fun the_apps_own_media3_controllers_get_everything_and_another_apps_nothing() {
        val own = "dev.beaw.Hoard"
        assertEquals(ControllerAccess.App, controllerAccess(own, 10243, platform = false, ownPackage = own, ownUid = 10243))
        assertEquals(ControllerAccess.Refused, controllerAccess("com.example.other", 10300, platform = false, ownPackage = own, ownUid = 10243))
        // A name alone, under another app's user id, is not the app.
        assertEquals(ControllerAccess.Refused, controllerAccess(own, 10300, platform = false, ownPackage = own, ownUid = 10243))
        assertEquals(ControllerAccess.Refused, controllerAccess("com.android.systemui", 10243, platform = false, ownPackage = own, ownUid = 10243))
    }

    @Test
    fun a_controller_through_the_platform_session_may_play_pause_and_seek_only() {
        val own = "dev.beaw.Hoard"
        assertEquals(ControllerAccess.PlayPauseSeek, controllerAccess("com.android.bluetooth", 1002, platform = true, ownPackage = own, ownUid = 10243))
        // Even the app's own package, through the platform session, gets no more.
        assertEquals(ControllerAccess.PlayPauseSeek, controllerAccess(own, 10243, platform = true, ownPackage = own, ownUid = 10243))
        assertEquals(
            setOf(
                Player.COMMAND_PLAY_PAUSE,
                Player.COMMAND_SEEK_BACK,
                Player.COMMAND_SEEK_FORWARD,
                Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM,
                Player.COMMAND_GET_CURRENT_MEDIA_ITEM,
                Player.COMMAND_GET_METADATA,
                Player.COMMAND_STOP,
            ),
            PLATFORM_COMMANDS,
        )
        // Nothing that sets an item (and so a URL), publishes the queue, moves along it or changes a setting.
        val never = setOf(
            Player.COMMAND_SET_MEDIA_ITEM,
            Player.COMMAND_CHANGE_MEDIA_ITEMS,
            Player.COMMAND_GET_TIMELINE,
            Player.COMMAND_SEEK_TO_NEXT,
            Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM,
            Player.COMMAND_SEEK_TO_PREVIOUS,
            Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM,
            Player.COMMAND_SEEK_TO_MEDIA_ITEM,
            Player.COMMAND_SEEK_TO_DEFAULT_POSITION,
            Player.COMMAND_PREPARE,
            Player.COMMAND_SET_SPEED_AND_PITCH,
            Player.COMMAND_SET_SHUFFLE_MODE,
            Player.COMMAND_SET_REPEAT_MODE,
            Player.COMMAND_SET_PLAYLIST_METADATA,
            Player.COMMAND_SET_TRACK_SELECTION_PARAMETERS,
            Player.COMMAND_SET_VOLUME,
            Player.COMMAND_SET_DEVICE_VOLUME_WITH_FLAGS,
            Player.COMMAND_SET_VIDEO_SURFACE,
            Player.COMMAND_SET_AUDIO_ATTRIBUTES,
            Player.COMMAND_GET_TRACKS,
            Player.COMMAND_GET_AUDIO_ATTRIBUTES,
            Player.COMMAND_RELEASE,
        )
        assertEquals(emptySet<Int>(), PLATFORM_COMMANDS intersect never)
    }

    // --- What the media controls show ---

    private val coverRequest = HttpRequest(HttpMethod.GET, "http://x/c", listOf(HttpHeader("Authorization", "Bearer c")), ByteArray(0))
    private val thumbnailRequest = HttpRequest(HttpMethod.GET, "http://x/t512", listOf(HttpHeader("Authorization", "Bearer n")), ByteArray(0))
    private val thumbnails = Thumbnails(request("http://x/t256"), thumbnailRequest)

    @Test
    fun the_controls_show_the_title_and_the_librarys_name() {
        val np = nowPlayingOf(view(item()), "Home")!!
        assertEquals("Clip", np.title)
        assertEquals("Home", np.library)
        assertTrue(np.video)
        assertFalse(nowPlayingOf(view(item(ItemKind.AUDIO, file = file("MP3", "audio/mpeg"))), "Home")!!.video)
        // A page that does not play shows nothing.
        assertNull(nowPlayingOf(view(item(ItemKind.IMAGE, file = file("PNG", "image/png"))), "Home"))
        assertNull(nowPlayingOf(view(item(file = null)), "Home"))
    }

    @Test
    fun a_sounds_cover_comes_before_the_thumbnail_each_with_its_own_headers() {
        val cover = ViewerAttachment(coverRequest, "cover.jpg", "image/jpeg")
        val sound = item(ItemKind.AUDIO, file = file("MP3", "audio/mpeg"), cover = cover).copy(thumbnail = thumbnails)
        assertEquals(ArtworkSource("http://x/c", listOf("Authorization" to "Bearer c")), nowPlayingOf(view(sound), "Home")!!.artwork)
        val noCover = sound.copy(cover = null)
        assertEquals(ArtworkSource("http://x/t512", listOf("Authorization" to "Bearer n")), nowPlayingOf(view(noCover), "Home")!!.artwork)
        val video = item().copy(thumbnail = thumbnails)
        assertEquals(ArtworkSource("http://x/t512", listOf("Authorization" to "Bearer n")), nowPlayingOf(view(video), "Home")!!.artwork)
        assertNull(nowPlayingOf(view(item()), "Home")!!.artwork)
    }

    @Test
    fun what_anyone_reads_of_an_item_is_its_id_title_librarys_name_and_kind_never_an_address() {
        val cover = ViewerAttachment(coverRequest, "cover.jpg", "image/jpeg")
        val sound = item(ItemKind.AUDIO, file = file("MP3", "audio/mpeg"), cover = cover, subtitles = listOf(subtitle))
        val v = view(sound, attempt = 2)
        val request = playRequest(v)!!
        val public = publicItemOf(request, nowPlayingOf(v, "Home"))
        assertEquals(PublicItem("a#2", "Clip", "Home", MediaMetadata.MEDIA_TYPE_MUSIC), public)
        // Nothing of the file's, the subtitles' or the cover's requests: no address, no header.
        val shown = public.toString()
        for (secret in listOf("http", "x/f", "x/s", "x/c", "Bearer", "Authorization")) assertFalse(secret, secret in shown)
        assertEquals(MediaMetadata.MEDIA_TYPE_VIDEO, publicItemOf(playRequest(view(item()))!!, nowPlayingOf(view(item()), "Home")).mediaType)
    }

    @Test
    fun an_item_whose_library_is_not_named_yet_shows_no_name_and_one_without_controls_shows_only_its_id() {
        val v = view(item())
        val request = playRequest(v)!!
        assertEquals(PublicItem("a#0", "Clip", null, MediaMetadata.MEDIA_TYPE_VIDEO), publicItemOf(request, nowPlayingOf(v, "")))
        assertEquals(PublicItem("a#0", null, null, null), publicItemOf(request, null))
    }

    @Test
    fun the_picture_goes_in_as_bytes_and_nothing_else_of_the_item_changes() {
        val item = MediaItem.Builder()
            .setMediaId("a#0")
            .setMediaMetadata(MediaMetadata.Builder().setTitle("Clip").setArtist("Home").setMediaType(MediaMetadata.MEDIA_TYPE_VIDEO).build())
            .build()
        val bytes = byteArrayOf(1, 2, 3)
        val pictured = withArtwork(item, bytes)
        assertArrayEquals(bytes, pictured.mediaMetadata.artworkData)
        assertEquals(MediaMetadata.PICTURE_TYPE_FRONT_COVER, pictured.mediaMetadata.artworkDataType)
        assertNull(pictured.mediaMetadata.artworkUri)
        assertNull(pictured.mediaMetadata.extras)
        // The rest as it was (MediaMetadata's own equals needs Android's TextUtils).
        assertEquals("a#0", pictured.mediaId)
        assertEquals("Clip", pictured.mediaMetadata.title.toString())
        assertEquals("Home", pictured.mediaMetadata.artist.toString())
        assertEquals(MediaMetadata.MEDIA_TYPE_VIDEO, pictured.mediaMetadata.mediaType)
        assertNull(pictured.localConfiguration)
        assertNull(pictured.requestMetadata.mediaUri)
        assertNull(pictured.requestMetadata.extras)
    }

    private fun shell(library: String?, name: String) = ShellState(
        library = library, name = name, userName = "ann", serverVersion = null, role = null,
        abilities = Abilities(add = false, makeCollection = false, seeTrash = false, administer = false, edit = false, makeTags = false, triage = false, deleteForGood = false, manageTags = false, arrangeCollections = false),
        sensitiveGranted = false, showsSensitive = false,
        inboxCount = null, collections = null, connection = ShellConnection.Connecting, emptying = TrashEmptying.No,
    )

    private val entry = LibraryEntry(
        id = "a", name = "Kept name", address = "http://a:4673", addresses = listOf("http://a:4673"),
        userName = "ann", deviceName = "Phone", bundled = false, role = null, needsPairing = false,
    )

    @Test
    fun the_librarys_name_is_the_servers_and_the_entrys_until_it_is_read() {
        val libraries = LibrariesState(listOf(entry), "a")
        assertEquals("Server's name", libraryName(libraries, shell("a", "Server's name"), "a"))
        assertEquals("Kept name", libraryName(libraries, shell("a", ""), "a"))
        // The shell's name is another library's: the entry's is the viewer's library's.
        assertEquals("Kept name", libraryName(libraries, shell("b", "Other"), "a"))
        assertEquals("", libraryName(LibrariesState(emptyList(), null), shell(null, ""), "a"))
    }

    @Test
    fun artwork_fits_the_sessions_limit_and_never_more_than_512_and_is_never_enlarged() {
        assertEquals(512 to 288, artworkScale(1920, 1080, limit = 1024))
        assertEquals(320 to 180, artworkScale(1920, 1080, limit = 320))
        assertEquals(256 to 512, artworkScale(1000, 2000, limit = 600))
        assertEquals(300 to 200, artworkScale(300, 200, limit = 1024))
        assertEquals(512 to 512, artworkScale(4000, 4000, limit = 512))
        // Never a side of nothing.
        assertEquals(512 to 1, artworkScale(10_000, 1, limit = 1024))
    }

    @Test
    fun try_again_keeps_the_choices_made_for_the_item_and_another_item_starts_afresh() {
        val again = playRequest(view(item(), attempt = 1))!!
        assertTrue(keepsChoices("a", again))
        assertFalse(keepsChoices("b", again))
        assertFalse(keepsChoices(null, again))
    }

    @Test
    fun what_a_viewer_sets_plays_unless_it_comes_back_to_what_another_viewer_replaced() {
        val x = playRequest(view(item(id = "x")))!!
        val y = playRequest(view(item(id = "y")))!!
        val lastSet = LastSet()
        assertEquals(Setting(keepChoices = false, play = true), lastSet.set(x))
        assertEquals(Setting(keepChoices = false, play = true), lastSet.set(y))
        // Another viewer replaced y; this one sets it again, so it waits paused at its start.
        assertEquals(Setting(keepChoices = true, play = false), lastSet.set(y))
        // Try again on y: a new attempt, the choices kept, and it plays.
        val yAgain = playRequest(view(item(id = "y"), attempt = 1))!!
        assertEquals(Setting(keepChoices = true, play = true), lastSet.set(yAgain))
    }

    @Test
    fun after_the_viewer_clears_the_player_what_it_sets_next_plays_with_its_choices_kept() {
        val x = playRequest(view(item(id = "x")))!!
        val lastSet = LastSet()
        lastSet.set(x)
        // Swiped to an image, which clears the player, and back to x: it plays, with the speed
        // and tracks chosen for it.
        lastSet.clear()
        assertEquals(Setting(keepChoices = true, play = true), lastSet.set(x))
        // Set once after the clearing, it is the last set again.
        assertEquals(Setting(keepChoices = true, play = false), lastSet.set(x))
    }

    @Test
    fun a_sound_plays_and_so_does_a_video_whose_picture_cannot_be_shown() {
        assertEquals("a", playRequest(view(item(ItemKind.AUDIO, file = file("MP3", "audio/mpeg"))))?.itemId)
        assertEquals("a", playRequest(view(item(), failed = PlayFailure.NoPicture))?.itemId)
    }

    @Test
    fun a_picture_another_file_a_state_page_and_a_file_not_yet_known_play_nothing() {
        assertNull(playRequest(view(item(ItemKind.IMAGE))))
        assertNull(playRequest(view(item(ItemKind.OTHER))))
        assertNull(playRequest(view(item(file = null))))
        assertNull(playRequest(view(null)))
        assertNull(playRequest(view(item(), failed = PlayFailure.CannotPlay("AV1"))))
        assertNull(playRequest(view(item(), failed = PlayFailure.Stream)))
        val gone = state(item(), ViewerStatus.Gone)
        assertNull(playRequest(ViewerView(gone, viewerPage(gone, null, null), "Clip", 0)))
    }

    @Test
    fun another_item_or_try_again_is_another_request_and_the_same_item_is_the_same() {
        val first = playRequest(view(item()))!!
        assertEquals(first.id, playRequest(view(item()))!!.id)
        // A video that turns out to play as a sound goes on playing what it was.
        assertEquals(first.id, playRequest(view(item(), failed = PlayFailure.NoPicture))!!.id)
        assertFalse(first.id == playRequest(view(item(id = "b")))!!.id)
        assertFalse(first.id == playRequest(view(item(), attempt = 1))!!.id)
    }

    @Test
    fun a_subtitle_attachments_type_is_the_librarys_else_told_from_its_name() {
        assertEquals("text/vtt", subtitleType("text/vtt", "a.srt"))
        // A type Media3 does not read is told from the name.
        assertEquals("application/x-subrip", subtitleType("text/plain", "a.srt"))
        assertEquals("text/vtt", subtitleType("application/octet-stream", "a.vtt"))
        assertNull(subtitleType("text/plain", "a.txt"))
        assertEquals("application/x-subrip", subtitleType(null, "a.SRT"))
        assertEquals("text/vtt", subtitleType(null, "a.vtt"))
        assertEquals("text/x-ssa", subtitleType(null, "a.ass"))
        assertNull(subtitleType(null, "a"))
        assertNull(subtitleType(null, null))
    }

    // --- The pages ---

    @Test
    fun a_video_or_a_sound_has_its_page_and_a_failure_changes_it() {
        val f = file()
        assertEquals(ViewerPage.Video(f), view(item()).page)
        assertEquals(ViewerPage.Sound(f, subtitle), view(item(ItemKind.AUDIO, cover = subtitle)).page)
        assertEquals(ViewerPage.SoundOfVideo(f), view(item(), failed = PlayFailure.NoPicture).page)
        assertEquals(ViewerPage.CannotPlay(video = true, format = "AV1"), view(item(), failed = PlayFailure.CannotPlay("AV1")).page)
        assertEquals(ViewerPage.CannotPlay(video = false, format = null), view(item(ItemKind.AUDIO), failed = PlayFailure.CannotPlay(null)).page)
        assertEquals(ViewerPage.CannotPlay(video = true, format = "VP9", decodingFailed = true), view(item(), failed = PlayFailure.CannotDecode("VP9")).page)
        assertEquals(ViewerPage.CannotPlay(video = false, format = null, decodingFailed = true), view(item(ItemKind.AUDIO), failed = PlayFailure.CannotDecode(null)).page)
        assertEquals(ViewerPage.Failed(GridReason.NoAnswer, true), view(item(), failed = PlayFailure.Stream).page)
        // A sound has no picture to lose.
        assertEquals(ViewerPage.Sound(f, null), view(item(ItemKind.AUDIO), failed = PlayFailure.NoPicture).page)
    }

    // --- Failures ---

    private fun track(type: TrackType, mime: String?, supported: Boolean = true, group: Int = 0) =
        TrackInfo(type, group, 0, mime, supported, selected = supported)

    private val h264 = track(TrackType.Video, "video/avc", group = 0)
    private val av1Unsupported = track(TrackType.Video, "video/av01", supported = false, group = 0)
    private val aac = track(TrackType.Audio, "audio/mp4a-latm", group = 1)
    private val ac3Unsupported = track(TrackType.Audio, "audio/ac3", supported = false, group = 1)

    @Test
    fun a_file_whose_tracks_all_play_is_no_failure() {
        assertNull(failureOf(video = true, error = null, tracks = listOf(h264, aac)))
        assertNull(failureOf(video = false, error = null, tracks = listOf(aac)))
        // Tracks not known yet say nothing.
        assertNull(failureOf(video = true, error = null, tracks = emptyList()))
    }

    @Test
    fun a_video_whose_picture_has_no_decoder_but_whose_sound_has_plays_as_a_sound() {
        assertEquals(PlayFailure.NoPicture, failureOf(video = true, error = null, tracks = listOf(av1Unsupported, aac)))
    }

    @Test
    fun a_file_with_nothing_this_device_decodes_names_the_format_it_cannot_play() {
        assertEquals(PlayFailure.CannotPlay("AV1"), failureOf(video = true, error = null, tracks = listOf(av1Unsupported)))
        assertEquals(PlayFailure.CannotPlay("AV1"), failureOf(video = true, error = null, tracks = listOf(av1Unsupported, ac3Unsupported)))
        assertEquals(PlayFailure.CannotPlay("AC-3"), failureOf(video = false, error = null, tracks = listOf(ac3Unsupported)))
        assertEquals(
            PlayFailure.CannotPlay(null),
            failureOf(video = false, error = null, tracks = listOf(track(TrackType.Audio, "audio/x-new", supported = false))),
        )
    }

    @Test
    fun the_tracks_are_read_only_once_the_item_set_is_ready() {
        // The item before's tracks, still reported as the new item is set, say nothing.
        assertNull(failureOf(video = true, error = null, tracks = listOf(av1Unsupported), settled = false))
        assertEquals(PlayFailure.CannotPlay("AV1"), failureOf(video = true, error = null, tracks = listOf(av1Unsupported), settled = true))
        // An error is the new item's.
        assertEquals(PlayFailure.Stream, failureOf(video = true, error = PlayError.Stream, tracks = emptyList(), settled = false))
    }

    @Test
    fun media3s_error_codes_are_a_decoder_a_file_not_read_or_the_stream() {
        val message = "MediaCodecVideoRenderer error, index=0, format=Format(1, null, video/x-matroska, video/hevc, hvc1, -1, en, [1920, 1080, 25.0, null], [-1, -1, -1]), format_supported=YES"
        for (code in listOf(
            PlaybackException.ERROR_CODE_DECODER_INIT_FAILED,
            PlaybackException.ERROR_CODE_DECODER_QUERY_FAILED,
            PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED,
            PlaybackException.ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES,
        )) {
            assertEquals(PlayError.Decoder("video/hevc", whileDecoding = false), playErrorOf(code, message, "video/avc"))
        }
        // The track's type when the message names none.
        assertEquals(PlayError.Decoder("video/avc", whileDecoding = false), playErrorOf(PlaybackException.ERROR_CODE_DECODER_INIT_FAILED, "no format", "video/avc"))
        // A decoder that failed on the file is told apart, with the format from the message or else the fallback.
        assertEquals(PlayError.Decoder("video/hevc", whileDecoding = true), playErrorOf(PlaybackException.ERROR_CODE_DECODING_FAILED, message, "video/avc"))
        assertEquals(PlayError.Decoder("video/avc", whileDecoding = true), playErrorOf(PlaybackException.ERROR_CODE_DECODING_FAILED, null, "video/avc"))
        assertEquals(PlayError.Decoder(null, whileDecoding = true), playErrorOf(PlaybackException.ERROR_CODE_DECODING_FAILED, null, null))
        assertEquals(PlayError.Stream, playErrorOf(PlaybackException.ERROR_CODE_DECODING_RESOURCES_RECLAIMED, message, "video/avc"))
        assertEquals(PlayError.Unsupported, playErrorOf(PlaybackException.ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED, null, null))
        for (code in listOf(
            PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
            PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS,
            PlaybackException.ERROR_CODE_UNSPECIFIED,
        )) {
            assertEquals(PlayError.Stream, playErrorOf(code, message, "video/avc"))
        }
    }

    @Test
    fun a_video_that_plays_without_its_sound_is_still_a_video() {
        assertNull(failureOf(video = true, error = null, tracks = listOf(h264, ac3Unsupported)))
    }

    @Test
    fun a_decoder_that_fails_is_cant_play_and_any_other_error_is_try_again() {
        assertEquals(PlayFailure.CannotPlay("HEVC"), failureOf(video = true, error = PlayError.Decoder("video/hevc", whileDecoding = false), tracks = listOf(h264)))
        assertEquals(PlayFailure.CannotPlay(null), failureOf(video = true, error = PlayError.Decoder(null, whileDecoding = false), tracks = emptyList()))
        assertEquals(PlayFailure.CannotDecode("VP9"), failureOf(video = true, error = PlayError.Decoder("video/x-vnd.on2.vp9", whileDecoding = true), tracks = listOf(h264)))
        assertEquals(PlayFailure.CannotDecode(null), failureOf(video = true, error = PlayError.Decoder(null, whileDecoding = true), tracks = emptyList()))
        assertEquals(PlayFailure.CannotPlay(null), failureOf(video = true, error = PlayError.Unsupported, tracks = emptyList()))
        assertEquals(PlayFailure.Stream, failureOf(video = true, error = PlayError.Stream, tracks = listOf(h264, aac)))
    }

    @Test
    fun a_failed_decoders_format_is_read_from_media3s_message() {
        val message = "MediaCodecVideoRenderer error, index=0, format=Format(1, null, video/x-matroska, video/hevc, hvc1.1.6.L93.B0, -1, en, [1920, 1080, 25.0, null], [-1, -1]), format_supported=YES"
        assertEquals("video/hevc", decoderMimeOf(message))
        assertEquals("audio/ac3", decoderMimeOf("MediaCodecAudioRenderer error, index=1, format=Format(2, null, null, audio/ac3, null, -1, und, [-1, -1, -1.0, null], [6, 48000]), format_supported=NO_UNSUPPORTED_TYPE"))
        // A label may hold commas.
        assertEquals(
            "video/mpeg2",
            decoderMimeOf("MediaCodecVideoRenderer error, index=0, format=Format(1, Director's cut, 4K, video/x-matroska, video/mpeg2, null, -1, null, [1280, 720, 25.0, ColorInfo(BT709, Limited range, SDR SMPTE 170M, false, 8bit Luma, 8bit Chroma)], [-1, -1, -1]), format_supported=YES"),
        )
        assertEquals("audio/eac3", decoderMimeOf("format=Format(3, Main, stereo, null, audio/eac3, ec+3,mp4a, 640000, en, [-1, -1, -1.0, null], [6, 0, 48000])"))
        assertNull(decoderMimeOf("Source error"))
        assertNull(decoderMimeOf(null))
    }

    @Test
    fun a_format_is_named_from_its_type_when_it_is_known() {
        assertEquals("AV1", formatName("video/av01"))
        assertEquals("HEVC", formatName("video/hevc"))
        assertEquals("VP9", formatName("video/x-vnd.on2.vp9"))
        assertEquals("Opus", formatName("audio/opus"))
        assertEquals("FLAC", formatName("audio/flac"))
        assertEquals("AC-3", formatName("audio/ac3"))
        assertEquals("E-AC-3", formatName("audio/eac3"))
        assertEquals("DTS", formatName("audio/vnd.dts"))
        assertEquals("MPEG-2", formatName("video/mpeg2"))
        assertNull(formatName("video/x-unknown"))
        assertNull(formatName(null))
    }

    // --- The controls ---

    @Test
    fun the_controls_hide_three_seconds_after_a_touch_while_playing_only() {
        assertTrue(controlsShown(playing = true, menuOpen = false, seeking = false, sinceTouchMs = 2_999))
        assertFalse(controlsShown(playing = true, menuOpen = false, seeking = false, sinceTouchMs = 3_000))
        // Paused, a menu open, the slider held: they stay.
        assertTrue(controlsShown(playing = false, menuOpen = false, seeking = false, sinceTouchMs = 60_000))
        assertTrue(controlsShown(playing = true, menuOpen = true, seeking = false, sinceTouchMs = 60_000))
        assertTrue(controlsShown(playing = true, menuOpen = false, seeking = true, sinceTouchMs = 60_000))
    }

    @Test
    fun the_ring_shows_after_more_than_a_second_of_waiting_for_the_stream() {
        assertFalse(ringShown(waitingSinceMs = null, nowMs = 10_000))
        assertFalse(ringShown(waitingSinceMs = 5_000, nowMs = 6_000))
        assertTrue(ringShown(waitingSinceMs = 5_000, nowMs = 6_001))
    }

    @Test
    fun theTotalIsTheLibrarysLengthAndTheSliderEndsAtThePlayers() {
        assertEquals(SeekTimes(5_000, 20_000, 19_980), seekTimes(5_000, 20_000, 19_980))
        assertEquals(SeekTimes(19_980, 20_000, 19_980), seekTimes(19_980, 20_000, 19_980))
        // A player that runs past the library's length.
        assertEquals(SeekTimes(20_000, 20_000, 20_040), seekTimes(20_040, 20_000, 20_040))
        // The library's length shows, and bounds the slider, before the player has one.
        assertEquals(SeekTimes(0, 20_000, 20_000), seekTimes(0, 20_000, C.TIME_UNSET))
        // With none from the library, the player's.
        assertEquals(SeekTimes(5_000, 19_980, 19_980), seekTimes(5_000, null, 19_980))
        // A length of 0 from the library is none.
        assertEquals(SeekTimes(5_000, 19_980, 19_980), seekTimes(5_000, 0, 19_980))
        // With neither, the time played is all there is.
        assertEquals(SeekTimes(5_000, 0, 0), seekTimes(5_000, null, C.TIME_UNSET))
    }

    @Test
    fun the_time_is_minutes_and_seconds_and_hours_when_there_are_any() {
        assertEquals("0:00", timeText(0))
        assertEquals("0:00", timeText(-5))
        assertEquals("0:09", timeText(9_999))
        assertEquals("1:05", timeText(65_000))
        assertEquals("59:59", timeText(3_599_000))
        assertEquals("1:02:03", timeText(3_723_000))
        assertEquals("12:00:00", timeText(43_200_000))
    }

    @Test
    fun a_double_tap_on_the_start_half_goes_back_and_on_the_end_half_forward() {
        assertEquals(-SEEK_STEP_MS, doubleTapSeek(x = 100f, width = 1000f, rtl = false))
        assertEquals(SEEK_STEP_MS, doubleTapSeek(x = 600f, width = 1000f, rtl = false))
        // Right to left, the start is on the right.
        assertEquals(SEEK_STEP_MS, doubleTapSeek(x = 100f, width = 1000f, rtl = true))
        assertEquals(-SEEK_STEP_MS, doubleTapSeek(x = 600f, width = 1000f, rtl = true))
    }

    @Test
    fun turn_is_offered_on_a_video_where_android_turns_the_screen_for_the_app() {
        assertTrue(turnOffered(video = true, inMultiWindow = false, smallestWidthDp = 411))
        assertFalse(turnOffered(video = false, inMultiWindow = false, smallestWidthDp = 411))
        assertFalse(turnOffered(video = true, inMultiWindow = true, smallestWidthDp = 411))
        assertFalse(turnOffered(video = true, inMultiWindow = false, smallestWidthDp = 600))
        assertTrue(turnOffered(video = true, inMultiWindow = false, smallestWidthDp = 599))
    }

    @Test
    fun turn_puts_an_upright_screen_on_its_side_and_one_on_its_side_upright() {
        assertEquals(Orientation.Side, turnedOrientation(Orientation.Upright))
        assertEquals(Orientation.Upright, turnedOrientation(Orientation.Side))
    }

    // --- The menu ---

    private fun text(group: Int, language: String? = null, label: String? = null, selected: Boolean = false, mime: String = "text/x-ssa") =
        TrackInfo(TrackType.Text, group, 0, mime, true, selected, language, label)

    private fun audio(group: Int, language: String? = null, label: String? = null, selected: Boolean = false) =
        TrackInfo(TrackType.Audio, group, 0, "audio/mp4a-latm", true, selected, language, label)

    private val video = TrackInfo(TrackType.Video, 0, 0, "video/avc", true, true)

    @Test
    fun a_file_with_no_subtitles_and_one_audio_track_has_speed_and_repeat_only() {
        val menu = playbackMenu(listOf(video, audio(1, "en", selected = true)), speed = 1f, repeat = false, Locale.UK)
        assertNull(menu.subtitles)
        assertNull(menu.audio)
        assertEquals(ChoiceLabel.Normal, menu.speed.current?.label)
        assertFalse(menu.repeat)
    }

    @Test
    fun the_speeds_are_listed_with_the_one_in_force_ticked() {
        val menu = playbackMenu(emptyList(), speed = 1.5f, repeat = true, Locale.UK)
        assertEquals(listOf(0.5f, 0.75f, 1f, 1.25f, 1.5f, 2f), menu.speed.choices.map { it.value })
        assertEquals(
            listOf(ChoiceLabel.Speed("0.5"), ChoiceLabel.Speed("0.75"), ChoiceLabel.Normal, ChoiceLabel.Speed("1.25"), ChoiceLabel.Speed("1.5"), ChoiceLabel.Speed("2")),
            menu.speed.choices.map { it.label },
        )
        assertEquals(1.5f, menu.speed.current?.value)
        assertTrue(menu.repeat)
        // The locale's decimal separator.
        assertEquals(ChoiceLabel.Speed("0,5"), playbackMenu(emptyList(), 1f, false, Locale.GERMANY).speed.choices.first().label)
    }

    @Test
    fun subtitles_list_off_then_each_track_by_its_language_or_name_with_the_one_in_force_ticked() {
        val tracks = listOf(video, audio(1, "en", selected = true), text(2, "fr"), text(3, label = "Signs"), text(4))
        val subtitles = playbackMenu(tracks, 1f, false, Locale.UK).subtitles!!
        assertEquals(
            listOf(ChoiceLabel.Off, ChoiceLabel.Text("French"), ChoiceLabel.Text("Signs"), ChoiceLabel.Track(3)),
            subtitles.choices.map { it.label },
        )
        assertEquals(listOf(null, TrackRef(2, 0), TrackRef(3, 0), TrackRef(4, 0)), subtitles.choices.map { it.value })
        // None selected: Off is in force.
        assertEquals(ChoiceLabel.Off, subtitles.current?.label)
        val on = playbackMenu(tracks.map { if (it.group == 3) it.copy(selected = true) else it }, 1f, false, Locale.UK).subtitles!!
        assertEquals(ChoiceLabel.Text("Signs"), on.current?.label)
    }

    @Test
    fun audio_track_is_offered_with_more_than_one_by_language_or_name() {
        val tracks = listOf(video, audio(1, "en", selected = true), audio(2, "ja"), audio(3, "und", "Commentary"))
        val audio = playbackMenu(tracks, 1f, false, Locale.UK).audio!!
        assertEquals(listOf(ChoiceLabel.Text("English"), ChoiceLabel.Text("Japanese"), ChoiceLabel.Text("Commentary")), audio.choices.map { it.label })
        assertEquals(TrackRef(1, 0), audio.current?.value)
        // Named in the locale's language.
        assertEquals(ChoiceLabel.Text("Englisch"), playbackMenu(tracks, 1f, false, Locale.GERMANY).audio!!.choices.first().label)
    }

    @Test
    fun a_track_this_device_cannot_play_is_not_offered() {
        val tracks = listOf(video, audio(1, "en", selected = true), audio(2, "ja").copy(supported = false))
        assertNull(playbackMenu(tracks, 1f, false, Locale.UK).audio)
    }

    @Test
    fun a_subtitle_drawn_as_pictures_or_of_a_kind_not_known_is_not_offered() {
        val tracks = listOf(
            video,
            text(1, "en", mime = "application/x-subrip"),
            text(2, "fr", mime = "application/pgs"),
            text(3, "de", mime = "application/vobsub"),
            text(4, "it", mime = "application/dvbsubs"),
            text(5, "es", mime = "text/x-unknown"),
        )
        assertEquals(listOf(ChoiceLabel.Off, ChoiceLabel.Text("English")), playbackMenu(tracks, 1f, false, Locale.UK).subtitles!!.choices.map { it.label })
        // Only pictures: no Subtitles row.
        assertNull(playbackMenu(listOf(video, text(2, "fr", mime = "application/pgs")), 1f, false, Locale.UK).subtitles)
    }

    @Test
    fun the_request_the_players_item_was_made_from_stays_while_its_files_follow_the_core() {
        val files = PlaybackFiles()
        val made = playing(oldUrl)
        files.set(made, by = this)
        files.follow(Any(), playing(newUrl, "u"))
        // A second viewer on the same item, or this one again, sets the item's metadata with it.
        assertEquals(made, files.itemRequest(playing(newUrl, "u")))
        val other = made.copy(id = "another#0")
        assertEquals(other, files.itemRequest(other))
    }

    @Test
    fun the_data_source_sends_what_was_set_and_refuses_anything_else() {
        val files = PlaybackFiles(wait = 1.milliseconds)
        files.set(playing(oldUrl))
        assertEquals(oldUrl, playedFile(files, oldUrl).url)
        assertThrows(java.io.IOException::class.java) { playedFile(files, "http://x/api/items/9/files/b3:00") }
        files.set(playing(oldUrl, token = null))
        assertThrows(java.io.IOException::class.java) { playedFile(files, oldUrl) }
        Thread.currentThread().interrupt()
        assertThrows(java.io.InterruptedIOException::class.java) { playedFile(files, oldUrl) }
        // The player sees the interrupt still.
        assertTrue(Thread.interrupted())
    }
}
