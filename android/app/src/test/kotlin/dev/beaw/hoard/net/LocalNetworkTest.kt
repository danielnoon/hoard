package dev.beaw.hoard.net

import java.net.InetAddress
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The rule for a local address (docs/design/android.md, "Network"), on the host's JVM. */
class LocalNetworkTest {
    private fun local(literal: String) = isLocalAddress(InetAddress.getByName(literal))

    @Test
    fun each_range_is_local_at_its_edges_and_not_just_outside() {
        for (a in listOf("10.0.0.0", "10.255.255.255", "172.16.0.0", "172.31.255.255", "192.168.0.0", "192.168.255.255")) {
            assertTrue(a, local(a))
        }
        for (a in listOf("169.254.0.0", "169.254.255.255", "fc00::", "fdff:ffff::1", "fe80::1", "febf::1")) {
            assertTrue(a, local(a))
        }
        for (a in listOf("9.255.255.255", "11.0.0.0", "172.15.255.255", "172.32.0.0", "192.167.255.255", "192.169.0.0")) {
            assertFalse(a, local(a))
        }
        for (a in listOf("169.253.255.255", "169.255.0.0", "fbff::1", "fe00::1", "fec0::1", "2001:db8::1")) {
            assertFalse(a, local(a))
        }
    }

    @Test
    fun loopback_shared_address_space_and_public_addresses_are_not_local() {
        for (a in listOf("127.0.0.1", "::1", "100.64.0.1", "100.127.255.255", "8.8.8.8")) {
            assertFalse(a, local(a))
        }
    }

    @Test
    fun a_name_is_local_when_any_resolved_address_is() = runBlocking {
        val both: suspend (String) -> List<InetAddress> =
            { listOf(InetAddress.getByName("8.8.8.8"), InetAddress.getByName("192.168.1.9")) }
        val none: suspend (String) -> List<InetAddress> = { listOf(InetAddress.getByName("8.8.8.8")) }
        val fails: suspend (String) -> List<InetAddress> = { throw java.net.UnknownHostException() }
        assertTrue(isLocal("http://nas.lan:4673", both))
        assertFalse(isLocal("http://nas.lan:4673", none))
        assertFalse(isLocal("http://nas.lan:4673", fails))
    }

    @Test
    fun a_literal_address_needs_no_lookup() = runBlocking {
        val never: suspend (String) -> List<InetAddress> = { error("looked up") }
        assertTrue(isLocal("http://192.168.1.9:4673", never))
        assertFalse(isLocal("http://127.0.0.1:4673", never))
        assertTrue(isLocal("http://[fe80::1]:4673", never))
        assertFalse(isLocal("http://100.101.12.7:4673", never))
    }

    @Test
    fun a_host_that_only_looks_literal_is_resolved_not_parsed_and_nothing_throws() = runBlocking {
        val boom: suspend (String) -> List<InetAddress> = { throw IllegalStateException("x") }
        assertFalse(isLocal("http://192.168.1.20.:4673", boom))
        assertFalse(isLocal("http://\u0661\u0660.0.0.1:4673", boom))
        val lan: suspend (String) -> List<InetAddress> = { listOf(InetAddress.getByName("192.168.1.20")) }
        assertTrue(isLocal("http://192.168.1.20.:4673", lan))
    }

    @Test
    fun open_settings_only_after_a_refusal_with_no_prompt_left_and_a_rationale_seen_before() {
        // First refusal: Android still offers the prompt.
        assertFalse(showOpenSettings(refused = true, rationaleNow = true, rationaleSeenBefore = false))
        // Second refusal, or a request answered at once after two refusals on an earlier run.
        assertTrue(showOpenSettings(refused = true, rationaleNow = false, rationaleSeenBefore = true))
        // A prompt dismissed with back on a fresh install.
        assertFalse(showOpenSettings(refused = true, rationaleNow = false, rationaleSeenBefore = false))
        // A page reached with no request at all.
        assertFalse(showOpenSettings(refused = false, rationaleNow = false, rationaleSeenBefore = true))
    }

    private val unconfined = kotlinx.coroutines.Dispatchers.Unconfined

