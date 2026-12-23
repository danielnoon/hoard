// The viewer's gesture rules, with no Android types so host tests run them
// (docs/design/android-screens.md, "Touch" and "The viewer with a mouse").
package dev.beaw.hoard.ui.viewer

import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max

/** How far a finger moves before a drag means anything, in dp: the first 8 dp decide. */
const val DRAG_SLOP_DP = 8f

/**
 * How far down the media is dragged, in dp, for letting go to close the viewer: the distance
 * past which Material lets go of a sheet or a swiped row (`BottomSheetDefaults`,
 * `SwipeToDismissBoxDefaults`).
 */
const val CLOSE_DISTANCE_DP = 56f

/** How fast a downward fling closes the viewer whatever its distance, in dp a second. */
const val FLICK_DP_PER_S = 1000f

/** The zoom limit, as a multiple of the picture's full size. */
const val MAX_ZOOM = 4f

/** How long the bars and the previous and next buttons stay after the pointer stops, in milliseconds. */
const val POINTER_IDLE_MS = 3000L

/** What a drag on the media means, decided by where it went in its first [DRAG_SLOP_DP]. */
enum class DragIntent {
    /** Not yet past the slop. */
    None,

    /** Sideways: the pager's. */
    Page,

    /** Downwards: closes the viewer. */
    Close,

    /** Upwards: opens the details. */
    Up,
}

/**
 * What a drag that has moved [dx] and [dy] pixels (down is positive) means, once it is past
 * [slopPx]. A drag as far sideways as down is the pager's. Decided once: the gesture keeps its
 * meaning until the finger lifts.
 */
fun dragIntent(dx: Float, dy: Float, slopPx: Float): DragIntent = when {
    hypot(dx, dy) < slopPx -> DragIntent.None
    abs(dx) >= abs(dy) -> DragIntent.Page
    dy > 0 -> DragIntent.Close
    else -> DragIntent.Up
}

/** What a decided drag on the media does, by [DragIntent], whether the details are open and whether the picture is zoomed in. */
enum class DragAction {
    /** Nothing: the drag is not the viewer's (a zoomed picture's pan, or an upward drag with the details open). */
    Nothing,

    /** The pager's. */
    Page,

    /** Follows the finger and closes the viewer or returns. */
    CloseViewer,

    /** Closes the details, not the viewer. */
    CloseDetails,

    /** Opens the details. */
    OpenDetails,
}

/**
 * What a drag with [intent] does: while the picture is zoomed in it only pans; a swipe down
 * with the details open as a sheet ([detailsSheet]) closes them rather than the viewer, and
 * with the pane open it closes the viewer; a swipe up opens them
 * (docs/design/android-screens.md, "Which gesture wins").
 */
fun dragAction(intent: DragIntent, detailsOpen: Boolean, detailsSheet: Boolean, zoomed: Boolean): DragAction = when {
    zoomed || intent == DragIntent.None -> DragAction.Nothing
    intent == DragIntent.Page -> DragAction.Page
    intent == DragIntent.Close -> if (detailsOpen && detailsSheet) DragAction.CloseDetails else DragAction.CloseViewer
    else -> if (detailsOpen) DragAction.Nothing else DragAction.OpenDetails
}

/**
 * Whether letting go of the media dragged [offsetY] pixels down, moving at [velocityY] pixels a
 * second, closes the viewer: a downward flick of [flickVelocity] or faster, or past
 * [distance] ([CLOSE_DISTANCE_DP]) unless flung back up. Otherwise it returns.
 */
fun closes(offsetY: Float, distance: Float, velocityY: Float, flickVelocity: Float): Boolean = when {
    velocityY >= flickVelocity -> true
    velocityY <= -flickVelocity -> false
    else -> offsetY > distance
}

/** What the viewer does with one move of a finger on the media, per [Swipe.moved]. */
enum class SwipeMove {
    /** Undecided: seen, and left for the pager and the picture to see too. */
    Watch,

    /** Not the viewer's, until every finger lifts: the pager's, or a pinch. */
    Leave,

    /** The viewer's, which nothing else sees, and does nothing. */
    Hold,

    /** The viewer's: the media follows the finger. */
    Follow,

    /** The viewer's: opens the details, then holds. */
    OpenDetails,

    /** The viewer's: closes the details, then holds. */
    CloseDetails,
}

/**
 * One gesture on the media, from the first finger down until every finger is up. Its first
 * [slopPx] decide what it is, and it stays that: an up or down swipe is the viewer's to its
 * end, whatever way the finger goes on, so the pager does not move under it; a sideways one is
 * the pager's to its end. A [mouse] drag does nothing, so it is held and does not page.
 */
class Swipe(private val slopPx: Float, private val mouse: Boolean = false) {
    private var x = 0f
    private var y = 0f
    private var decided: SwipeMove? = null

    /** Whether the media has followed the finger, and so is to be let go of ([SwipeMove.Follow]). */
    val follows: Boolean get() = decided == SwipeMove.Follow

    /** Whether the gesture is the viewer's, so nothing else sees the rest of it. */
    val holds: Boolean get() = decided == SwipeMove.Follow || decided == SwipeMove.Hold

