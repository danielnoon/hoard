package dev.beaw.hoard.ui.library

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import org.junit.Assert.assertEquals
import org.junit.Test

class BarScrollTest {
    private fun BarScroll.scrollDown(px: Float) =
        onPostScroll(Offset(0f, -px), Offset.Zero, NestedScrollSource.UserInput)

    @Test
    fun a_bar_hidden_in_full_stays_hidden_when_the_column_grows() {
        val bar = BarScroll()
        bar.resize(100f)
        bar.scrollDown(500f)
        assertEquals(100f, bar.hidden, 0f)
        // The banner joins the bar.
        bar.resize(160f)
        assertEquals(160f, bar.hidden, 0f)
    }

    @Test
    fun a_bar_partly_hidden_keeps_its_offset_when_the_column_grows() {
        val bar = BarScroll()
        bar.resize(100f)
        bar.scrollDown(40f)
        bar.resize(160f)
        assertEquals(40f, bar.hidden, 0f)
    }

    @Test
    fun a_smaller_column_never_hides_more_than_it_is() {
        val bar = BarScroll()
        bar.resize(160f)
        bar.scrollDown(150f)
        bar.resize(100f)
        assertEquals(100f, bar.hidden, 0f)
    }

    @Test
    fun under_a_banner_that_stays_the_bar_slides_by_its_own_height_at_most() {
        val bar = BarScroll()
        // 160 in all, of which the top 60 do not move.
        bar.resize(160f, stays = 60f)
        bar.scrollDown(500f)
        assertEquals(100f, bar.hidden, 0f)
    }
}
