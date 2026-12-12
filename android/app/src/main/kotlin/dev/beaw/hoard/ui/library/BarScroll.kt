package dev.beaw.hoard.ui.library

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource

/**
 * How far the search bar has slid up, in pixels, from the grid's scrolling: up by what the
 * grid scrolls down, down at once by what it scrolls up, between 0 and [max], the bar
 * with its margins and the status bar (docs/design/android-screens.md, "The top level").
 */
class BarScroll : NestedScrollConnection {
    var hidden by mutableFloatStateOf(0f)
        private set

    /** The furthest the bar slides: its full height. */
    var max = 0f

    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
        hidden = (hidden - consumed.y).coerceIn(0f, max)
        return Offset.Zero
    }

    /** The bar is shown in full again. */
    fun reset() {
        hidden = 0f
    }
}
