package dev.beaw.hoard.net

import java.net.InetAddress
import kotlinx.coroutines.runBlocking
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
}
