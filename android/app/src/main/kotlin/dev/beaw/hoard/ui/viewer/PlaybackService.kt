package dev.beaw.hoard.ui.viewer

import android.content.Intent
import android.os.Process
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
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
import java.io.IOException

/**
 * The viewer's one player (docs/design/android.md, "The viewer"): an `ExoPlayer` over the app's
 * one `OkHttpClient`, and its `MediaSession`, which the viewer reaches through a
 * `MediaController` ([PlaybackConnection]). Only the app's own controllers are admitted
 * ([admitsController]). The player fetches only the files the viewer set last, each with the
 * core's headers for it ([PlaybackFiles]); those never enter a media item, so no controller sees
 * them.
 *
 * In this slice the player does not take audio focus, does not pause when headphones are
 * unplugged and holds no wake lock, the service posts no notification, and media buttons do
 * nothing: the viewer pauses when the app goes out of sight. `android-background-playback` turns
 * those on.
 */
@OptIn(UnstableApi::class)
class PlaybackService : MediaSessionService() {
    private var session: MediaSession? = null

    override fun onCreate() {
        super.onCreate()
        val app = application as HoardApplication
        val files = app.playbackFiles
        val http = OkHttpDataSource.Factory(app.okHttp)
        val onlySet = ResolvingDataSource.Factory(http) { spec ->
            val headers = files.headersFor(spec.uri.toString()) ?: throw IOException("Not a file the viewer set")
            spec.withAdditionalHeaders(headers)
        }
        val player = ExoPlayer.Builder(this)
            .setMediaSourceFactory(DefaultMediaSourceFactory(this).setDataSourceFactory(onlySet))
            .setSeekBackIncrementMs(SEEK_STEP_MS)
            .setSeekForwardIncrementMs(SEEK_STEP_MS)
            .setAudioAttributes(
                AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(),
                false,
            )
            .setHandleAudioBecomingNoisy(false)
            .setWakeMode(C.WAKE_MODE_NONE)
            .build()
        val ownUid = Process.myUid()
        session = MediaSession.Builder(this, player)
            .setCallback(object : MediaSession.Callback {
                override fun onConnect(session: MediaSession, controller: MediaSession.ControllerInfo): MediaSession.ConnectionResult =
                    if (admitsController(controller.packageName, controller.uid, packageName, ownUid)) {
                        super.onConnect(session, controller)
                    } else {
                        MediaSession.ConnectionResult.reject()
                    }

                // Nothing plays out of sight in this slice, so a media button has nothing to do.
                override fun onMediaButtonEvent(session: MediaSession, controllerInfo: MediaSession.ControllerInfo, intent: Intent): Boolean = true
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
}
