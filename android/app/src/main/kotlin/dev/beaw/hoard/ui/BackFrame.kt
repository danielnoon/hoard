package dev.beaw.hoard.ui

import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

// The back gesture between pages, as Android's Window Manager Shell draws it between
// activities (AOSP, libs/WindowManager/Shell/.../back/CrossActivityBackAnimation.kt and
// DefaultCrossActivityBackAnimation.kt). No Android types, so host tests can hold it.

/** How small the pages get under the gesture. */
const val BACK_MAX_SCALE = 0.9f

/** The scrim over the page returned to: black at this opacity in a light theme... */
const val BACK_SCRIM_LIGHT = 0.2f

/** ...and at this in a dark one. */
const val BACK_SCRIM_DARK = 0.8f

/** A page's place: its top-left corner, in px from the window's, and its scale. */
data class PagePlace(val left: Float, val top: Float, val scale: Float)

/** What the gesture draws in one frame. */
data class BackFrame(
    val closing: PagePlace,
    val closingAlpha: Float,
    val entering: PagePlace,
    /** The scrim's opacity, over everything under the closing page. */
    val scrim: Float,
)

/** The window and the distances the frames are drawn in, all in px. */
data class BackGeometry(
    val width: Float,
    val height: Float,
    /** How far left of the window the page returned to starts: 96 dp. */
    val enteringOffset: Float,
    /** How close to the window's edge a shrunk page may come: 8 dp. */
    val margin: Float,
)

/** Android's `BACK_GESTURE` curve, `PathInterpolator(0.1, 0.1, 0, 1)`, for the gesture's raw progress. */
fun backGestureProgress(raw: Float): Float = cubicBezier(0.1f, 0.1f, 0f, 1f, raw.coerceIn(0f, 1f))

/**
 * The frame while the finger is down, at [progress] (already through [backGestureProgress]),
 * with the finger [touchDy] px below where it began (above when negative).
 * [fromLeftEdge] is a gesture from the left edge, or from no edge.
 *
 * The closing page shrinks towards [BACK_MAX_SCALE]: about its centre for a gesture from the
 * right edge, and against the right margin for one from the left. The entering page starts
 * [BackGeometry.enteringOffset] to the left and shrinks about its own centre in step. Both
 * follow the finger up and down, decelerating, never past the margin.
 */
fun gestureFrame(g: BackGeometry, progress: Float, touchDy: Float, fromLeftEdge: Boolean, scrim: Float): BackFrame {
    val p = progress.coerceIn(0f, 1f)
    val shrunkW = g.width * BACK_MAX_SCALE
    val shrunkTop = (g.height - g.height * BACK_MAX_SCALE) / 2f
    val closingTargetLeft = if (fromLeftEdge) g.width - g.margin - shrunkW else (g.width - shrunkW) / 2f
    val scale = lerp(1f, BACK_MAX_SCALE, p)
    val dy = yShift(g, g.height * scale, touchDy)
    val closing = PagePlace(lerp(0f, closingTargetLeft, p), lerp(0f, shrunkTop, p) + dy, scale)
    val enteringTargetLeft = -g.enteringOffset + (g.width - shrunkW) / 2f
    val entering = PagePlace(lerp(-g.enteringOffset, enteringTargetLeft, p), lerp(0f, shrunkTop, p) + dy, scale)
    return BackFrame(closing, 1f, entering, scrim)
}

/**
 * The frame after the gesture is let go and the back taken, [linear] of the way through
 * (0 to 1, before the [emphasized] curve), from the gesture's last frame [from]. The
 * closing page moves [BackGeometry.enteringOffset] further right as it grows back, fading
 * out over the first fifth; the entering page grows back into the window; the scrim fades.
 */
fun settleFrame(g: BackGeometry, from: BackFrame, linear: Float, emphasized: (Float) -> Float): BackFrame {
    val t = linear.coerceIn(0f, 1f)
    val e = emphasized(t)
    val c = from.closing
    val closing = PagePlace(lerp(c.left, c.left + g.enteringOffset, e), lerp(c.top, 0f, e), lerp(c.scale, 1f, e))
    val n = from.entering
    val entering = PagePlace(lerp(n.left, 0f, e), lerp(n.top, 0f, e), lerp(n.scale, 1f, e))
    return BackFrame(closing, max(1f - t * 5f, 0f), entering, from.scrim * (1f - t))
}

/** AOSP's `getYOffset`: the finger's move, up to half the window, decelerated, within the margin. */
private fun yShift(g: BackGeometry, pageHeight: Float, touchDy: Float): Float {
    val half = g.height / 2f
    val ratio = min(half, abs(touchDy)) / half
    val decelerated = 1f - (1f - ratio) * (1f - ratio)
    val room = max(0f, (g.height - pageHeight) / 2f - g.margin)
    return room * decelerated * (if (touchDy < 0f) -1f else 1f)
}

private fun lerp(a: Float, b: Float, t: Float) = a + (b - a) * t

/** A cubic Bézier easing from (0,0) to (1,1) through ([x1],[y1]) and ([x2],[y2]), at [x]. */
internal fun cubicBezier(x1: Float, y1: Float, x2: Float, y2: Float, x: Float): Float {
    if (x <= 0f) return 0f
    if (x >= 1f) return 1f
    fun at(a: Float, b: Float, s: Float) = 3f * (1 - s) * (1 - s) * s * a + 3f * (1 - s) * s * s * b + s * s * s
    var lo = 0f
    var hi = 1f
    var s = x
    repeat(40) {
        val v = at(x1, x2, s)
        if (abs(v - x) < 1e-5f) return at(y1, y2, s)
        if (v < x) lo = s else hi = s
        s = (lo + hi) / 2f
    }
    return at(y1, y2, s)
}
