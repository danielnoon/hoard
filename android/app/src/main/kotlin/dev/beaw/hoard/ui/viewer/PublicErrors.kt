package dev.beaw.hoard.ui.viewer

import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.DeviceInfo
import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Metadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.Timeline
import androidx.media3.common.TrackSelectionParameters
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import androidx.media3.common.text.Cue
import androidx.media3.common.text.CueGroup
import androidx.media3.common.util.UnstableApi
import java.util.IdentityHashMap

/**
 * The session's player: [player] with every error it reports cut down to the error's code and
 * its own message, with no cause and no extras (docs/decisions/0067). Media3 sends a player's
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
        super.addListener(listeners.getOrPut(listener) { CutErrors(listener, ::cut) })
    }

    override fun removeListener(listener: Player.Listener) {
        listeners.remove(listener)?.let { super.removeListener(it) }
    }
}

/**
 * [listener], given every callback as it comes except an error, which it is given [cut]
 * ([PublicErrorsPlayer]). Every callback is written out: Kotlin's delegation by `by` does not
 * forward an interface's Java default methods, which all of [Player.Listener]'s are
 * (`PublicErrorsTest` checks none is missed).
 */
@OptIn(UnstableApi::class)
@Suppress("OVERRIDE_DEPRECATION", "DEPRECATION")
internal class CutErrors(
    private val listener: Player.Listener,
    private val cut: (PlaybackException) -> PlaybackException,
) : Player.Listener {
    override fun onPlayerError(error: PlaybackException) = listener.onPlayerError(cut(error))
    override fun onPlayerErrorChanged(error: PlaybackException?) = listener.onPlayerErrorChanged(error?.let(cut))

    override fun onEvents(player: Player, events: Player.Events) = listener.onEvents(player, events)
    override fun onTimelineChanged(timeline: Timeline, reason: Int) = listener.onTimelineChanged(timeline, reason)
    override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) = listener.onMediaItemTransition(mediaItem, reason)
    override fun onTracksChanged(tracks: Tracks) = listener.onTracksChanged(tracks)
    override fun onMediaMetadataChanged(mediaMetadata: MediaMetadata) = listener.onMediaMetadataChanged(mediaMetadata)
    override fun onPlaylistMetadataChanged(mediaMetadata: MediaMetadata) = listener.onPlaylistMetadataChanged(mediaMetadata)
    override fun onIsLoadingChanged(isLoading: Boolean) = listener.onIsLoadingChanged(isLoading)
    override fun onLoadingChanged(isLoading: Boolean) = listener.onLoadingChanged(isLoading)
    override fun onAvailableCommandsChanged(availableCommands: Player.Commands) = listener.onAvailableCommandsChanged(availableCommands)
    override fun onTrackSelectionParametersChanged(parameters: TrackSelectionParameters) = listener.onTrackSelectionParametersChanged(parameters)
    override fun onPlayerStateChanged(playWhenReady: Boolean, playbackState: Int) = listener.onPlayerStateChanged(playWhenReady, playbackState)
    override fun onPlaybackStateChanged(playbackState: Int) = listener.onPlaybackStateChanged(playbackState)
    override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) = listener.onPlayWhenReadyChanged(playWhenReady, reason)
    override fun onPlaybackSuppressionReasonChanged(reason: Int) = listener.onPlaybackSuppressionReasonChanged(reason)
    override fun onIsPlayingChanged(isPlaying: Boolean) = listener.onIsPlayingChanged(isPlaying)
    override fun onRepeatModeChanged(repeatMode: Int) = listener.onRepeatModeChanged(repeatMode)
    override fun onShuffleModeEnabledChanged(shuffleModeEnabled: Boolean) = listener.onShuffleModeEnabledChanged(shuffleModeEnabled)
    override fun onPositionDiscontinuity(reason: Int) = listener.onPositionDiscontinuity(reason)
    override fun onPositionDiscontinuity(oldPosition: Player.PositionInfo, newPosition: Player.PositionInfo, reason: Int) =
        listener.onPositionDiscontinuity(oldPosition, newPosition, reason)
    override fun onPlaybackParametersChanged(playbackParameters: PlaybackParameters) = listener.onPlaybackParametersChanged(playbackParameters)
    override fun onSeekBackIncrementChanged(seekBackIncrementMs: Long) = listener.onSeekBackIncrementChanged(seekBackIncrementMs)
    override fun onSeekForwardIncrementChanged(seekForwardIncrementMs: Long) = listener.onSeekForwardIncrementChanged(seekForwardIncrementMs)
    override fun onMaxSeekToPreviousPositionChanged(maxSeekToPreviousPositionMs: Long) =
        listener.onMaxSeekToPreviousPositionChanged(maxSeekToPreviousPositionMs)
    override fun onAudioSessionIdChanged(audioSessionId: Int) = listener.onAudioSessionIdChanged(audioSessionId)
    override fun onAudioAttributesChanged(audioAttributes: AudioAttributes) = listener.onAudioAttributesChanged(audioAttributes)
    override fun onVolumeChanged(volume: Float) = listener.onVolumeChanged(volume)
    override fun onSkipSilenceEnabledChanged(skipSilenceEnabled: Boolean) = listener.onSkipSilenceEnabledChanged(skipSilenceEnabled)
    override fun onDeviceInfoChanged(deviceInfo: DeviceInfo) = listener.onDeviceInfoChanged(deviceInfo)
    override fun onDeviceVolumeChanged(volume: Int, muted: Boolean) = listener.onDeviceVolumeChanged(volume, muted)
    override fun onVideoSizeChanged(videoSize: VideoSize) = listener.onVideoSizeChanged(videoSize)
    override fun onSurfaceSizeChanged(width: Int, height: Int) = listener.onSurfaceSizeChanged(width, height)
    override fun onRenderedFirstFrame() = listener.onRenderedFirstFrame()
    override fun onCues(cues: List<Cue>) = listener.onCues(cues)
    override fun onCues(cueGroup: CueGroup) = listener.onCues(cueGroup)
    override fun onMetadata(metadata: Metadata) = listener.onMetadata(metadata)
}
