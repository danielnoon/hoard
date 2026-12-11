package dev.beaw.hoard.ui.pairing

import androidx.navigation3.runtime.NavKey
import dev.beaw.hoard.ui.ConfirmPairing
import dev.beaw.hoard.ui.FirstPairing
import dev.beaw.hoard.ui.Library
import dev.beaw.hoard.ui.PairAnother
import dev.beaw.hoard.ui.PairWithLink
import dev.beaw.hoard.ui.PairingProblem
import dev.beaw.hoard.ui.Scanner
import org.junit.Assert.assertEquals
import org.junit.Test

/** What pairing does to the back stack. */
class PairingStackTest {
    private fun code(name: String) = LookedCode(name, "http://h:1", "ann", LookedRole.Editor, LookedKind.Device)
    private fun confirm(link: String, origin: PairingOrigin, name: String = "lib") =
        ConfirmPairing(link, code(name), origin)

    @Test
    fun the_same_link_twice_leaves_one_entry() {
        val stack = mutableListOf<NavKey>(Library)
        stack.showLook("a", Looked.Code(code("lib")), PairingOrigin.External, replace = false)
        stack.showLook("a", Looked.Code(code("lib")), PairingOrigin.External, replace = false)
        assertEquals(listOf(Library, confirm("a", PairingOrigin.External)), stack)
        stack.leavePairing(PairingOrigin.External)
        assertEquals(listOf<NavKey>(Library), stack)
    }

    @Test
    fun a_newer_link_replaces_what_the_previous_one_pushed() {
        val stack = mutableListOf<NavKey>(Library)
        stack.showLook("a", Looked.Code(code("one")), PairingOrigin.External, replace = false)
        stack.showLook("b", Looked.Failed(Problem.Used), PairingOrigin.External, replace = false)
        assertEquals(listOf(Library, PairingProblem(Problem.Used, "b", PairingOrigin.External)), stack)
    }

    @Test
    fun back_from_a_link_page_pops_only_the_links_entries() {
        val first = confirm("p", PairingOrigin.Link)
        val stack = mutableListOf<NavKey>(FirstPairing, PairWithLink, first)
        stack.showLook("x", Looked.Failed(Problem.Used), PairingOrigin.External, replace = false)
        stack.leavePairing(PairingOrigin.External)
        assertEquals(listOf(FirstPairing, PairWithLink, first), stack)
    }

    @Test
    fun back_from_a_link_origin_page_goes_to_pair_with_a_link() {
        val stack = mutableListOf<NavKey>(
            FirstPairing,
            PairWithLink,
            PairingProblem(Problem.Failed, "p", PairingOrigin.Link),
        )
        stack.leavePairing(PairingOrigin.Link)
        assertEquals(listOf(FirstPairing, PairWithLink), stack)
    }

    @Test
    fun a_failed_pairing_page_carries_the_code_and_a_retried_refused_name_returns_to_the_confirmation() {
        val c = confirm("p", PairingOrigin.Link)
        val stack = mutableListOf<NavKey>(FirstPairing, PairWithLink, c)
        stack.afterPairing(Paired.Failed(Problem.Failed), "p", c.look, PairingOrigin.Link, "Phone")
        val page = PairingProblem(Problem.Failed, "p", PairingOrigin.Link, "Phone", c.look)
        assertEquals(listOf(FirstPairing, PairWithLink, page), stack)
        stack.afterPairing(Paired.NameRefused, "p", c.look, PairingOrigin.Link, "Phone")
        assertEquals(
            listOf(FirstPairing, PairWithLink, ConfirmPairing("p", c.look, PairingOrigin.Link, "Phone")),
            stack,
        )
        stack.afterPairing(Paired.Done, "p", c.look, PairingOrigin.Link, "Phone")
        assertEquals(listOf<NavKey>(Library), stack)
    }

