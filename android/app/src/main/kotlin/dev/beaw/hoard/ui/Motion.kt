package dev.beaw.hoard.ui

import androidx.compose.animation.AnimatedContentTransitionScope
import androidx.compose.animation.AnimatedContentTransitionScope.SlideDirection
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.PathEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp

// Android's own page transition (AOSP's activity_{open,close}_{enter,exit}.xml): the page
// opened, or the page closed, is the top layer; it moves 96 dp and fades quickly, while the
// page under it moves 96 dp too and stays opaque.

/** How long the pages move. */
const val PAGE_MOVE_MILLIS = 450

/** How far both pages move, and how far left the page returned to by a back gesture starts. */
val PAGE_OFFSET = 96.dp

/** How close to the window's edge a page shrunk by the back gesture may come. */
val BACK_MARGIN = 8.dp

/** Android's `fast_out_extra_slow_in`, the emphasized easing. */
internal val EmphasizedEasing = PathEasing(
    PathParser()
        .parsePathString("M 0,0 C 0.05,0 0.133333,0.06 0.166666,0.4 C 0.208333,0.82 0.25,1 1,1")
        .toPath(),
)

/**
 * The transition between two pages, as Android draws it between activities. When
 * [forward] (a page opened) the new page comes in from the end, on top, fading in over its
 * first moments; the old one moves towards the start under it. Else (a page closed by the
 * back arrow or a back without a gesture) the closed page stays on top, moves towards the
 * end and fades out, and the one under it comes back from the start. Start and End follow
 * the layout direction. The back gesture is drawn by [rememberBackGestureDecorator].
 */
fun <T> AnimatedContentTransitionScope<T>.pageTransition(forward: Boolean, offsetPx: Int): ContentTransform {
    val towards = if (forward) SlideDirection.Start else SlideDirection.End
    // The lambdas get the full slide's offset, signed by its direction; keep the sign.
    val by = { full: Int -> if (full < 0) -offsetPx else offsetPx }
    val move = tween<IntOffset>(PAGE_MOVE_MILLIS, easing = EmphasizedEasing)
    val enter: EnterTransition
    val exit: ExitTransition
    if (forward) {
        enter = slideIntoContainer(towards, move, by) + fadeIn(tween(83, 50, LinearEasing))
        exit = slideOutOfContainer(towards, move, by)
    } else {
        enter = slideIntoContainer(towards, move, by)
        exit = slideOutOfContainer(towards, move, by) + fadeOut(tween(83, 35, LinearEasing))
    }
    return (enter togetherWith exit).apply {
        // The page opened is drawn over the old one; the page closed over the one it returns to.
        targetContentZIndex = if (forward) 1f else -1f
    }
}
