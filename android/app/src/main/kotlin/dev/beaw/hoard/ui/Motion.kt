package dev.beaw.hoard.ui

import androidx.compose.animation.AnimatedContentTransitionScope
import androidx.compose.animation.AnimatedContentTransitionScope.SlideDirection
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.core.FastOutLinearInEasing
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.LinearOutSlowInEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp

/** Material's shared axis X: the whole change takes this long. */
const val SHARED_AXIS_MILLIS = 300

/** How far both pages move. */
val SHARED_AXIS_OFFSET = 30.dp

/** The part of it in which the old page fades out; the new one fades in over the rest. */
private const val FADE_OUT_MILLIS = 90

/**
 * Material's shared axis transition on the X axis, between two pages: both move [offsetPx]
 * sideways while the old one fades out and the new one fades in. When [forward] (a page
 * pushed), the new page comes in from the end and both move towards the start; else (a
 * page popped) the other way. Start and End follow the layout direction, so it mirrors in
 * right-to-left languages.
 */
fun <T> AnimatedContentTransitionScope<T>.sharedAxisX(forward: Boolean, offsetPx: Int): ContentTransform {
    val towards = if (forward) SlideDirection.Start else SlideDirection.End
    // The lambdas get the full slide's offset, signed by its direction; keep the sign.
    val by = { full: Int -> if (full < 0) -offsetPx else offsetPx }
    val slide = tween<IntOffset>(SHARED_AXIS_MILLIS, easing = FastOutSlowInEasing)
    val enter = slideIntoContainer(towards, slide, by) +
        fadeIn(tween(SHARED_AXIS_MILLIS - FADE_OUT_MILLIS, FADE_OUT_MILLIS, LinearOutSlowInEasing))
    val exit = slideOutOfContainer(towards, slide, by) +
        fadeOut(tween(FADE_OUT_MILLIS, easing = FastOutLinearInEasing))
    return enter togetherWith exit
}