    @Test
    fun a_look_from_the_scanner_goes_over_it_and_back_returns_to_it() {
        for (looked in listOf(Looked.Code(code("lib")), Looked.Failed(Problem.NotHoards))) {
            val stack = mutableListOf<NavKey>(FirstPairing, Scanner)
            stack.showLook("a", looked, PairingOrigin.Scanner, replace = false)
            assertEquals(3, stack.size)
            stack.leavePairing(PairingOrigin.Scanner)
            assertEquals(listOf(FirstPairing, Scanner), stack)
        }
    }

    @Test
    fun scan_another_code_from_an_external_page_leaves_its_entries_and_opens_the_scanner() {
        val page = PairingProblem(Problem.Used, "x", PairingOrigin.External)
        val stack = mutableListOf<NavKey>(FirstPairing, page)
        stack.scanAnother(hasCamera = true)
        assertEquals(listOf(FirstPairing, Scanner), stack)

        val noCamera = mutableListOf<NavKey>(FirstPairing, page)
        noCamera.scanAnother(hasCamera = false)
        assertEquals(listOf(FirstPairing, PairWithLink), noCamera)
    }

    @Test
    fun scan_another_code_over_a_scanner_already_there_does_not_push_a_second() {
        val stack = mutableListOf<NavKey>(FirstPairing, Scanner, confirm("x", PairingOrigin.External))
        stack.scanAnother(hasCamera = true)
        assertEquals(listOf(FirstPairing, Scanner), stack)
    }

    @Test
    fun opening_the_scanner_twice_pushes_one() {
        val stack = mutableListOf<NavKey>(FirstPairing)
        stack.openScanner()
        stack.openScanner()
        assertEquals(listOf(FirstPairing, Scanner), stack)
    }

    @Test
    fun scan_another_code_returns_to_a_scanner_deeper_in_the_stack() {
        val page = PairingProblem(Problem.Used, "x", PairingOrigin.External)
        val stack = mutableListOf<NavKey>(FirstPairing, Scanner, PairWithLink, page)
        stack.scanAnother(hasCamera = true)
        assertEquals(listOf(FirstPairing, Scanner), stack)
    }

    @Test
    fun opening_the_scanner_with_one_deeper_in_the_stack_returns_to_it() {
        val stack = mutableListOf<NavKey>(FirstPairing, Scanner, PairWithLink)
        stack.openScanner()
        assertEquals(listOf(FirstPairing, Scanner), stack)
    }

    @Test
    fun pair_another_opens_once_over_the_library_and_close_pops_it() {
        val stack = mutableListOf<NavKey>(Library)
        stack.openPairAnother()
        stack.openPairAnother()
        assertEquals(listOf(Library, PairAnother), stack)
        stack.closePairAnother()
        assertEquals(listOf<NavKey>(Library), stack)
        // Close with something over it, or twice in a fade, pops nothing else.
        stack.closePairAnother()
        assertEquals(listOf<NavKey>(Library), stack)
        stack.openPairAnother()
        stack.openScanner()
        stack.closePairAnother()
        assertEquals(listOf(Library, PairAnother, Scanner), stack)
    }

    @Test
    fun leaving_a_page_whose_pairing_started_from_pair_another_returns_to_it() {
        for (origin in listOf(PairingOrigin.Scanner, PairingOrigin.External)) {
            val stack = mutableListOf<NavKey>(Library, PairAnother)
            stack.showLook("a", Looked.Failed(Problem.Used), origin, replace = false)
            stack.leavePairing(origin)
            assertEquals(listOf(Library, PairAnother), stack)
        }
        val link = mutableListOf<NavKey>(Library, PairAnother, PairWithLink)
        link.showLook("a", Looked.Code(code("lib")), PairingOrigin.Link, replace = false)
        link.leavePairing(PairingOrigin.Link)
        assertEquals(listOf(Library, PairAnother, PairWithLink), link)
    }

    @Test
    fun pairing_from_pair_another_replaces_the_stack_with_the_library() {
        val c = confirm("p", PairingOrigin.Scanner)
        val stack = mutableListOf<NavKey>(Library, PairAnother, Scanner, c)
        stack.afterPairing(Paired.Done, "p", c.look, PairingOrigin.Scanner, "Phone")
        assertEquals(listOf<NavKey>(Library), stack)
    }
}
