package dev.beaw.hoard.ui.pairing

import dev.beaw.hoard.testing.PAIRING_LINK
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What the scanner does with the texts the camera reads, on a test clock. */
class ScannerTest {
    private var clock = 0L
    private val scan = ScanState { clock }

    @Test
    fun a_pairing_link_is_acted_on() {
        assertEquals(ScanEvent.Pairing(PAIRING_LINK), scan.read(PAIRING_LINK))
    }

    @Test
    fun other_text_gives_the_note_which_goes_after_three_seconds() {
        assertEquals(ScanEvent.NotHoards, scan.read("https://example.com"))
        assertTrue(scan.notHoardsShowing())
        clock = 2_999
        assertTrue(scan.notHoardsShowing())
        clock = 3_000
        assertFalse(scan.notHoardsShowing())
    }

    @Test
    fun while_a_code_is_acted_on_further_frames_are_ignored_until_resumed() {
        scan.read(PAIRING_LINK)
        assertNull(scan.read(PAIRING_LINK))
        assertNull(scan.read("https://example.com"))
        scan.resume()
        // It acts again only once it has been out of view for a second.
        scan.readAll(emptyList())
        clock = 1_000
        scan.readAll(emptyList())
        assertEquals(ScanEvent.Pairing(PAIRING_LINK), scan.read(PAIRING_LINK))
    }

    @Test
    fun the_same_text_read_again_while_its_note_shows_does_not_restart_the_three_seconds() {
        scan.read("nope")
        clock = 2_000
        assertNull(scan.read("nope"))
        clock = 3_000
        assertFalse(scan.notHoardsShowing())
        // Once it has gone, reading it again shows it again.
        assertEquals(ScanEvent.NotHoards, scan.read("nope"))
        assertTrue(scan.notHoardsShowing())
    }

    @Test
    fun a_pairing_link_among_several_codes_in_a_frame_wins() {
        assertEquals(
            ScanEvent.Pairing(PAIRING_LINK),
            scan.readAll(listOf("https://example.com", PAIRING_LINK, "other")),
        )
    }

    @Test
    fun several_other_codes_in_a_frame_give_the_note_once() {
        assertEquals(ScanEvent.NotHoards, scan.readAll(listOf("a", "b")))
        assertNull(scan.readAll(listOf("a", "b")))
        assertNull(scan.readAll(emptyList()))
    }

    @Test
    fun a_code_still_in_view_after_resuming_is_not_acted_on_again() {
        scan.read(PAIRING_LINK)
        scan.resume()
        assertNull(scan.readAll(listOf(PAIRING_LINK)))
    }

    @Test
    fun a_second_of_frames_without_the_code_lets_it_act_again() {
        scan.read(PAIRING_LINK)
        scan.resume()
        assertNull(scan.readAll(listOf(PAIRING_LINK)))
        assertNull(scan.readAll(emptyList()))
        clock = 1_000
        assertNull(scan.readAll(emptyList()))
        assertEquals(ScanEvent.Pairing(PAIRING_LINK), scan.readAll(listOf(PAIRING_LINK)))
    }

    @Test
    fun frames_too_blurred_to_read_do_not_let_a_code_in_view_act_again() {
        scan.read(PAIRING_LINK)
        scan.resume()
        // Never a second without it, though the frames without it add up to more.
        repeat(5) {
            assertNull(scan.readAll(emptyList()))
            clock += 999
            assertNull(scan.readAll(emptyList()))
            assertNull(scan.readAll(listOf(PAIRING_LINK)))
        }
    }

    @Test
    fun the_time_away_from_the_scanner_does_not_count_as_the_code_gone() {
        scan.read(PAIRING_LINK)
        scan.resume()
        assertNull(scan.readAll(emptyList()))
        clock = 60_000
        scan.resume()
        assertNull(scan.readAll(emptyList()))
        assertNull(scan.readAll(listOf(PAIRING_LINK)))
    }

