// The rule for a local address and the permission that goes with it
// (docs/design/android.md, "Network"; decision 0013).
package dev.beaw.hoard.net

import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import dev.beaw.hoard.ui.pairing.addressInWords
import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

const val ACCESS_LOCAL_NETWORK = "android.permission.ACCESS_LOCAL_NETWORK"

/**
 * Local is 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16, fc00::/7 and
 * fe80::/10. Loopback, 100.64.0.0/10 and public addresses are not. Read by bytes:
 * `InetAddress.isSiteLocalAddress` differs for IPv6.
 */
fun isLocalAddress(address: InetAddress): Boolean {
    val b = address.address.map { it.toInt() and 0xff }
    return when (address) {
        is Inet4Address -> b[0] == 10 ||
            (b[0] == 172 && b[1] in 16..31) ||
            (b[0] == 192 && b[1] == 168) ||
            (b[0] == 169 && b[1] == 254)
        is Inet6Address -> (b[0] and 0xfe) == 0xfc || (b[0] == 0xfe && (b[1] and 0xc0) == 0x80)
        else -> false
    }
}

private suspend fun resolveOnIo(host: String): List<InetAddress> =
    withContext(Dispatchers.IO) { InetAddress.getAllByName(host).toList() }

/**
 * Whether the server at [baseUrl] is at a local address: its host is one, or is a name
 * that resolves to one. A name that does not resolve is not.
 */
suspend fun isLocal(
    baseUrl: String,
    resolve: suspend (String) -> List<InetAddress> = ::resolveOnIo,
): Boolean {
    val host = addressInWords(baseUrl).host.removePrefix("[").removeSuffix("]")
    if (host.isEmpty()) return false
    val literal = host.all { it.isDigit() || it == '.' } || host.contains(':')
    return try {
        if (literal) {
            isLocalAddress(InetAddress.getByName(host))
        } else {
            resolve(host).any(::isLocalAddress)
        }
    } catch (e: java.io.IOException) {
        false
    }
}

/** Android enforces the permission from Android 17; before that it counts as held. */
fun holdsLocalNetwork(context: Context): Boolean =
    Build.VERSION.SDK_INT < 37 ||
        context.checkSelfPermission(ACCESS_LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED

/**
 * Asks Android for [ACCESS_LOCAL_NETWORK] through the activity's launcher. Kept by the
 * application, so a request in flight survives the activity being recreated: the new
 * activity attaches its launcher and its result completes the same wait.
 */
class LocalNetworkAsker {
    private var launch: (() -> Unit)? = null
    private var pending: kotlinx.coroutines.CompletableDeferred<Boolean>? = null

    fun attach(launch: () -> Unit) {
        this.launch = launch
    }

    fun detach() {
        launch = null
    }

    /** The launcher's answer. */
    fun onResult(granted: Boolean) {
        pending?.complete(granted)
        pending = null
    }

    /** Shows Android's prompt; true when the permission was granted. */
    suspend fun ask(): Boolean {
        val wait = kotlinx.coroutines.CompletableDeferred<Boolean>()
        pending?.complete(false)
        pending = wait
        val go = launch ?: return false.also { pending = null }
        go()
        return try {
            wait.await()
        } finally {
            if (pending === wait) pending = null
        }
    }
}
