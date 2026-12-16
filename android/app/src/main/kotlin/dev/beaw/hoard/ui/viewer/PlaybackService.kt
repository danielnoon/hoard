package dev.beaw.hoard.ui.viewer

import android.os.Bundle
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.ResolvingDataSource
import androidx.media3.datasource.okhttp.OkHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import dev.beaw.hoard.HoardApplication

/**
 * The viewer's one player (docs/design/android.md, "The viewer"): an `ExoPlayer` over the app's
 * one `OkHttpClient`, and its `MediaSession`, which the viewer reaches through a
 * `MediaController` ([PlaybackConnection]). A media item carries the core's headers in its
 * request metadata's extras ([headersExtras]); the session keeps them for the item's file and
 * subtitles, and every request the player makes for those URLs sends them.
 *
 * In this slice the player does not take audio focus, does not pause when headphones are
 * unplugged and holds no wake lock, and the service posts no notification: the viewer pauses
 * when the app goes out of sight. `android-background-playback` turns those on.
 */
@OptIn(UnstableApi::class)
class PlaybackService : MediaSessionService() {
    private var session: MediaSession? = null

    /** The headers to send for each URL of the item set last; read on the player's loading threads. */
    @Volatile
    private var headers: Map<String, Map<String, String>> = emptyMap()

    override fun onCreate() {
        super.onCreate()
        val client = (application as HoardApplication).okHttp
        val http = OkHttpDataSource.Factory(client)
        val withHeaders = ResolvingDataSource.Factory(http) { spec ->
            headers[spec.uri.toString()]?.let(spec::withAdditionalHeaders) ?: spec
        }
        val player = ExoPlayer.Builder(this)
            .setMediaSourceFactory(DefaultMediaSourceFactory(this).setDataSourceFactory(withHeaders))
            .setSeekBackIncrementMs(SEEK_STEP_MS)
            .setSeekForwardIncrementMs(SEEK_STEP_MS)
            .setAudioAttributes(
                AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(),
                false,
            )
            .setHandleAudioBecomingNoisy(false)
            .setWakeMode(C.WAKE_MODE_NONE)
            .build()
        session = MediaSession.Builder(this, player)
            .setCallback(object : MediaSession.Callback {
                override fun onAddMediaItems(
                    mediaSession: MediaSession,
                    controller: MediaSession.ControllerInfo,
                    mediaItems: MutableList<MediaItem>,
                ): ListenableFuture<MutableList<MediaItem>> {
                    // One item plays at a time: the headers of the items set now replace the last.
                    headers = mediaItems.flatMap { item ->
                        val sent = headersOf(item.requestMetadata.extras)
                        val config = item.localConfiguration ?: return@flatMap emptyList()
                        listOf(config.uri.toString() to sent) + config.subtitleConfigurations.map { it.uri.toString() to sent }
                    }.toMap()
                    return super.onAddMediaItems(mediaSession, controller, mediaItems)
                }
            })
            .build()
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = session

    // No notification yet: playing out of sight and its media controls are android-background-playback's.
    override fun onUpdateNotificationAsync(session: MediaSession, startInForegroundRequired: Boolean): ListenableFuture<Void?> =
        Futures.immediateVoidFuture()

    override fun onDestroy() {
        session?.run {
            player.release()
            release()
        }
        session = null
        super.onDestroy()
    }

    companion object {
        /** The core's headers as a media item's request extras: each name to its value, in order. */
        fun headersExtras(headers: List<Pair<String, String>>): Bundle = Bundle().apply {
            // A name that repeats is joined, as HTTP allows for a list.
            headers.groupBy({ it.first }, { it.second }).forEach { (name, values) -> putString(name, values.joinToString(", ")) }
        }

        private fun headersOf(extras: Bundle?): Map<String, String> =
            extras?.keySet()?.mapNotNull { key -> extras.getString(key)?.let { key to it } }?.toMap().orEmpty()
    }
}
