package dev.beaw.hoard.ui.viewer

import android.app.PendingIntent
import android.content.Intent
import android.os.Process
import androidx.annotation.OptIn
import androidx.core.content.ContextCompat
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.ResolvingDataSource
import androidx.media3.datasource.okhttp.OkHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.session.CommandButton
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import com.google.common.util.concurrent.ListenableFuture
import dev.beaw.hoard.HoardApplication
import dev.beaw.hoard.R
import dev.beaw.hoard.ui.MainActivity
import java.io.IOException

/**
 * The viewer's one player (docs/design/android.md, "The viewer"): an `ExoPlayer` over the app's
 * one `OkHttpClient`, and its `MediaSession`, which the viewer reaches through a
 * `MediaController` ([PlaybackConnection]). The player fetches only the files the viewer set
 * last, each with the core's headers for it ([PlaybackFiles]); those never enter a media item,
 * so no controller sees them.
 *
 * It plays on out of sight (docs/design/android-screens.md, "Playing with Hoard out of sight"):
 * it takes audio focus (a call pauses and resumes it, another player pauses it), pauses when
 * headphones are unplugged and holds a wake lock while playing, and Media3 posts the media
 * notification while the player has an item. The session is exported, so it admits by
 * [controllerAccess]: the app's own Media3 controllers (the viewer's gets everything, the media
 * notification's [PLATFORM_COMMANDS] and the ten-second buttons); a controller through the
 * platform session (Bluetooth, a car, the lock screen, an app with the token) [PLATFORM_COMMANDS]
 * and no session commands, so it can play, pause and seek and cannot set an item; anything else
 * is refused. No controller gets the queue. Media buttons take Media3's default handling; there
 * is no media button receiver and no playback resumption, so nothing from outside starts the app
 * or sets an item. The session's pictures come only from the bytes the app put in an item
 * ([BytesOnlyBitmapLoader]). Removing the app from the recent apps stops the sound and the
 * controls.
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
                true,
            )
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_NETWORK)
            .build()
        val ownUid = Process.myUid()
        val platformCommands = Player.Commands.Builder().addAll(*PLATFORM_COMMANDS.toIntArray()).build()
        // The notification's and the lock screen's ten seconds back and forward, in place of previous and next.
        val buttons = listOf(
            CommandButton.Builder(CommandButton.ICON_SKIP_BACK_10)
                .setPlayerCommand(Player.COMMAND_SEEK_BACK)
                .setDisplayName(getString(R.string.viewer_back_10))
                .setSlots(CommandButton.SLOT_BACK)
                .build(),
            CommandButton.Builder(CommandButton.ICON_SKIP_FORWARD_10)
                .setPlayerCommand(Player.COMMAND_SEEK_FORWARD)
                .setDisplayName(getString(R.string.viewer_forward_10))
                .setSlots(CommandButton.SLOT_FORWARD)
                .build(),
        )
        // A tap on the controls brings the app's task forward, the viewer on its back stack.
        val activity = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        session = MediaSession.Builder(this, player)
            .setSessionActivity(activity)
            .setBitmapLoader(BytesOnlyBitmapLoader())
            .setCallback(object : MediaSession.Callback {
                override fun onConnect(session: MediaSession, controller: MediaSession.ControllerInfo): MediaSession.ConnectionResult {
                    val platform = controller.controllerVersion == MediaSession.ControllerInfo.LEGACY_CONTROLLER_VERSION
                    // The builder with no session starts with no commands: each result below gives
                    // only its player commands, and no session commands.
                    return when (controllerAccess(controller.packageName, controller.uid, platform, packageName, ownUid)) {
                        ControllerAccess.App -> if (session.isMediaNotificationController(controller)) {
                            MediaSession.ConnectionResult.AcceptedResultBuilder()
                                .setAvailablePlayerCommands(platformCommands)
                                .setMediaButtonPreferences(buttons)
                                .build()
                        } else {
                            super.onConnect(session, controller)
                        }
                        ControllerAccess.PlayPauseSeek -> MediaSession.ConnectionResult.AcceptedResultBuilder()
                            .setAvailablePlayerCommands(platformCommands)
                            .build()
                        ControllerAccess.Refused -> MediaSession.ConnectionResult.reject()
                    }
                }
            })
            .build()
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = session

    // Media3 starts the service when something plays, and a started service outlives its
    // controllers. Once the player has no item (the viewer moved to an item that does not play,
    // or left) the service is stopped after each notification update, which Media3 makes from
    // its notification controller's view a little behind the player's and which may start it
    // again; it then lives on only while a viewer's controller is bound to it.
    override fun onUpdateNotificationAsync(session: MediaSession, startInForegroundRequired: Boolean): ListenableFuture<Void?> {
        val updated = super.onUpdateNotificationAsync(session, startInForegroundRequired)
        updated.addListener({ if (session.player.mediaItemCount == 0) stopSelf() }, ContextCompat.getMainExecutor(this))
        return updated
    }

    // Removing the app from the recent apps stops the sound and the controls, even while it plays.
    override fun onTaskRemoved(rootIntent: Intent?) {
        session?.player?.run {
            stop()
            clearMediaItems()
        }
        pauseAllPlayersAndStopSelf()
    }

    override fun onDestroy() {
        session?.run {
            player.release()
            release()
        }
        session = null
        super.onDestroy()
    }
}