    /** The finger moved by [dx] and [dy] pixels, with [fingers] on the media and the details as they are now. */
    fun moved(dx: Float, dy: Float, fingers: Int, detailsOpen: Boolean, detailsSheet: Boolean): SwipeMove {
        decided?.let {
            x += dx
            y += dy
            return it
        }
        // A second finger before the slop is a pinch.
        if (fingers > 1) return SwipeMove.Leave.also { decided = it }
        x += dx
        y += dy
        val intent = dragIntent(x, y, slopPx)
        if (intent == DragIntent.None) return SwipeMove.Watch
        val move = when {
            mouse -> SwipeMove.Hold
            else -> when (dragAction(intent, detailsOpen, detailsSheet, zoomed = false)) {
                DragAction.Page -> SwipeMove.Leave
                DragAction.CloseViewer -> SwipeMove.Follow
                DragAction.OpenDetails -> SwipeMove.OpenDetails
                DragAction.CloseDetails -> SwipeMove.CloseDetails
                DragAction.Nothing -> SwipeMove.Hold
            }
        }
        // The details open or close once; the rest of the swipe is held.
        decided = if (move == SwipeMove.OpenDetails || move == SwipeMove.CloseDetails) SwipeMove.Hold else move
        return move
    }

    /** How far the finger has gone since it came down, sideways and down. */
    val gone: Pair<Float, Float> get() = x to y
}

/** How far the media has shrunk with a drag [offsetY] down a window [windowHeight] high: to 60 % at its height. */
fun dragScale(offsetY: Float, windowHeight: Float): Float {
    if (windowHeight <= 0f) return 1f
    return 1f - 0.4f * (offsetY / windowHeight).coerceIn(0f, 1f)
}

/** How opaque the black behind the media is, with the media dragged [offsetY] down a window [windowHeight] high. */
fun dragBackdrop(offsetY: Float, windowHeight: Float): Float {
    if (windowHeight <= 0f) return 1f
    return 1f - (offsetY / (windowHeight / 2f)).coerceIn(0f, 1f)
}

/** What a double tap or a double click does. */
sealed interface DoubleTap {
    /** Back to fitting the window. */
    data object Fit : DoubleTap

    /** To [scale] times the picture's full size, at the point tapped. */
    data class Zoom(val scale: Float) : DoubleTap
}

/**
 * A double tap: from zoomed in, back to the fit; from the fit ([fitScale] times the picture's
 * full size), to full size ([fullScale]), or to twice the fit when full size is smaller than that.
 */
fun doubleTap(zoomed: Boolean, fitScale: Float, fullScale: Float = 1f): DoubleTap =
    if (zoomed) DoubleTap.Fit else DoubleTap.Zoom(max(fullScale, 2f * fitScale))

/** Whether a picture at [zoomFraction] (0 at the fit, 1 at the limit; null before it is laid out) is zoomed in. */
fun zoomedIn(zoomFraction: Float?): Boolean = (zoomFraction ?: 0f) > 0.005f

/** Which of the previous and next buttons a pointer shows. */
data class PrevNext(val previous: Boolean, val next: Boolean)

/**
 * The previous and next buttons: shown with the bars while a pointer moves over the viewer,
 * each absent where there is nowhere to go.
 */
fun prevNextShown(hasPrevious: Boolean, hasNext: Boolean, barsShown: Boolean, pointerMoving: Boolean): PrevNext {
    val shown = barsShown && pointerMoving
    return PrevNext(shown && hasPrevious, shown && hasNext)
}

/** The scale that fits a picture of [width] × [height] pixels whole in a box of [boxWidth] × [boxHeight]. */
fun fitScale(width: Float, height: Float, boxWidth: Float, boxHeight: Float): Float =
    minOf(boxWidth / width, boxHeight / height)

/**
 * How far a picture zooms, as a multiple of its full size: four times full size, or twice the
 * fit for a picture so small that this is more (docs/design/android-screens.md, "Zoom").
 */
fun zoomLimit(fitScale: Float): Float = maxOf(MAX_ZOOM, 2f * fitScale)

/**
 * Whether a still pointer hides the bars: not while a menu or the fetch dialog is open, and not
 * over a video or a sound ([plays]), whose controls follow their own rule ([controlsShown]).
 */
fun idleHidesBars(menuOpen: Boolean, dialogOpen: Boolean, plays: Boolean = false): Boolean = !menuOpen && !dialogOpen && !plays

/**
 * Tells a swipe from the edge, which brings Android's bars back while Hoard's are hidden, from
 * Android's bars as a new window first has them (after a turn): only bars seen hidden and then
 * visible again, while Hoard's are hidden, are a swipe.
 */
class EdgeSwipe {
    private var seenHidden = false

    /** Android's bars are now [visible], Hoard's [hoardHidden]; true when that is a swipe from the edge. */
    fun barsVisible(visible: Boolean, hoardHidden: Boolean): Boolean {
        if (!hoardHidden) {
            seenHidden = false
            return false
        }
        if (!visible) {
            seenHidden = true
            return false
        }
        val swipe = seenHidden
        seenHidden = false
        return swipe
    }
}
