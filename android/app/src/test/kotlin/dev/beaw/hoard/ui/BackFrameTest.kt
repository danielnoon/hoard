package dev.beaw.hoard.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The back gesture's frames, as AOSP's cross-activity back animation draws them. */
class BackFrameTest {
    private val g = BackGeometry(width = 1000f, height = 2000f, enteringOffset = 300f, margin = 20f)
    private val eps = 0.01f

    private fun assertPlace(expected: PagePlace, actual: PagePlace) {
        assertEquals("left", expected.left, actual.left, eps)
        assertEquals("top", expected.top, actual.top, eps)
        assertEquals("scale", expected.scale, actual.scale, eps)
    }

    @Test
    fun at_the_start_the_closing_page_fills_the_window_and_the_entering_one_waits_to_its_left() {
        val f = gestureFrame(g, progress = 0f, touchDy = 500f, fromLeftEdge = false, scrim = 0.8f)
        assertPlace(PagePlace(0f, 0f, 1f), f.closing)
        assertPlace(PagePlace(-300f, 0f, 1f), f.entering)
        assertEquals(1f, f.closingAlpha, eps)
        assertEquals(0.8f, f.scrim, eps)
    }

    @Test
    fun from_the_right_edge_both_pages_shrink_about_their_centres() {
        val f = gestureFrame(g, progress = 1f, touchDy = 0f, fromLeftEdge = false, scrim = 0.2f)
        assertPlace(PagePlace(50f, 100f, 0.9f), f.closing)
        assertPlace(PagePlace(-250f, 100f, 0.9f), f.entering)
    }

    @Test
    fun from_the_left_edge_the_closing_page_shrinks_against_the_right_margin() {
        val f = gestureFrame(g, progress = 1f, touchDy = 0f, fromLeftEdge = true, scrim = 0.2f)
        assertPlace(PagePlace(1000f - 20f - 900f, 100f, 0.9f), f.closing)
        assertPlace(PagePlace(-250f, 100f, 0.9f), f.entering)
    }

    @Test
    fun halfway_the_pages_are_halfway() {
        val f = gestureFrame(g, progress = 0.5f, touchDy = 0f, fromLeftEdge = false, scrim = 0.2f)
        assertPlace(PagePlace(25f, 50f, 0.95f), f.closing)
        assertPlace(PagePlace(-275f, 50f, 0.95f), f.entering)
    }

    @Test
    fun both_pages_follow_the_finger_up_and_down_up_to_the_margin() {
        // Shrunk, the room above and below the page is 100 px; the margin leaves 80.
        val down = gestureFrame(g, progress = 1f, touchDy = 1000f, fromLeftEdge = false, scrim = 0.2f)
        assertEquals(180f, down.closing.top, eps)
        assertEquals(180f, down.entering.top, eps)
        val further = gestureFrame(g, progress = 1f, touchDy = 1800f, fromLeftEdge = false, scrim = 0.2f)
        assertEquals(180f, further.closing.top, eps)
        val up = gestureFrame(g, progress = 1f, touchDy = -1000f, fromLeftEdge = false, scrim = 0.2f)
        assertEquals(20f, up.closing.top, eps)
        // Decelerated: a quarter of the way (half of half the window) moves three quarters.
        val part = gestureFrame(g, progress = 1f, touchDy = 500f, fromLeftEdge = false, scrim = 0.2f)
        assertEquals(100f + 80f * 0.75f, part.closing.top, eps)
    }

    @Test
    fun before_the_pages_shrink_past_the_margin_they_do_not_move_up_or_down() {
        val f = gestureFrame(g, progress = 0.1f, touchDy = 1000f, fromLeftEdge = false, scrim = 0.2f)
        // At 0.99 scale the room is 10 px, inside the 20 px margin.
        assertEquals(10f, f.closing.top, eps)
    }

    @Test
    fun after_a_back_the_closing_page_moves_on_and_fades_out_and_the_entering_one_fills_the_window() {
        val from = gestureFrame(g, progress = 1f, touchDy = 1000f, fromLeftEdge = false, scrim = 0.8f)
        val start = settleFrame(g, from, 0f) { it }
        assertPlace(from.closing, start.closing)
        assertPlace(from.entering, start.entering)
        assertEquals(1f, start.closingAlpha, eps)
        assertEquals(0.8f, start.scrim, eps)

        assertEquals(0.5f, settleFrame(g, from, 0.1f) { it }.closingAlpha, eps)
        assertEquals(0f, settleFrame(g, from, 0.2f) { it }.closingAlpha, eps)

        val end = settleFrame(g, from, 1f) { it }
        assertPlace(PagePlace(50f + 300f, 0f, 1f), end.closing)
        assertPlace(PagePlace(0f, 0f, 1f), end.entering)
        assertEquals(0f, end.scrim, eps)
    }

    @Test
    fun the_settle_follows_the_curve_it_is_given() {
        val from = gestureFrame(g, progress = 1f, touchDy = 0f, fromLeftEdge = false, scrim = 0.8f)
        val f = settleFrame(g, from, 0.5f) { 1f }
        assertPlace(PagePlace(0f, 0f, 1f), f.entering)
        // The fade and the scrim go by the linear time, not the curve.
        assertEquals(0f, f.closingAlpha, eps)
        assertEquals(0.4f, f.scrim, eps)
    }

    @Test
    fun the_gesture_curve_runs_from_0_to_1_and_never_back() {
        assertEquals(0f, backGestureProgress(0f), eps)
        assertEquals(1f, backGestureProgress(1f), eps)
        var last = 0f
        for (i in 1..100) {
            val v = backGestureProgress(i / 100f)
            assertTrue("at ${i / 100f}", v >= last - 1e-4f)
            last = v
        }
        // PathInterpolator(0.1, 0.1, 0, 1) is well ahead of the finger halfway.
        assertTrue(backGestureProgress(0.5f) > 0.8f)
    }

    @Test
    fun a_straight_bezier_is_the_identity() {
        for (x in listOf(0.1f, 0.25f, 0.5f, 0.9f)) {
            assertEquals(x, cubicBezier(1f / 3, 1f / 3, 2f / 3, 2f / 3, x), 1e-3f)
        }
    }
}
