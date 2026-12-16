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
 * (docs/design/android.md, "The viewer"): open while any viewer is on the back stack ([acquire],
 * [release]), and [player] once connected. The viewer shown claims the player ([claim]): when
 * one that held it goes out of sight for good ([unclaim]), what it played stops, so the player
 * never plays an item no longer shown. On the main thread only.
 */
class PlaybackConnection(private val context: Context) : PlayerUsers {
    /** The controller once connected; null before, and once no viewer is on the back stack. */
    var player by mutableStateOf<MediaController?>(null)
        private set

    private var future: ListenableFuture<MediaController>? = null
    private var users = 0
    // Snapshot state, so a screen that reads claimedBy follows a claim.
    private var owner by mutableStateOf<Any?>(null)

    override fun acquire() {
        users++
        if (future != null) return
        val token = SessionToken(context, ComponentName(context, PlaybackService::class.java))
        val pending = MediaController.Builder(context, token).buildAsync()
        future = pending
        pending.addListener(
            {
                // A connection let go of before it came is released by releaseFuture.
                if (future === pending && !pending.isCancelled) player = runCatching { pending.get() }.getOrNull()
            },
            ContextCompat.getMainExecutor(context),
        )
    }

    override fun release() {
        users = (users - 1).coerceAtLeast(0)
        if (users > 0) return
        owner = null
        player = null
        future?.let(MediaController::releaseFuture)
        future = null
    }

    /** The viewer [by] is shown and plays what it shows. */
    fun claim(by: Any) {
        owner = by
    }

    /** Whether the viewer [by] holds the player. */
    fun claimedBy(by: Any): Boolean = owner === by

    /** The viewer [by] is no longer shown: what it played stops. */
    fun unclaim(by: Any) {
        if (owner !== by) return
        owner = null
        player?.run {
            stop()
            clearMediaItems()
        }
    }
}
