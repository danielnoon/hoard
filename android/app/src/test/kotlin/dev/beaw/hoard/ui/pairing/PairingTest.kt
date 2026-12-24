package dev.beaw.hoard.ui.pairing

import dev.beaw.hoard.core.CodeKind
import dev.beaw.hoard.core.CodeLook
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.LibraryRole
import dev.beaw.hoard.core.PairingException
import dev.beaw.hoard.core.pairingLink
import dev.beaw.hoard.net.LocalNetworkGate
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.MemorySecrets
import dev.beaw.hoard.testing.PAIRING_LINK
import dev.beaw.hoard.testing.libraryId
import java.nio.file.Files
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * The pairing screens' logic on the host's JVM, over the real core with canned HTTP
 * (docs/design/android-screens.md, "When pairing does not work").
 */
class PairingTest {
    private val address = "http://10.0.0.5:4673"
    private val looked = LookedCode("lounge", address, "ann", LookedRole.Editor, LookedKind.Invite)

    private fun core(http: CannedHttp, gate: LocalNetworkGate? = null) =
        HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-pairing-test").toString(), null, gate)

    @Test
    fun each_error_leads_to_its_page_while_looking_and_while_pairing() {
        val cases = listOf(
            PairingException.Used() to Problem.Used,
            PairingException.Expired() to Problem.Expired,
            PairingException.NotAHoardCode() to Problem.NotHoards,
            PairingException.NoAnswer("x", listOf(address), emptyList()) to Problem.NoAnswer(listOf(address)),
            PairingException.Failed("x") to Problem.Failed,
            PairingException.Unreadable("x") to Problem.Failed,
            PairingException.Storage("x") to Problem.Storage,
            // Not a page of its own: pairing keeps it on the confirmation first.
            PairingException.InvalidDeviceName() to Problem.Failed,
        )
        for ((error, page) in cases) {
            assertEquals(page, problemFor(error, listOf(address), null))
            assertEquals(page, problemFor(error, listOf(address), looked))
        }
        // The library's name when known, else its host.
        assertEquals(Problem.UpdateApp("10.0.0.5"), problemFor(PairingException.UpdateApp(), listOf(address), null))
        assertEquals(Problem.UpdateApp("lounge"), problemFor(PairingException.UpdateApp(), listOf(address), looked))
        assertEquals(Problem.UpdateServer("lounge"), problemFor(PairingException.UpdateServer(), listOf(address), looked))
        assertEquals(
            Problem.NameTaken("lounge", "ann"),
            problemFor(PairingException.NameTaken(), listOf(address), looked),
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
        // The text field and the scanner take it as a pairing code.
        assertNotNull(pairingLink(link))
        val result = Pairing(core(http), gate = gate).look(link) { error("asked") }
        assertEquals(Looked.Failed(Problem.UpdateServer(null)), result)
        assertEquals(emptyList<String>(), http.paths)
    }

    @Test
    fun a_link_with_several_addresses_pairs_and_keeps_them_all() = runBlocking {
        val link = PAIRING_LINK.replace("&code=", "&to=http%3A%2F%2F10.0.0.6%3A4673&code=")
        assertEquals(listOf(address, "http://10.0.0.6:4673"), linkAddresses(link))
        val core = core(CannedHttp())
        assertEquals(Paired.Done, Pairing(core).pair(link, null, "Phone"))
        assertEquals(listOf(address, "http://10.0.0.6:4673"), core.state().libraries.single().addresses)
    }

    /** As the catalog's `library_address`, `address_or` and `address_or_apart` say it. */
    private fun inWords(addresses: AddressesInWords) =
        placeInWords(addresses, { host, port -> "$host, port $port" }, { a, b -> "$a or $b" }, { a, b -> "$a, or $b" })

    @Test
    fun several_addresses_are_said_with_their_port_once_when_they_share_it() {
        val shared = addressesInWords(listOf("http://100.101.12.7:4673", "http://192.168.1.20:4673"))
        assertEquals(listOf("100.101.12.7", "192.168.1.20"), shared.each.map { it.host })
        assertEquals(4673, shared.sharedPort)
        assertEquals("100.101.12.7 or 192.168.1.20, port 4673", inWords(shared))
        val apart = addressesInWords(listOf("http://100.101.12.7:4673", "https://hoard.example"))
        assertNull(apart.sharedPort)
        assertEquals("100.101.12.7, port 4673, or hoard.example, port 443", inWords(apart))
        assertEquals("10.0.0.5, port 4673", inWords(addressesInWords(listOf(address))))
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
    fun already_paired_is_said_when_the_look_would_replace_an_entry_whichever_address_the_link_has() = runBlocking {
        val http = CannedHttp()
        val pairing = Pairing(core(http))
        val first = (pairing.look(PAIRING_LINK) as Looked.Code).code
        assertNull(first.replaces)
        assertNull(pairing.alreadyPaired(first.replaces))
        pairing.pair(PAIRING_LINK, first, "Phone")
        // The same library at another address.
        http.oneLibrary = "10.0.0.5"
        val again = (pairing.look(link("100.64.0.1")) as Looked.Code).code
        assertEquals("http://100.64.0.1:4673", again.address)
        assertEquals("lounge", pairing.alreadyPaired(again.replaces)!!.name)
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
        assertEquals(Looked.Failed(Problem.NoAnswer(listOf(address))), pairing.look(PAIRING_LINK))
        assertEquals(Paired.Failed(Problem.NoAnswer(listOf(address))), pairing.pair(PAIRING_LINK, looked, "Phone"))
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

    private fun link(vararg hosts: String) =
        "hoard://pair?" + hosts.joinToString("") { "to=http%3A%2F%2F$it%3A4673&" } + "code=${"ab".repeat(16)}"

    /** A phone: 10.x is local, the rest not, and the permission as [holds] says. */
    private inner class Phone {
        val http = CannedHttp().apply { oneLibrary = "10.0.0.5" }
        @Volatile var holds = false
        private val gate = LocalNetworkGate({ "//10." in it }, { holds })
        val core = core(http, gate)
        val pairing = Pairing(core, gate = gate)
        var asked = 0

        /** Answers Android's prompt, which then holds or not. */
        fun answering(granted: Boolean): suspend () -> Boolean = {
            asked++
            holds = granted
            granted
        }
    }

    private val both = link("100.64.0.1", "10.0.0.5")
    private val atAddress = "http://10.0.0.5:4673"

    @Test
    fun an_address_that_needs_no_permission_and_answers_is_never_asked_about() = runBlocking {
        val phone = Phone()
        val code = (phone.pairing.look(both) { error("asked") } as Looked.Code).code
        assertEquals("http://100.64.0.1:4673", code.address)
        assertEquals(Paired.Done, phone.pairing.pair(both, code, "Phone") { error("asked") })
        assertEquals(emptyList<String>(), phone.http.hosts.filter { it == "10.0.0.5" })
    }

    @Test
    fun no_answer_with_an_address_held_back_asks_once_and_calls_again() = runBlocking {
        val phone = Phone()
        phone.http.downHosts.add("100.64.0.1")
        val code = (phone.pairing.look(both, phone.answering(true)) as Looked.Code).code
        assertEquals(atAddress, code.address)
        assertEquals(1, phone.asked)
        phone.holds = false
        assertEquals(Paired.Done, phone.pairing.pair(both, code, "Phone", phone.answering(true)))
        assertEquals(2, phone.asked)
    }

    @Test
    fun a_codes_use_whose_answer_was_lost_is_not_sent_again() = runBlocking {
        val phone = Phone()
        // The local address is held back, and the other one answers.
        val code = (phone.pairing.look(both) { error("asked") } as Looked.Code).code
        phone.http.unreachable.add("/api/codes/use")
        val paired = phone.pairing.pair(both, code, "Phone") { error("asked") }
        assertEquals(Paired.Failed(Problem.NoAnswer(listOf("http://100.64.0.1:4673", atAddress))), paired)
        assertEquals(1, phone.http.paths.count { it == "/api/codes/use" })
    }

    @Test
    fun a_refusal_is_the_local_networks_page() = runBlocking {
        val phone = Phone()
        phone.http.downHosts.add("100.64.0.1")
        assertEquals(Looked.Failed(Problem.LocalNetwork(null, atAddress)), phone.pairing.look(both, phone.answering(false)))
        assertEquals(1, phone.asked)
        assertEquals(
            Paired.Failed(Problem.LocalNetwork("lounge", atAddress)),
            phone.pairing.pair(both, looked, "Phone", phone.answering(false)),
        )
        assertEquals(2, phone.asked)
    }

    @Test
    fun still_no_answer_with_an_address_held_back_is_the_local_networks_page() = runBlocking {
        val phone = Phone()
        phone.http.downHosts.add("100.64.0.1")
        // Said yes, and Android still holds it back.
        var asked = 0
        assertEquals(
            Looked.Failed(Problem.LocalNetwork(null, atAddress)),
            phone.pairing.look(both) { asked++; true },
        )
        assertEquals(1, asked)
    }

    @Test
    fun a_code_with_only_local_addresses_asks_before_any_request() = runBlocking {
        val phone = Phone()
        val refused = phone.pairing.look(PAIRING_LINK) {
            assertEquals(emptyList<String>(), phone.http.paths)
            false
        }
        assertEquals(Looked.Failed(Problem.LocalNetwork(null, atAddress)), refused)
        assertEquals(emptyList<String>(), phone.http.paths)
        assertEquals(true, phone.pairing.look(PAIRING_LINK, phone.answering(true)) is Looked.Code)
        assertEquals(1, phone.asked)
    }

    @Test
    fun with_the_permission_held_it_is_never_asked_and_no_answer_names_every_address() = runBlocking {
        val phone = Phone()
        phone.holds = true
        phone.http.down = true
        val page = Problem.NoAnswer(listOf("http://100.64.0.1:4673", atAddress))
        assertEquals(Looked.Failed(page), phone.pairing.look(both) { error("asked") })
        assertEquals(Paired.Failed(page), phone.pairing.pair(both, looked, "Phone") { error("asked") })
    }

    @Test
    fun a_pairing_that_failed_otherwise_is_not_repeated() = runBlocking {
        val phone = Phone()
        phone.http.refusals["/api/codes/use"] = 409 to "name_taken"
        assertEquals(
            Paired.Failed(Problem.NameTaken("lounge", "ann")),
            phone.pairing.pair(both, looked, "Phone") { error("asked") },
        )
        assertEquals(1, phone.http.paths.count { it == "/api/codes/use" })
    }

    @Test
    fun a_text_that_is_not_a_link_skips_the_gate() = runBlocking {
        val pairing = Pairing(core(CannedHttp()), gate = LocalNetworkGate({ error("looked up") }, { error("checked") }))
        assertEquals(Looked.Failed(Problem.NotHoards), pairing.look("not a link") { error("asked") })
    }
}
