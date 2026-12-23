package dev.beaw.hoard.ui

import dev.beaw.hoard.testing.PAIRING_LINK
import dev.beaw.hoard.ui.pairing.LookedCode
import dev.beaw.hoard.ui.pairing.LookedKind
import dev.beaw.hoard.ui.pairing.LookedRole
import dev.beaw.hoard.ui.pairing.PairingOrigin
import dev.beaw.hoard.ui.pairing.Problem
import dev.beaw.hoard.ui.viewer.overlayContentKey
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The keys pushed over the viewer: each is its own, though it names what another does. */
class DestinationsTest {
    private val grid = GridRef.OfPlace("all")

    @Test
    fun a_viewer_over_an_equal_viewer_is_a_key_of_its_own() {
        val first = viewerOver(listOf(Library), "lib", grid, 3)
        val second = viewerOver(listOf(Library, first, placeOver(listOf(Library, first), "lib", "tag:1")), "lib", grid, 3)
        assertNotEquals(first, second)
        assertNotEquals(overlayContentKey(first), overlayContentKey(second))
        assertEquals(3L, second.position)
    }

    @Test
    fun a_place_over_an_equal_place_is_a_key_of_its_own() {
        val first = placeOver(listOf(Library), "lib", "tag:1")
        val second = placeOver(listOf(Library, first), "lib", "tag:1")
        assertNotEquals(first, second)
        assertEquals(first.place, second.place)
    }

    private val code = "ab".repeat(16)
    private val look = LookedCode("lounge", "http://10.0.0.5:4673", "ann", LookedRole.Editor, LookedKind.Invite)

    @Test
    fun the_pairing_keys_do_not_print_the_code_of_their_link() {
        val confirm = ConfirmPairing(PAIRING_LINK, look, PairingOrigin.External).toString()
        val problem = PairingProblem(Problem.Failed, PAIRING_LINK, PairingOrigin.External).toString()
        for (text in listOf(confirm, problem)) {
            assertFalse(text, text.contains(code))
            assertTrue(text, text.contains("10.0.0.5"))
        }
        assertTrue(PairingProblem(Problem.Failed, "not a link", PairingOrigin.Link).toString().contains("link=…"))
    }

    @Test
    fun two_keys_that_differ_only_in_their_link_have_different_content_keys() {
        val other = PAIRING_LINK.replace(code, "cd".repeat(16))
        val a = ConfirmPairing(PAIRING_LINK, look, PairingOrigin.External)
        val b = ConfirmPairing(other, look, PairingOrigin.External)
        assertEquals(a.toString(), b.toString())
        assertNotEquals(pairingContentKey(a), pairingContentKey(b))
        assertEquals(pairingContentKey(a), pairingContentKey(a.copy()))
        assertNotEquals(
            pairingContentKey(PairingProblem(Problem.Failed, PAIRING_LINK, PairingOrigin.Link)),
            pairingContentKey(PairingProblem(Problem.Failed, other, PairingOrigin.Link)),
        )
    }
}
