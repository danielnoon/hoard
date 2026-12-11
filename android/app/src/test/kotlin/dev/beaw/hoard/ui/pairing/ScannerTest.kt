package dev.beaw.hoard.ui.pairing

import dev.beaw.hoard.testing.PAIRING_LINK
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
}
