package dev.beaw.hoard.ui.viewer

import android.content.ComponentName
import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import com.google.common.util.concurrent.ListenableFuture

/** Who keeps the player's connection open: each viewer on the back stack. */
interface PlayerUsers {
    /** A viewer came onto the back stack. */
    fun acquire()

    /** A viewer left the back stack. */
    fun release()

    /** For tests: no player. */
    object None : PlayerUsers {
        override fun acquire() = Unit

        override fun release() = Unit
    }
}

/**
 * The app's connection to the [PlaybackService]'s player, through a `MediaController`
 * (docs/design/android.md, "The viewer"), by the rules of [PlayerClaims]: open while any viewer
 * is on the back stack ([acquire], [release]), and [player] once connected. The viewer shown
 * claims the player ([claim]): when one that held it goes out of sight for good ([unclaim]), what
 * it played stops, so the player never plays an item no longer shown. On the main thread only.
 */
class PlaybackConnection(private val context: Context) : PlayerUsers {
    // Snapshot state, so a screen that reads them follows a connection and a claim.
    private var playerNow by mutableStateOf<MediaController?>(null)
    private var ownerNow by mutableStateOf<Any?>(null)
    private var future: ListenableFuture<MediaController>? = null

    private val claims: PlayerClaims<MediaController> = PlayerClaims(
        connect = ::connect,
        disconnect = {
            future?.let(MediaController::releaseFuture)
            future = null
        },
        stop = {
            it.stop()
            it.clearMediaItems()
        },
        changed = {
            playerNow = claims.player
            ownerNow = claims.owner
        },
    )

    /** The controller once connected; null before, and once no viewer is on the back stack. */
    val player: MediaController? get() = playerNow

    private fun connect(attempt: Int) {
        val token = SessionToken(context, ComponentName(context, PlaybackService::class.java))
        val listener = object : MediaController.Listener {
            override fun onDisconnected(controller: MediaController) = claims.disconnected(controller)
        }
        val pending = MediaController.Builder(context, token).setListener(listener).buildAsync()
        future = pending
        pending.addListener(
            {
                val made = if (pending.isCancelled) null else runCatching { pending.get() }.getOrNull()
                if (made == null) {
                    claims.failed(attempt)
                } else if (!claims.connected(attempt, made)) {
                    made.release()
                }
            },
            ContextCompat.getMainExecutor(context),
        )
    }

    override fun acquire() = claims.acquire()

    override fun release() = claims.release()

    /** The viewer [by] is shown and plays what it shows. */
    fun claim(by: Any) = claims.claim(by)

    /** Whether the viewer [by] holds the player. */
    fun claimedBy(by: Any): Boolean = ownerNow === by

    /** The viewer [by] is no longer shown: what it played stops. */
    fun unclaim(by: Any) = claims.unclaim(by)
}
