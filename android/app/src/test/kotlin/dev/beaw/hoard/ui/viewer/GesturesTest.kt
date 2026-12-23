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

    @Test
    fun a_swipe_up_opens_the_details_and_a_swipe_down_closes_them_before_it_closes_the_viewer() {
        assertEquals(DragAction.OpenDetails, dragAction(DragIntent.Up, detailsOpen = false, detailsSheet = true, zoomed = false))
        assertEquals(DragAction.Nothing, dragAction(DragIntent.Up, detailsOpen = true, detailsSheet = true, zoomed = false))
        assertEquals(DragAction.CloseViewer, dragAction(DragIntent.Close, detailsOpen = false, detailsSheet = true, zoomed = false))
        assertEquals(DragAction.CloseDetails, dragAction(DragIntent.Close, detailsOpen = true, detailsSheet = true, zoomed = false))
        // With the pane open a swipe down closes the viewer: only the sheet is closed first.
        assertEquals(DragAction.CloseViewer, dragAction(DragIntent.Close, detailsOpen = true, detailsSheet = false, zoomed = false))
        assertEquals(DragAction.Page, dragAction(DragIntent.Page, detailsOpen = true, detailsSheet = true, zoomed = false))
        assertEquals(DragAction.Nothing, dragAction(DragIntent.None, detailsOpen = false, detailsSheet = true, zoomed = false))
    }

    @Test
    fun while_zoomed_in_a_drag_only_pans() {
        for (intent in DragIntent.entries) {
            for (open in listOf(false, true)) assertEquals(DragAction.Nothing, dragAction(intent, open, detailsSheet = true, zoomed = true))
        }
    }

    /** One finger's moves over a fitted picture with the details closed, unless said otherwise. */
    private fun Swipe.go(dx: Float, dy: Float, fingers: Int = 1, open: Boolean = false, sheet: Boolean = true) =
        moved(dx, dy, fingers, detailsOpen = open, detailsSheet = sheet)

    @Test
    fun a_swipe_up_opens_the_details_once_and_never_becomes_the_pagers() {
        val swipe = Swipe(slop)
        assertEquals(SwipeMove.Watch, swipe.go(0f, -10f))
        assertEquals(SwipeMove.OpenDetails, swipe.go(2f, -15f))
        // The finger goes on sideways, then back down: still held, with the details now open.
        assertEquals(SwipeMove.Hold, swipe.go(300f, 0f, open = true))
        assertEquals(SwipeMove.Hold, swipe.go(0f, 400f, open = true))
        assertEquals(SwipeMove.Hold, swipe.go(-300f, 0f, fingers = 2, open = true))
        assertTrue(swipe.holds)
        assertFalse(swipe.follows)
    }

    @Test
    fun a_swipe_up_that_does_nothing_is_not_the_pagers_either() {
        val swipe = Swipe(slop)
        assertEquals(SwipeMove.Hold, swipe.go(0f, -25f, open = true))
        assertEquals(SwipeMove.Hold, swipe.go(300f, 0f, open = true))
    }

    @Test
    fun a_swipe_down_follows_the_finger_to_its_end_whichever_way_it_goes() {
        val swipe = Swipe(slop)
        assertEquals(SwipeMove.Watch, swipe.go(3f, 15f))
        assertEquals(SwipeMove.Follow, swipe.go(1f, 10f))
        assertEquals(4f to 25f, swipe.gone)
        assertEquals(SwipeMove.Follow, swipe.go(300f, 0f))
        assertEquals(SwipeMove.Follow, swipe.go(0f, -400f, fingers = 2))
        assertTrue(swipe.follows)
        assertEquals(304f to -375f, swipe.gone)
    }

    @Test
    fun a_swipe_down_closes_an_open_sheet_once_and_does_not_go_on_to_close_the_viewer() {
        val swipe = Swipe(slop)
        assertEquals(SwipeMove.CloseDetails, swipe.go(0f, 25f, open = true))
        assertEquals(SwipeMove.Hold, swipe.go(0f, 500f, open = false))
        assertFalse(swipe.follows)
    }

    @Test
    fun a_sideways_swipe_and_a_pinch_are_left_alone_to_their_end() {
        val page = Swipe(slop)
        assertEquals(SwipeMove.Leave, page.go(25f, 5f))
        assertEquals(SwipeMove.Leave, page.go(0f, 500f))
        val pinch = Swipe(slop)
        assertEquals(SwipeMove.Watch, pinch.go(0f, 5f))
        assertEquals(SwipeMove.Leave, pinch.go(0f, 1f, fingers = 2))
        assertEquals(SwipeMove.Leave, pinch.go(0f, 500f))
        assertFalse(page.holds || pinch.holds)
    }

    @Test
    fun a_mouse_drag_is_held_and_does_nothing() {
        for ((dx, dy) in listOf(25f to 0f, 0f to 25f, 0f to -25f)) {
            val swipe = Swipe(slop, mouse = true)
            assertEquals(SwipeMove.Hold, swipe.go(dx, dy))
            assertFalse(swipe.follows)
        }
    }

    private val height = 2400f
    private val distance = 147f
    private val flick = 2625f

    @Test
    fun letting_go_past_the_distance_closes_and_sooner_returns() {
        assertEquals(56f, CLOSE_DISTANCE_DP)
        assertFalse(closes(distance, distance, 0f, flick))
        assertTrue(closes(distance + 1f, distance, 0f, flick))
        assertFalse(closes(100f, distance, 500f, flick))
    }

    @Test
    fun a_flick_down_closes_from_anywhere_and_one_back_up_returns() {
        assertTrue(closes(30f, distance, flick, flick))
        assertFalse(closes(height / 2f, distance, -flick, flick))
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

    @Test
    fun the_zoom_limit_is_four_times_full_size_or_twice_the_fit_when_that_is_more() {
        // A 4000 px picture in a 1000 px window fits at a quarter: four times full size is the limit.
        val large = fitScale(4000f, 3000f, 1000f, 2000f)
        assertEquals(0.25f, large, 0.0001f)
        assertEquals(MAX_ZOOM, zoomLimit(large), 0.0001f)
        // A 200 px picture fits at five times its size: twice that, ten, is more than four.
        val small = fitScale(200f, 150f, 1000f, 2000f)
        assertEquals(5f, small, 0.0001f)
        assertEquals(10f, zoomLimit(small), 0.0001f)
        // So the double tap's twice the fit is always within the limit.
        val tap = doubleTap(zoomed = false, fitScale = small) as DoubleTap.Zoom
        assertTrue(tap.scale <= zoomLimit(small))
    }

    @Test
    fun the_bars_stay_while_a_menu_or_the_fetch_dialog_is_open() {
        assertTrue(idleHidesBars(menuOpen = false, dialogOpen = false))
        assertFalse(idleHidesBars(menuOpen = true, dialogOpen = false))
        assertFalse(idleHidesBars(menuOpen = false, dialogOpen = true))
        // Over a video or a sound the controls' own rule decides, a moving pointer being a touch.
        assertFalse(idleHidesBars(menuOpen = false, dialogOpen = false, plays = true))
    }

    @Test
    fun androids_bars_coming_back_after_being_seen_hidden_is_an_edge_swipe() {
        val swipe = EdgeSwipe()
        // Hoard's bars hidden; Android's still showing from before (a new window after a turn).
        assertFalse(swipe.barsVisible(visible = true, hoardHidden = true))
        // They hide as asked, then a swipe from the edge brings them back.
        assertFalse(swipe.barsVisible(visible = false, hoardHidden = true))
        assertTrue(swipe.barsVisible(visible = true, hoardHidden = true))
        // Once shown, a second sighting is not another swipe.
        assertFalse(swipe.barsVisible(visible = true, hoardHidden = true))
        // With Hoard's bars shown nothing is a swipe, and what was seen is forgotten.
        assertFalse(swipe.barsVisible(visible = false, hoardHidden = false))
        assertFalse(swipe.barsVisible(visible = true, hoardHidden = true))
    }
}
