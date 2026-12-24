package dev.beaw.hoard.ui.library

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource

/**
 * How far the top of the page (the banner when it shows, and the bar under it) has slid up,
 * in pixels, from the grid's scrolling: up by what the grid scrolls down, down at once by what
 * it scrolls up, between 0 and [max], the whole column with the bar's margins and the status
 * bar (docs/design/android-screens.md, "The top level"). The local network's banner is in that
 * column and does not move.
 */
class BarScroll : NestedScrollConnection {
    var hidden by mutableFloatStateOf(0f)
        private set

    /** The furthest the column slides: its full height, less what stays put. */
    var max = 0f
        private set

    /**
     * The column is now [height] tall (a banner came or went), of which the top [stays] do not
     * slide. A column that was hidden in
     * full stays so, or the part of it that grew would slide back on screen under the status bar.
     */
    fun resize(height: Float, stays: Float = 0f) {
        val newMax = (height - stays).coerceAtLeast(0f)
        val hiddenInFull = max > 0f && hidden >= max
        max = newMax
        hidden = if (hiddenInFull) newMax else hidden.coerceIn(0f, newMax)
    }

    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
        hidden = (hidden - consumed.y).coerceIn(0f, max)
        return Offset.Zero
    }

    /** The bar is shown in full again. */
    fun reset() {
        hidden = 0f
    }
}
