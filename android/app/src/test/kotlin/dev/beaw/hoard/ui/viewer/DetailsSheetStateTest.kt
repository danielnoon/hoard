package dev.beaw.hoard.ui.viewer

import androidx.compose.foundation.gestures.DraggableAnchors
import androidx.compose.foundation.gestures.FlingBehavior
import androidx.compose.foundation.gestures.ScrollScope
import androidx.compose.runtime.MonotonicFrameClock
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Where the details sheet comes to rest, on frames the test counts: the media above it is fitted by its place. */
class DetailsSheetStateTest {
    private val closedAt = 2000f
    private val halfAt = 1000f

    private fun sheet(at: SheetStop) = DetailsSheetState(at).apply {
        drag.updateAnchors(
            DraggableAnchors {
                SheetStop.Closed at closedAt
                SheetStop.Half at halfAt
                SheetStop.Full at 0f
            },
            at,
        )
    }

    /** Gives [frames] frames of 16 ms at once, then none, and says so. */
    private class Frames(private val frames: Int = Int.MAX_VALUE) : MonotonicFrameClock {
        val spent = CompletableDeferred<Unit>()
        private var given = 0
        override suspend fun <R> withFrameNanos(onFrame: (frameTimeNanos: Long) -> R): R {
            yield()
            if (given == frames) {
                spent.complete(Unit)
                awaitCancellation()
            }
            given++
            return onFrame(given * 16_000_000L)
        }
    }

    /** The sheet sent one way, and the other way after [frames] frames, as a second swipe or the button does. */
    private fun turnedBack(from: SheetStop, frames: Int): DetailsSheetState = sheet(from).also { sheet ->
        val opening = from == SheetStop.Closed
        runBlocking {
            val clock = Frames(frames)
            val first = launch(clock) { sheet.follow(opening, hasHalf = true) }
            clock.spent.await()
            assertTrue("on its way: ${sheet.drag.offset}", sheet.drag.offset > halfAt && sheet.drag.offset < closedAt)
            first.cancelAndJoin()
            withContext(Frames()) { sheet.follow(!opening, hasHalf = true) }
        }
    }

    @Test
    fun a_sheet_closed_again_as_it_starts_to_open_closes_all_the_way() {
        for (frames in 2..6) {
            val sheet = turnedBack(SheetStop.Closed, frames)
            assertEquals("after $frames frames", closedAt, sheet.drag.offset)
            assertTrue(sheet.shut)
        }
    }

    @Test
    fun a_sheet_opened_again_as_it_starts_to_close_opens_all_the_way() {
        for (frames in 2..6) {
            assertEquals("after $frames frames", halfAt, turnedBack(SheetStop.Half, frames).drag.offset)
        }
    }

    /** The viewer takes the sheet away once it is not [DetailsSheetState.showing], which ends whatever moves it. */
    @Test
    fun a_sheet_that_closes_is_shown_until_it_lies_shut_and_then_leaves_the_media_the_window() {
        val sheet = sheet(SheetStop.Half)
        val seen = mutableListOf<Pair<Float, Boolean>>()
        val watched = object : MonotonicFrameClock {
            private val frames = Frames()
            override suspend fun <R> withFrameNanos(onFrame: (frameTimeNanos: Long) -> R): R =
                frames.withFrameNanos(onFrame).also { seen += sheet.drag.offset to sheet.showing }
        }
        runBlocking(watched) { sheet.follow(open = false, hasHalf = true) }
        assertTrue("it moved: $seen", seen.count { (offset, _) -> offset > halfAt && offset < closedAt } > 3)
        assertEquals(emptyList<Any>(), seen.filter { (offset, showing) -> offset < closedAt && !showing })
        assertEquals(false, sheet.showing)
        assertEquals(0f, sheet.mediaBottom(closedAt, hasHalf = true))
        // The window grows while the sheet is away, and its place is not laid out anew.
        assertEquals(0f, sheet.mediaBottom(closedAt * 2, hasHalf = true))
    }

    /** A fling that goes straight to the nearest stop below, as a slow pull down let go past half way does. */
    private val downToClosed = object : FlingBehavior {
        override suspend fun ScrollScope.performFling(initialVelocity: Float): Float {
            scrollBy(closedAt)
            return 0f
        }
    }

    @Test
    fun a_sheet_pulled_shut_by_its_contents_is_shut_and_closes_the_details() = runBlocking(Frames()) {
        val sheet = sheet(SheetStop.Half)
        assertEquals(700f, sheet.pull(700f))
        assertNull("not let go yet", sheet.rest)
        sheet.letGo(0f, downToClosed)
        assertTrue(sheet.shut)
        assertEquals(false, sheet.moved(SheetStop.Closed, open = true))
        assertNull("told once", sheet.moved(SheetStop.Closed, open = true))
    }

    @Test
    fun a_fling_of_the_contents_that_carries_the_sheet_shut_closes_the_details() = runBlocking(Frames()) {
        val sheet = sheet(SheetStop.Full)
        // The contents took every pixel under the finger; the sheet gets what is left of the fling.
        sheet.letGo(4000f, downToClosed)
        assertEquals(false, sheet.moved(SheetStop.Closed, open = true))
    }

    @Test
    fun a_fling_of_the_contents_that_ends_as_the_viewer_closes_the_sheet_leaves_it_closing() = runBlocking {
        val sheet = sheet(SheetStop.Full)
        val upToFull = object : FlingBehavior {
            override suspend fun ScrollScope.performFling(initialVelocity: Float): Float {
                scrollBy(-closedAt)
                return 0f
            }
        }
        var frames = 0
        val clock = object : MonotonicFrameClock {
            private val given = Frames()
            override suspend fun <R> withFrameNanos(onFrame: (frameTimeNanos: Long) -> R): R {
                if (++frames == 4) this@runBlocking.launch { sheet.letGo(0f, upToFull) }.join()
                return given.withFrameNanos(onFrame)
            }
        }
        withContext(clock) { sheet.follow(open = false, hasHalf = true) }
        assertTrue(sheet.shut)
    }

    @Test
    fun a_finger_that_brings_the_sheet_to_the_other_stop_changes_the_details_and_the_viewer_moving_it_does_not() {
        val sheet = sheet(SheetStop.Half)
        assertNull(sheet.moved(SheetStop.Half, open = false))
        sheet.hold(true)
        assertNull("held", sheet.rest)
        sheet.hold(false)
        // Caught as it closed, and let go open.
        assertEquals(SheetStop.Half, sheet.rest)
        assertEquals(true, sheet.moved(SheetStop.Half, open = false))
        sheet.hold(true)
        sheet.hold(false)
        assertNull("where it was", sheet.moved(SheetStop.Half, open = true))
    }

    @Test
    fun a_sheet_opened_and_closed_with_nothing_in_the_way_comes_to_its_stops() = runBlocking(Frames()) {
        val sheet = sheet(SheetStop.Closed)
        sheet.follow(open = true, hasHalf = true)
        assertEquals(halfAt, sheet.drag.offset)
        sheet.follow(open = false, hasHalf = true)
        assertEquals(closedAt, sheet.drag.offset)
        sheet.follow(open = true, hasHalf = false)
        assertEquals(0f, sheet.drag.offset)
        // Open already, at the stop the person dragged it to: it stays there.
        sheet.follow(open = true, hasHalf = true)
        assertEquals(0f, sheet.drag.offset)
    }
}
