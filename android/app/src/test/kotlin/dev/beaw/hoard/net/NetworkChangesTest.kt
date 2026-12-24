package dev.beaw.hoard.net

import org.junit.Assert.assertEquals
import org.junit.Test

/** Which reports of the default network are a change (docs/design/android.md, "Network"). */
class NetworkChangesTest {
    private var changed = 0
    private val changes = NetworkChanges { changed++ }

    @Test
    fun the_first_report_after_registering_is_no_change() {
        changes.report(1, false)
        assertEquals(0, changed)
    }

    @Test
    fun another_network_or_a_vpn_up_or_down_is_one_change_and_the_same_is_none() {
        changes.report(1, false)
        changes.report(1, false)
        assertEquals(0, changed)
        changes.report(2, false)
        assertEquals(1, changed)
        changes.report(2, true)
        assertEquals(2, changed)
        changes.report(2, true)
        assertEquals(2, changed)
        changes.report(2, false)
        assertEquals(3, changed)
    }

    @Test
    fun losing_the_network_is_a_change_and_the_next_is_another() {
        changes.report(1, false)
        changes.report(null, false)
        assertEquals(1, changed)
        changes.report(1, false)
        assertEquals(2, changed)
    }

    @Test
    fun with_no_network_at_the_start_the_first_one_to_come_is_a_change() {
        changes.start(hasNetwork = false)
        assertEquals(0, changed)
        changes.report(1, false)
        assertEquals(1, changed)
    }

    @Test
    fun with_a_network_at_the_start_the_first_report_is_still_no_change() {
        changes.start(hasNetwork = true)
        changes.report(1, false)
        assertEquals(0, changed)
    }
}
