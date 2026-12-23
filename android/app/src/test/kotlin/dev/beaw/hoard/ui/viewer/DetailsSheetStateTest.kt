package dev.beaw.hoard.ui.viewer

import androidx.compose.foundation.gestures.DraggableAnchors
import androidx.compose.runtime.MonotonicFrameClock
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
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
