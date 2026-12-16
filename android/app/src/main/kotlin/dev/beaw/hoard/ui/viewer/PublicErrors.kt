package dev.beaw.hoard.ui.viewer

import androidx.annotation.OptIn
import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import java.util.IdentityHashMap

/**
 * The session's player: [player] with every error it reports cut down to the error's code and
 * its own message, with no cause and no extras (docs/decisions/0066). Media3 sends a player's
 * error to every controller it admits with its cause's class and message, and a network error's
 * cause names the library's address. The top-level message is Media3's own ("Source error", or
 * the renderer's name and the `Format(…)` it failed on, which [decoderMimeOf] reads), so the
 * viewer's [failureOf] loses nothing.
 *
 * The same cut error comes from [getPlayerError], from [Player.Listener.onPlayerError] and
 * [Player.Listener.onPlayerErrorChanged], and from this player as [Player.Listener.onEvents]
 * passes it.
 */
@OptIn(UnstableApi::class)
class PublicErrorsPlayer(player: Player) : ForwardingPlayer(player) {
    private val listeners = IdentityHashMap<Player.Listener, Player.Listener>()
    private var raw: PlaybackException? = null
    private var lastCut: PlaybackException? = null

    // One cut error for each error the player reports, so a controller that compares errors sees
    // the same one each time it asks.
    private fun cut(error: PlaybackException): PlaybackException {
        val last = lastCut
        if (error === raw && last != null) return last
        return PlaybackException(error.message, null, error.errorCode).also {
            raw = error
            lastCut = it
        }
    }

    override fun getPlayerError(): PlaybackException? = super.getPlayerError()?.let(::cut)

    override fun addListener(listener: Player.Listener) {
        super.addListener(listeners.getOrPut(listener) { CutErrors(listener) })
    }

    override fun removeListener(listener: Player.Listener) {
        listeners.remove(listener)?.let { super.removeListener(it) }
    }

    private inner class CutErrors(private val listener: Player.Listener) : Player.Listener by listener {
        override fun onPlayerError(error: PlaybackException) = listener.onPlayerError(cut(error))

        override fun onPlayerErrorChanged(error: PlaybackException?) = listener.onPlayerErrorChanged(error?.let(::cut))
    }
}
