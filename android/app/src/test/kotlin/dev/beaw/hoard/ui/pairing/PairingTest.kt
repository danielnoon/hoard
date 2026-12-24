package dev.beaw.hoard.ui.pairing

import dev.beaw.hoard.core.CodeKind
import dev.beaw.hoard.core.CodeLook
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.LibraryRole
import dev.beaw.hoard.core.PairingException
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.MemorySecrets
import dev.beaw.hoard.testing.PAIRING_LINK
import dev.beaw.hoard.testing.libraryId
import java.nio.file.Files
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * The pairing screens' logic on the host's JVM, over the real core with canned HTTP
 * (docs/design/android-screens.md, "When pairing does not work").
 */
class PairingTest {
    private val address = "http://10.0.0.5:4673"
    private val looked = LookedCode("lounge", address, "ann", LookedRole.Editor, LookedKind.Invite)

    private fun core(http: CannedHttp) =
        HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-pairing-test").toString(), null)

    @Test
    fun each_error_leads_to_its_page_while_looking_and_while_pairing() {
        val cases = listOf(
            PairingException.Used() to Problem.Used,
            PairingException.Expired() to Problem.Expired,
            PairingException.NotAHoardCode() to Problem.NotHoards,
            PairingException.NoAnswer("x", listOf(address), emptyList()) to Problem.NoAnswer(address),
            PairingException.Failed("x") to Problem.Failed,
            PairingException.Unreadable("x") to Problem.Failed,
            PairingException.Storage("x") to Problem.Storage,
            // Not a page of its own: pairing keeps it on the confirmation first.
            PairingException.InvalidDeviceName() to Problem.Failed,
        )
        for ((error, page) in cases) {
            assertEquals(page, problemFor(error, address, null))
            assertEquals(page, problemFor(error, address, looked))
        }
        // The library's name when known, else its host.
        assertEquals(Problem.UpdateApp("10.0.0.5"), problemFor(PairingException.UpdateApp(), address, null))
        assertEquals(Problem.UpdateApp("lounge"), problemFor(PairingException.UpdateApp(), address, looked))
        assertEquals(Problem.UpdateServer("lounge"), problemFor(PairingException.UpdateServer(), address, looked))
        assertEquals(
            Problem.NameTaken("lounge", "ann"),
            problemFor(PairingException.NameTaken(), address, looked),
        )
    }

    @Test
    fun a_code_of_kind_other_is_a_library_newer_than_the_app() {
        val look = CodeLook("lounge", libraryId("10.0.0.5"), address, null, "ann", LibraryRole.OTHER, CodeKind.OTHER, 1)
        assertNull(look.toLooked())
    }

    @Test
    fun a_text_that_is_not_a_link_is_not_hoards() = runBlocking {
        val result = Pairing(core(CannedHttp())).look("https://example.com")
        assertEquals(Looked.Failed(Problem.NotHoards), result)
    }

    @Test
    fun an_older_librarys_link_is_a_library_to_update_and_asks_nothing() = runBlocking {
        val http = CannedHttp()
        val gate = LocalNetworkGate({ error("looked up") }, { error("checked") })
        val link = PAIRING_LINK.replace("?to=", "?at=")
        assertNull(linkAddress(link))
        val result = Pairing(core(http), gate = gate).look(link) { error("asked") }
        assertEquals(Looked.Failed(Problem.UpdateServer("10.0.0.5")), result)
        assertEquals(emptyList<String>(), http.paths)
    }

    @Test
    fun a_link_with_several_addresses_pairs_and_the_first_is_the_one_checked() = runBlocking {
        val link = PAIRING_LINK.replace("&code=", "&to=http%3A%2F%2F10.0.0.6%3A4673&code=")
        assertEquals(address, linkAddress(link))
        val core = core(CannedHttp())
        assertEquals(Paired.Done, Pairing(core).pair(link, null, "Phone"))
        assertEquals(listOf(address, "http://10.0.0.6:4673"), core.state().libraries.single().addresses)
    }

    @Test
    fun an_address_is_said_in_words() {
        assertEquals(AddressInWords("100.101.12.7", 4673), addressInWords("http://100.101.12.7:4673"))
        assertEquals(AddressInWords("hoard.example", 443), addressInWords("https://hoard.example"))
        assertEquals(AddressInWords("hoard.example", 80), addressInWords("http://hoard.example/lib"))
    }

    @Test
    fun an_address_the_uri_class_cannot_read_is_still_said_in_words() {
        assertEquals(AddressInWords("my_host", 4673), addressInWords("http://my_host:4673"))
        assertEquals(AddressInWords("[::1]", 4673), addressInWords("http://[::1]:4673"))
        assertEquals(AddressInWords("[fe80::1]", 443), addressInWords("https://[fe80::1]"))
        assertEquals(AddressInWords("my_host", 443), addressInWords("https://my_host"))
    }

    @Test
    fun a_retried_pairing_keeps_the_codes_facts() = runBlocking {
        val http = CannedHttp()
        val pairing = Pairing(core(http))
        http.refusals["/api/codes/use"] = 409 to "name_taken"
        assertEquals(
            Paired.Failed(Problem.NameTaken("lounge", "ann")),
            pairing.pair(PAIRING_LINK, looked, "Phone"),
        )
        // Retried with what the code said: the same page, and a refused name is a refused name.
        http.refusals["/api/codes/use"] = 400 to "invalid_request"
        assertEquals(Paired.NameRefused, pairing.pair(PAIRING_LINK, looked, "Phone"))
    }

