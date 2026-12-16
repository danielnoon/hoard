package dev.beaw.hoard.ui

import android.view.RoundedCorner
import androidx.compose.animation.AnimatedContentTransitionScope
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.EnterExitState
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.shape.CornerSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import dev.beaw.hoard.ui.viewer.OVERLAY_ENTRY
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalView
import androidx.navigation3.runtime.NavEntryDecorator
import androidx.navigation3.ui.LocalNavAnimatedContentScope
import androidx.navigationevent.NavigationEvent
import androidx.navigationevent.NavigationEventTransitionState
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/**
 * Where a back gesture between pages stands, for [backGestureDecorator] to draw: Android's
 * own animation between activities ([gestureFrame], [settleFrame]), which Navigation 3's
 * predictive back does not draw. [follow] keeps it in step with the back events.
 */
@Stable
class BackMotion {
    enum class Phase { Idle, Gesture, Settling, Cancelling }

    var phase by mutableStateOf(Phase.Idle)
        private set

    /** Bumped at each gesture's start, so each page takes its part afresh. */
    var gesture by mutableStateOf(0)
        private set

    private var rawProgress by mutableFloatStateOf(0f)
    private var touchDy by mutableFloatStateOf(0f)
    private var fromLeftEdge by mutableStateOf(true)
    private val cancel = Animatable(0f)
    private val settle = Animatable(0f)

    /** The frame to draw now in [g], with the scrim's opacity [scrim]; null when idle. */
    fun frame(g: BackGeometry, scrim: Float): BackFrame? {
        val progress = when (phase) {
            Phase.Idle -> return null
            Phase.Gesture, Phase.Settling -> backGestureProgress(rawProgress)
            Phase.Cancelling -> backGestureProgress(rawProgress) * cancel.value
        }
        val held = gestureFrame(g, progress, touchDy, fromLeftEdge, scrim)
        return if (phase == Phase.Settling) settleFrame(g, held, settle.value, ::emphasized) else held
    }

    /**
     * Follows the back events in [states] until cancelled. [top] is the page on top of the
     * back stack: when it has changed by the frame after a gesture ends, the back was taken.
     */
    suspend fun follow(states: StateFlow<NavigationEventTransitionState>, top: () -> Any?): Nothing = coroutineScope {
        var startY = 0f
        var startTop: Any? = null
        var ending: Job? = null
        states.collect { state ->
            if (state is NavigationEventTransitionState.InProgress &&
                state.direction == NavigationEventTransitionState.TRANSITIONING_BACK
            ) {
                val event = state.latestEvent
                if (phase != Phase.Gesture) {
                    ending?.cancel()
                    startY = event.touchY
                    startTop = top()
                    fromLeftEdge = event.swipeEdge != NavigationEvent.EDGE_RIGHT
                    gesture++
                    phase = Phase.Gesture
                }
                rawProgress = event.progress
                touchDy = event.touchY - startY
            } else if (phase == Phase.Gesture) {
                ending = launch {
                    withFrameNanos { }
                    if (top() != startTop) {
                        phase = Phase.Settling
                        settle.snapTo(0f)
                        settle.animateTo(1f, tween(PAGE_MOVE_MILLIS, easing = LinearEasing))
                    } else {
                        // Back to where it began, in about the time Navigation 3 takes to put
                        // the page under away again.
                        phase = Phase.Cancelling
                        cancel.snapTo(1f)
                        val millis = (rawProgress * PAGE_MOVE_MILLIS).roundToInt().coerceAtLeast(1)
                        cancel.animateTo(0f, tween(millis, easing = FastOutSlowInEasing))
                    }
                    phase = Phase.Idle
                }
            }
        }
    }
}

/** Android's emphasized curve (`Interpolators.EMPHASIZED`), for the settle after a back. */
internal fun emphasized(t: Float): Float = EmphasizedEasing.transform(t)

private enum class Part { None, Closing, Entering }

/**
 * Draws each page's part in a back gesture: the page closing moved and shrunk with rounded
 * corners over a scrim, the page returned to moved and shrunk under it. Idle, it changes
 * nothing.
 */
@Composable
fun <T : Any> rememberBackGestureDecorator(motion: BackMotion, offsetPx: Float, marginPx: Float, dark: Boolean): NavEntryDecorator<T> {
    val view = LocalView.current
    val corner = view.rootWindowInsets?.getRoundedCorner(RoundedCorner.POSITION_TOP_LEFT)?.radius?.toFloat() ?: 0f
    val scrim = if (dark) BACK_SCRIM_DARK else BACK_SCRIM_LIGHT
    return remember(motion, offsetPx, marginPx, scrim, corner) {
        NavEntryDecorator { entry ->
            // An overlay (the viewer) draws its own back gesture, and nothing under it moves.
            if (entry.metadata[OVERLAY_ENTRY] == true) {
                entry.Content()
                return@NavEntryDecorator
            }
            val transition = LocalNavAnimatedContentScope.current.transition
            val held = remember { HeldPart() }
            val live = when {
                transition.currentState == EnterExitState.Visible && transition.targetState == EnterExitState.PostExit -> Part.Closing
                transition.currentState == EnterExitState.PreEnter && transition.targetState == EnterExitState.Visible -> Part.Entering
                else -> Part.None
            }
            // A page's part is fixed while the gesture runs and kept through what follows it.
            if (held.gesture != motion.gesture && motion.phase == BackMotion.Phase.Gesture && live != Part.None) {
                held.gesture = motion.gesture
                held.part = live
            }
            val part = if (motion.phase != BackMotion.Phase.Idle && held.gesture == motion.gesture) held.part else Part.None
            fun frameIn(w: Float, h: Float) = motion.frame(BackGeometry(w, h, offsetPx, marginPx), scrim)
            Box(
                Modifier
                    .fillMaxSize()
                    .then(
                        if (part == Part.Closing) {
                            Modifier.drawBehind { frameIn(size.width, size.height)?.let { drawRect(Color.Black.copy(alpha = it.scrim)) } }
                        } else {
                            Modifier
                        },
                    ),
            ) {
                Box(
                    Modifier
                        .fillMaxSize()
                        .graphicsLayer {
                            val f = if (part == Part.None) null else frameIn(size.width, size.height)
                            val place = when (part) {
                                Part.Closing -> f?.closing
                                Part.Entering -> f?.entering
                                Part.None -> null
                            }
                            if (f == null || place == null) {
                                scaleX = 1f; scaleY = 1f; translationX = 0f; translationY = 0f; alpha = 1f
                                shape = RectangleShape; clip = false
                            } else {
                                transformOrigin = TransformOrigin(0f, 0f)
                                scaleX = place.scale; scaleY = place.scale
                                translationX = place.left; translationY = place.top
                                alpha = if (part == Part.Closing) f.closingAlpha else 1f
                                // The layer is scaled after it is clipped: undo that for the corners.
                                shape = RoundedCornerShape(CornerSize(corner / place.scale))
                                clip = true
                            }
                        },
                ) { entry.Content() }
            }
        }
    }
}

private class HeldPart {
    var gesture = -1
    var part = Part.None
}

/**
 * Navigation 3's part in a back gesture: none of its own. It keeps both pages, the closing
 * one on top, for as long as a page move takes, and [rememberBackGestureDecorator] draws them.
 */
fun <T> AnimatedContentTransitionScope<T>.heldForBackGesture(): ContentTransform =
    (EnterTransition.None togetherWith fadeOut(tween(PAGE_MOVE_MILLIS, easing = { if (it < 1f) 0f else 1f })))
        .apply { targetContentZIndex = -1f }
