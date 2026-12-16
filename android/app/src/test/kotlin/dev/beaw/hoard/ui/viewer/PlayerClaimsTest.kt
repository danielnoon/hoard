package dev.beaw.hoard.ui.viewer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/** Who holds the viewer's player (docs/design/android.md, "The viewer"): the connection's and the claim's rules. */
class PlayerClaimsTest {
    private class Player(val name: String)

    private val asked = mutableListOf<Int>()
    private var disconnects = 0
    private val stopped = mutableListOf<Player>()
    private val paused = mutableListOf<Player>()
    private val claims = PlayerClaims<Player>(
        connect = { asked.add(it) },
        disconnect = { disconnects++ },
        stop = { stopped.add(it) },
        pause = { paused.add(it) },
    )
    private val viewer = Any()
    private val other = Any()

    @Test
    fun the_first_viewer_asks_for_the_connection_and_the_last_to_go_lets_it_go() {
        claims.acquire()
        claims.acquire()
        assertEquals(1, asked.size)
        val p = Player("a")
        assertTrue(claims.connected(asked.last(), p))
        assertSame(p, claims.player)
        claims.release(viewer)
        assertSame(p, claims.player)
        assertEquals(0, disconnects)
        claims.release(other)
        assertNull(claims.player)
        assertEquals(1, disconnects)
    }

    @Test
    fun a_connection_that_comes_after_it_was_let_go_of_is_not_taken() {
        claims.acquire()
        val first = asked.last()
        claims.release(viewer)
        assertFalse(claims.connected(first, Player("late")))
        assertNull(claims.player)
        // Asked again, an answer to the earlier asking is not this one's.
        claims.acquire()
        assertEquals(2, asked.size)
        assertFalse(claims.connected(first, Player("late")))
        assertTrue(claims.connected(asked.last(), Player("b")))
    }

    @Test
    fun after_a_failure_the_next_acquire_or_claim_asks_again() {
        claims.acquire()
        claims.failed(asked.last())
        assertNull(claims.player)
        assertEquals(1, asked.size)
        claims.claim(viewer)
        assertEquals(2, asked.size)
        claims.failed(asked.last())
        claims.acquire()
        assertEquals(3, asked.size)
        assertTrue(claims.connected(asked.last(), Player("c")))
    }

    @Test
    fun a_connection_lost_is_cleared_and_asked_for_again_on_the_next_claim() {
        claims.acquire()
        val p = Player("a")
        claims.connected(asked.last(), p)
        claims.disconnected(Player("someone else's"))
        assertSame(p, claims.player)
        claims.disconnected(p)
        assertNull(claims.player)
        assertEquals(1, asked.size)
        claims.claim(viewer)
        assertEquals(2, asked.size)
    }

    @Test
    fun the_viewer_shown_holds_the_player_and_its_going_stops_what_it_played() {
        claims.acquire()
        val p = Player("a")
        claims.connected(asked.last(), p)
        claims.claim(viewer)
        assertTrue(claims.claimedBy(viewer))
        // Another viewer over it takes the claim; the one under going does not stop it.
        claims.claim(other)
        claims.unclaim(viewer)
        assertTrue(claims.claimedBy(other))
        assertEquals(emptyList<Player>(), stopped)
        claims.unclaim(other)
        assertFalse(claims.claimedBy(other))
        assertEquals(listOf(p), stopped)
        // Without a viewer on the back stack there is no claim to keep, nor anything to ask for.
        claims.claim(viewer)
        claims.release(other)
        assertFalse(claims.claimedBy(viewer))
        claims.claim(viewer)
        assertEquals(1, asked.size)
    }

    private fun connectedAndClaimed(): Player {
        claims.acquire()
        val p = Player("a")
        claims.connected(asked.last(), p)
        claims.claim(viewer)
        return p
    }

    @Test
    fun a_viewer_covered_by_a_page_pauses_what_it_plays_and_keeps_the_claim() {
        val p = connectedAndClaimed()
        claims.cover(viewer)
        assertEquals(listOf(p), paused)
        assertEquals(emptyList<Player>(), stopped)
        assertTrue(claims.claimedBy(viewer))
        assertSame(p, claims.player)
        // Coming back, it claims again and nothing is paused or stopped by it.
        claims.claim(viewer)
        assertTrue(claims.claimedBy(viewer))
        assertEquals(listOf(p), paused)
        assertEquals(emptyList<Player>(), stopped)
        // A viewer that does not hold the claim pauses nothing when covered.
        claims.cover(other)
        assertEquals(listOf(p), paused)
    }

    @Test
    fun another_viewer_may_claim_while_one_is_covered_and_the_first_claims_again_on_its_return() {
        val p = connectedAndClaimed()
        claims.cover(viewer)
        claims.acquire()
        claims.claim(other)
        assertTrue(claims.claimedBy(other))
        // The other goes for good: what it played stops.
        claims.unclaim(other)
        claims.release(other)
        assertEquals(listOf(p), stopped)
        // The covered one is back and holds the player again.
        claims.claim(viewer)
        assertTrue(claims.claimedBy(viewer))
        assertSame(p, claims.player)
    }

    @Test
    fun a_covered_viewer_that_goes_for_good_stops_what_it_played() {
        val p = connectedAndClaimed()
        claims.cover(viewer)
        claims.unclaim(viewer)
        assertFalse(claims.claimedBy(viewer))
        assertEquals(listOf(p), stopped)
    }

    @Test
    fun a_covered_viewer_popped_without_coming_back_stops_what_it_played_as_it_is_released() {
        val p = connectedAndClaimed()
        claims.acquire()
        claims.cover(viewer)
        // Another viewer still on the back stack keeps the connection; the covered one's release stops its item.
        claims.release(viewer)
        assertEquals(listOf(p), stopped)
        assertFalse(claims.claimedBy(viewer))
        assertSame(p, claims.player)
        assertEquals(0, disconnects)
        // A viewer released while another holds the claim stops nothing.
        val third = Any()
        claims.claim(other)
        claims.acquire()
        claims.release(third)
        assertEquals(listOf(p), stopped)
        assertTrue(claims.claimedBy(other))
    }
}
