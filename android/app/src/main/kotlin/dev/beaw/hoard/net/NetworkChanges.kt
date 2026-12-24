// Which reports of the default network are a change the core is told of
// (docs/design/android.md, "Network").
package dev.beaw.hoard.net

/**
 * Calls [changed] when the default network, or whether it is a VPN, differs from the last
 * [report]; the first report changes nothing. Fed from one thread, the network callback's.
 */
class NetworkChanges(private val changed: () -> Unit) {
    private var last: Pair<Long?, Boolean>? = null

    /** The default network's handle, null once it is lost, and whether it is a VPN. */
    fun report(network: Long?, vpn: Boolean) {
        val before = last
        val now = network to vpn
        last = now
        if (before != null && before != now) changed()
    }
}