    @Test
    fun already_paired_is_said_when_a_listed_library_has_the_address() = runBlocking {
        val pairing = Pairing(core(CannedHttp()))
        assertNull(pairing.alreadyPaired(address))
        pairing.pair(PAIRING_LINK, looked, "Phone")
        val entry = pairing.alreadyPaired(address)!!
        assertEquals("lounge", entry.name)
        assertEquals("ann", entry.userName)
        assertNull(pairing.alreadyPaired("http://10.0.0.6:4673"))
    }

    @Test
    fun looking_and_then_pairing_gives_the_confirmation_and_a_listed_active_library() = runBlocking {
        val core = core(CannedHttp())
        val pairing = Pairing(core)
        val code = (pairing.look(PAIRING_LINK) as Looked.Code).code
        assertEquals(LookedCode("lounge", address, "ann", LookedRole.Editor, LookedKind.Device), code)
        assertEquals(Paired.Done, pairing.pair(PAIRING_LINK, code, "Phone"))
        assertEquals(listOf(listOf(address)), core.state().libraries.map { it.addresses })
        assertEquals(libraryId("10.0.0.5"), core.state().active)
    }

    @Test
    fun failures_lead_to_pages_through_the_core() = runBlocking {
        val http = CannedHttp()
        val pairing = Pairing(core(http))
        http.refusals["/api/codes/read"] = 409 to "code_used"
        assertEquals(Looked.Failed(Problem.Used), pairing.look(PAIRING_LINK))
        http.refusals["/api/codes/read"] = 409 to "code_expired"
        assertEquals(Looked.Failed(Problem.Expired), pairing.look(PAIRING_LINK))
        http.refusals.clear()
        http.apiVersion = 2
        assertEquals(Looked.Failed(Problem.UpdateApp("10.0.0.5")), pairing.look(PAIRING_LINK))
        http.apiVersion = 0
        assertEquals(Looked.Failed(Problem.UpdateServer("10.0.0.5")), pairing.look(PAIRING_LINK))
        http.apiVersion = 1
        http.down = true
        assertEquals(Looked.Failed(Problem.NoAnswer(address)), pairing.look(PAIRING_LINK))
        assertEquals(Paired.Failed(Problem.NoAnswer(address)), pairing.pair(PAIRING_LINK, looked, "Phone"))
        http.down = false
        http.refusals["/api/codes/use"] = 409 to "name_taken"
        assertEquals(
            Paired.Failed(Problem.NameTaken("lounge", "ann")),
            pairing.pair(PAIRING_LINK, looked, "Phone"),
        )
        // The library refusing the device's name stays on the confirmation.
        http.refusals["/api/codes/use"] = 400 to "invalid_request"
        assertEquals(Paired.NameRefused, pairing.pair(PAIRING_LINK, looked, "Phone"))
    }

    @Test
    fun the_decision_asks_only_for_a_local_address_without_the_permission() {
        assertEquals(true, mustAskFirst(local = true, holds = false))
        assertEquals(false, mustAskFirst(local = true, holds = true))
        assertEquals(false, mustAskFirst(local = false, holds = false))
        val noAnswer = Problem.NoAnswer(address)
        assertEquals(
            Problem.LocalNetwork("lounge", address),
            problemAfterFailure(noAnswer, local = true, holds = false, library = "lounge"),
        )
        assertEquals(noAnswer, problemAfterFailure(noAnswer, local = true, holds = true, library = null))
        assertEquals(noAnswer, problemAfterFailure(noAnswer, local = false, holds = false, library = null))
        assertEquals(Problem.Used, problemAfterFailure(Problem.Used, local = true, holds = false, library = null))
    }

    @Test
    fun the_flow_asks_before_any_request_and_a_refusal_is_the_page() = runBlocking {
        val http = CannedHttp()
        var holds = false
        val pairing = Pairing(core(http), gate = LocalNetworkGate({ true }, { holds }))
        var asked = 0
        // Refused: no request is made.
        val refused = pairing.look(PAIRING_LINK) { asked++; false }
        assertEquals(Looked.Failed(Problem.LocalNetwork(null, address)), refused)
        assertEquals(1, asked)
        assertEquals(Paired.Failed(Problem.LocalNetwork("lounge", address)), pairing.pair(PAIRING_LINK, looked, "Phone") { false })
        // Granted: the request goes on.
        assertEquals(true, pairing.look(PAIRING_LINK) { asked++; true } is Looked.Code)
        assertEquals(2, asked)
        // Held: never asked.
        holds = true
        assertEquals(true, pairing.look(PAIRING_LINK) { error("asked") } is Looked.Code)
    }

    @Test
    fun a_non_local_address_goes_straight_on() = runBlocking {
        val pairing = Pairing(core(CannedHttp()), gate = LocalNetworkGate({ false }, { false }))
        assertEquals(true, pairing.look(PAIRING_LINK) { error("asked") } is Looked.Code)
    }

    @Test
    fun no_answer_without_the_permission_at_a_local_address_is_the_permission_page() = runBlocking {
        val http = CannedHttp()
        http.down = true
        var holds = false
        val pairing = Pairing(core(http), gate = LocalNetworkGate({ true }, { holds }))
        assertEquals(
            Looked.Failed(Problem.LocalNetwork(null, address)),
            pairing.look(PAIRING_LINK) { true },
        )
        holds = true
        assertEquals(Looked.Failed(Problem.NoAnswer(address)), pairing.look(PAIRING_LINK))
    }

    @Test
    fun a_text_that_is_not_a_link_skips_the_gate() = runBlocking {
        val pairing = Pairing(core(CannedHttp()), gate = LocalNetworkGate({ error("looked up") }, { error("checked") }))
        assertEquals(Looked.Failed(Problem.NotHoards), pairing.look("not a link") { error("asked") })
    }
}