    @Test
    fun a_second_ask_joins_the_one_pending() = runBlocking {
        val asker = LocalNetworkAsker()
        var launched = 0
        val launch = { launched++; Unit }
        asker.attach(launch)
        asker.started(launch)
        val a = async(unconfined) { asker.ask() }
        val b = async(unconfined) { asker.ask() }
        assertEquals(1, launched)
        asker.onResult(true)
        assertTrue(a.await())
        assertTrue(b.await())
    }

    @Test
    fun detach_clears_only_the_launcher_it_attached() = runBlocking {
        val asker = LocalNetworkAsker()
        var first = 0
        var second = 0
        val one: () -> Unit = { first++ }
        val two: () -> Unit = { second++ }
        asker.attach(one)
        asker.attach(two)
        asker.started(one)
        asker.detach(one)
        asker.started(two)
        val a = async(unconfined) { asker.ask() }
        assertEquals(0, first)
        assertEquals(1, second)
        asker.onResult(false)
        assertFalse(a.await())
    }

    @Test
    fun an_ask_while_no_activity_is_started_waits_and_launches_when_one_starts() = runBlocking {
        val asker = LocalNetworkAsker()
        var launched = 0
        val launch = { launched++; Unit }
        // No launcher at all, then one attached but not started.
        val a = async(unconfined) { asker.ask() }
        asker.attach(launch)
        assertEquals(0, launched)
        asker.started(launch)
        assertEquals(1, launched)
        // Started twice launches no second prompt.
        asker.stopped(launch)
        asker.started(launch)
        assertEquals(1, launched)
        asker.onResult(true)
        assertTrue(a.await())
    }

    @Test
    fun an_activity_that_finishes_while_the_prompt_is_up_ends_the_wait_as_refused() = runBlocking {
        val asker = LocalNetworkAsker()
        val launch = {}
        asker.attach(launch)
        asker.started(launch)
        val a = async(unconfined) { asker.ask() }
        asker.detach(launch, finishing = true)
        assertFalse(a.await())
    }

    @Test
    fun a_recreated_activity_keeps_the_wait_open_and_its_result_answers_it() = runBlocking {
        val asker = LocalNetworkAsker()
        var launchedByNew = 0
        val old = {}
        val new = { launchedByNew++; Unit }
        asker.attach(old)
        asker.started(old)
        val a = async(unconfined) { asker.ask() }
        asker.stopped(old)
        asker.detach(old, finishing = false)
        asker.attach(new)
        asker.started(new)
        assertFalse(a.isCompleted)
        // The prompt was launched by the old activity: the new one does not show another.
        assertEquals(0, launchedByNew)
        asker.onResult(true)
        assertTrue(a.await())
    }

    @Test
    fun an_ask_after_a_wait_ended_starts_a_new_prompt() = runBlocking {
        val asker = LocalNetworkAsker()
        var launched = 0
        val launch = { launched++; Unit }
        asker.attach(launch)
        asker.started(launch)
        val first = async(unconfined) { asker.ask() }
        asker.detach(launch, finishing = true)
        assertFalse(first.await())

        asker.attach(launch)
        asker.started(launch)
        val second = async(unconfined) { asker.ask() }
        assertEquals(2, launched)
        assertFalse(second.isCompleted)
        asker.onResult(true)
        assertTrue(second.await())
    }

    @Test
    fun the_gate_holds_back_a_local_address_without_the_permission_and_no_other() = runBlocking {
        val local: suspend (String) -> Boolean = { "10." in it }
        val without = LocalNetworkGate(local, { false })
        assertFalse(without.mayAsk("http://10.0.0.5:4673"))
        assertTrue(without.mayAsk("http://100.64.0.1:4673"))
        val with = LocalNetworkGate(local, { true })
        assertTrue(with.mayAsk("http://10.0.0.5:4673"))
        assertTrue(with.mayAsk("http://100.64.0.1:4673"))
    }

    @Test
    fun the_gate_is_asked_off_the_thread_that_asks_it() {
        val asking = Thread.currentThread()
        val ran = mutableListOf<Thread>()
        val gate = LocalNetworkGate({ ran.add(Thread.currentThread()); true }, { ran.add(Thread.currentThread()); false })
        // An unconfined caller stays on its thread unless the gate moves off it.
        runBlocking { gate.mayAsk("http://10.0.0.5:4673") }
        assertEquals(2, ran.size)
        assertTrue(ran.none { it === asking })
    }
}
