package dev.beaw.hoard.ui.viewer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The viewer's gesture rules (docs/design/android-screens.md, "Touch" and "The viewer with a mouse"). */
class GesturesTest {
    private val slop = 21f

    @Test
    fun nothing_is_decided_within_the_first_8_dp() {
        assertEquals(DragIntent.None, dragIntent(0f, 0f, slop))
        assertEquals(DragIntent.None, dragIntent(14f, 14f, slop))
        assertEquals(DragIntent.None, dragIntent(0f, -20f, slop))
    }

    @Test
    fun sideways_pages_downwards_closes_and_upwards_is_the_details() {
        assertEquals(DragIntent.Page, dragIntent(22f, 5f, slop))
        assertEquals(DragIntent.Page, dragIntent(-22f, -5f, slop))
        assertEquals(DragIntent.Close, dragIntent(5f, 22f, slop))
        assertEquals(DragIntent.Up, dragIntent(-5f, -22f, slop))
        // As far sideways as down: the pager's.
        assertEquals(DragIntent.Page, dragIntent(16f, 16f, slop))
    }

    private val height = 2400f
    private val flick = 2625f

    @Test
    fun letting_go_past_a_third_closes_and_sooner_returns() {
        assertFalse(closes(height / 3f, height, 0f, flick))
        assertTrue(closes(height / 3f + 1f, height, 0f, flick))
        assertFalse(closes(100f, height, 500f, flick))
    }

    @Test
    fun a_flick_down_closes_from_anywhere_and_one_back_up_returns() {
        assertTrue(closes(30f, height, flick, flick))
        assertFalse(closes(height / 2f, height, -flick, flick))
    }

    @Test
    fun the_media_shrinks_and_the_black_fades_as_it_is_dragged() {
        assertEquals(1f, dragScale(0f, height))
        assertEquals(0.8f, dragScale(height / 2f, height), 0.0001f)
        assertEquals(0.6f, dragScale(height * 2f, height), 0.0001f)
        assertEquals(1f, dragBackdrop(0f, height))
        assertEquals(0f, dragBackdrop(height / 2f, height))
    }

    @Test
    fun a_double_tap_goes_to_full_size_or_twice_the_fit_and_back() {
        // A large picture fitted at a quarter: full size.
        assertEquals(DoubleTap.Zoom(1f), doubleTap(zoomed = false, fitScale = 0.25f))
        // Full size is less than twice the fit: twice the fit.
        assertEquals(DoubleTap.Zoom(1.6f), doubleTap(zoomed = false, fitScale = 0.8f))
        // A small picture enlarged to fit.
        assertEquals(DoubleTap.Zoom(4f), doubleTap(zoomed = false, fitScale = 2f))
        assertEquals(DoubleTap.Fit, doubleTap(zoomed = true, fitScale = 0.25f))
    }

    @Test
    fun a_picture_is_zoomed_in_once_past_the_fit() {
        assertFalse(zoomedIn(null))
        assertFalse(zoomedIn(0f))
        assertTrue(zoomedIn(0.1f))
        assertEquals(4f, MAX_ZOOM)
    }

    @Test
    fun the_previous_and_next_buttons_show_with_the_bars_while_the_pointer_moves_where_there_is_somewhere_to_go() {
        assertEquals(PrevNext(true, true), prevNextShown(hasPrevious = true, hasNext = true, barsShown = true, pointerMoving = true))
        assertEquals(PrevNext(false, true), prevNextShown(hasPrevious = false, hasNext = true, barsShown = true, pointerMoving = true))
        assertEquals(PrevNext(true, false), prevNextShown(hasPrevious = true, hasNext = false, barsShown = true, pointerMoving = true))
        assertEquals(PrevNext(false, false), prevNextShown(true, true, barsShown = false, pointerMoving = true))
        assertEquals(PrevNext(false, false), prevNextShown(true, true, barsShown = true, pointerMoving = false))
    }
}