    @Test
    fun a_frame_of_other_texts_also_lets_it_act_again() {
        scan.read(PAIRING_LINK)
        scan.resume()
        scan.readAll(listOf("https://example.com"))
        clock = 1_000
        scan.readAll(listOf("https://example.com"))
        assertEquals(ScanEvent.Pairing(PAIRING_LINK), scan.readAll(listOf(PAIRING_LINK)))
    }

    @Test
    fun a_different_pairing_link_acts_at_once() {
        scan.read(PAIRING_LINK)
        scan.resume()
        val other = PAIRING_LINK.replace("ab".repeat(16), "cd".repeat(16))
        assertEquals(ScanEvent.Pairing(other), scan.readAll(listOf(other)))
    }

    @Test
    fun a_frame_holding_the_code_acted_on_is_ignored_whole() {
        scan.read(PAIRING_LINK)
        scan.resume()
        assertNull(scan.readAll(listOf("https://example.com", PAIRING_LINK)))
        assertFalse(scan.notHoardsShowing())
    }

    @Test
    fun a_code_whose_action_never_ran_can_act_again() {
        scan.read(PAIRING_LINK)
        scan.forget(PAIRING_LINK)
        assertFalse(scan.acting)
        assertEquals(ScanEvent.Pairing(PAIRING_LINK), scan.readAll(listOf(PAIRING_LINK)))
    }

    @Test
    fun an_action_that_ran_leaves_the_code_acted_on() {
        var ran = 0
        scan.read(PAIRING_LINK)
        CoroutineScope(Job() + Dispatchers.Unconfined).actOn(scan, PAIRING_LINK) { ran++ }
        assertEquals(1, ran)
        assertTrue(scan.acting)
    }

    @Test
    fun a_code_read_as_the_screen_goes_is_forgotten() {
        // The scope is gone already, and in the second case goes before the action starts.
        val gone = CoroutineScope(Job() + Dispatchers.Unconfined).apply { cancel() }
        scan.read(PAIRING_LINK)
        gone.actOn(scan, PAIRING_LINK) { error("ran") }
        assertFalse(scan.acting)

        val queue = mutableListOf<Runnable>()
        val going = CoroutineScope(Job() + object : kotlinx.coroutines.CoroutineDispatcher() {
            override fun dispatch(context: kotlin.coroutines.CoroutineContext, block: Runnable) {
                queue.add(block)
            }
        })
        assertEquals(ScanEvent.Pairing(PAIRING_LINK), scan.readAll(listOf(PAIRING_LINK)))
        going.actOn(scan, PAIRING_LINK) { error("ran") }
        assertTrue(scan.acting)
        going.cancel()
        while (queue.isNotEmpty()) queue.removeAt(0).run()
        assertFalse(scan.acting)
        assertEquals(ScanEvent.Pairing(PAIRING_LINK), scan.readAll(listOf(PAIRING_LINK)))
    }

    @Test
    fun forgetting_another_text_changes_nothing() {
        scan.read(PAIRING_LINK)
        scan.forget("other")
        assertTrue(scan.acting)
    }

    @Test
    fun acting_is_true_from_a_code_acted_on_until_resumed() {
        assertFalse(scan.acting)
        scan.read(PAIRING_LINK)
        assertTrue(scan.acting)
        scan.resume()
        assertFalse(scan.acting)
    }

    @Test
    fun the_camera_page_follows_the_permission_and_the_camera() {
        assertEquals(CameraPage.Picture, cameraPage(granted = true, prompting = false, failed = false))
        assertEquals(CameraPage.Failed, cameraPage(granted = true, prompting = false, failed = true))
        assertEquals(CameraPage.Refused, cameraPage(granted = false, prompting = false, failed = false))
        assertEquals(CameraPage.Refused, cameraPage(granted = false, prompting = false, failed = true))
        assertEquals(CameraPage.None, cameraPage(granted = false, prompting = true, failed = false))
    }
}
