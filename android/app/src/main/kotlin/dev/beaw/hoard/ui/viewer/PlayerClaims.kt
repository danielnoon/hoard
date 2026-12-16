// Who holds the viewer's player, with no Android types so host tests run it
// (docs/design/android.md, "The viewer").
package dev.beaw.hoard.ui.viewer

/**
 * The rules of the player's connection and of the claim on it, over a connection [P] made
 * elsewhere: open while any viewer is on the back stack ([acquire], [release]); asked for again
 * on the next [acquire] or [claim] after one failed or was lost; and held by the viewer shown
 * ([claim]). A viewer covered by a page but still on the back stack ([cover]) pauses what it
 * plays and keeps the claim, so coming back finds its item paused at its place; its going for
 * good ([unclaim], or [release] of a viewer that holds it) stops what it played. Out of sight
 * (the app in the background, the screen off) nothing changes: what plays plays on.
 * [connect] starts a connection and reports it to [connected] or [failed] with the number it
 * was given; one reported after it was let go of is not taken. [disconnect] lets go of the
 * connection, whether made or still coming; [stop] stops what [P] plays, [pause] pauses it;
 * [changed] says [player] or [owner] changed. On one thread.
 */
class PlayerClaims<P : Any>(
    private val connect: (attempt: Int) -> Unit,
    private val disconnect: () -> Unit,
    private val stop: (P) -> Unit,
    private val pause: (P) -> Unit,
    private val changed: () -> Unit = {},
) {
    /** The connection once made; null before, after it failed or was lost, and with no viewer. */
    var player: P? = null
        private set

    /** The viewer that holds the player. */
    var owner: Any? = null
        private set

    private var users = 0
    private var attempt = 0
    private var connecting = false

    /** A viewer came onto the back stack. */
    fun acquire() {
        users++
        connectIfNeeded()
    }

    /** The viewer [by] left the back stack: what it held stops; with none left, the connection goes. */
    fun release(by: Any) {
        unclaim(by)
        users = (users - 1).coerceAtLeast(0)
        if (users > 0) return
        owner = null
        player = null
        connecting = false
        attempt++
        disconnect()
        changed()
    }

    /** The connection [attempt] is made: false when it is no longer wanted, and the caller lets go of it. */
    fun connected(attempt: Int, made: P): Boolean {
        if (attempt != this.attempt || !connecting) return false
        connecting = false
        player = made
        changed()
        return true
    }

    /** The connection [attempt] could not be made: the next acquire or claim asks again. */
    fun failed(attempt: Int) {
        if (attempt != this.attempt || !connecting) return
        connecting = false
        disconnect()
    }

    /** The connection [lost] went (the session died): the next acquire or claim asks again. */
    fun disconnected(lost: P) {
        if (player !== lost) return
        player = null
        disconnect()
        changed()
    }

    /** The viewer [by] is shown and plays what it shows. */
    fun claim(by: Any) {
        owner = by
        changed()
        connectIfNeeded()
    }

    /** Whether the viewer [by] holds the player. */
    fun claimedBy(by: Any): Boolean = owner === by

    /** The viewer [by] is covered by a page and stays on the back stack: what it plays pauses, and it keeps the claim. */
    fun cover(by: Any) {
        if (owner !== by) return
        player?.let(pause)
    }

    /** The viewer [by] is gone for good: what it played stops. */
    fun unclaim(by: Any) {
        if (owner !== by) return
        owner = null
        changed()
        player?.let(stop)
    }

    private fun connectIfNeeded() {
        if (users == 0 || player != null || connecting) return
        connecting = true
        connect(++attempt)
    }
}
