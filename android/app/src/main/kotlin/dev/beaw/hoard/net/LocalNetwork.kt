// The rule for a local address and the permission that goes with it
// (docs/design/android.md, "Network"; decision 0013).
package dev.beaw.hoard.net

import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import dev.beaw.hoard.core.AddressGate
import dev.beaw.hoard.ui.pairing.addressInWords
import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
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
    InetAddress.getAllByName(host).toList()

private val dottedQuad = Regex("[0-9]{1,3}(\\.[0-9]{1,3}){3}")

/**
 * Whether the server at [baseUrl] is at a local address: its host is one, or is a name
 * that resolves to one. A name that does not resolve, or a host that cannot be read, is
 * not. All of it runs on the IO dispatcher: a lookup may block.
 */
suspend fun isLocal(
    baseUrl: String,
    resolve: suspend (String) -> List<InetAddress> = ::resolveOnIo,
): Boolean = withContext(Dispatchers.IO) {
    try {
        val host = addressInWords(baseUrl).host.removePrefix("[").removeSuffix("]")
        when {
            host.isEmpty() -> false
            // A literal is parsed, never looked up; anything else is a name.
            dottedQuad.matches(host) && host.split('.').all { it.toInt() <= 255 } ->
                isLocalAddress(InetAddress.getByName(host))
            host.contains(':') -> isLocalAddress(InetAddress.getByName(host))
            else -> resolve(host).any(::isLocalAddress)
        }
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        false
    }
}

/**
 * The core's [AddressGate] (docs/design/core.md, "A library's addresses"): a local address
 * is held back while the permission is not held, and no other. The app has one, which the
 * core and pairing ask; it is asked off the main thread, since a name is looked up.
 */
class LocalNetworkGate(
    private val isLocal: suspend (String) -> Boolean = { false },
    private val holds: () -> Boolean = { true },
) : AddressGate {
    override suspend fun mayAsk(address: String): Boolean = withContext(Dispatchers.IO) { holds() || !isLocal(address) }
}

/**
 * Whether the page says "Open settings" in place of "Allow": the latest request was
 * refused, Android now offers no prompt, and it did offer one before on this install
 * ([rationaleSeenBefore]). The rationale is also false before any refusal and after a
 * prompt dismissed with back, which is when Android would still prompt.
 */
fun showOpenSettings(refused: Boolean, rationaleNow: Boolean, rationaleSeenBefore: Boolean): Boolean =
    refused && !rationaleNow && rationaleSeenBefore

/** Android enforces the permission from Android 17; before that it counts as held. */
fun holdsLocalNetwork(context: Context): Boolean =
    Build.VERSION.SDK_INT < 37 ||
        context.checkSelfPermission(ACCESS_LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED

/**
 * Asks Android for [ACCESS_LOCAL_NETWORK] through the activity's launcher. Kept by the
 * application, so a request in flight survives the activity being recreated: the new
 * activity attaches its launcher and its result completes the same wait.
 *
 * The prompt is shown only while an activity is started: an ask made before one is waits
 * and launches when [started] is called. An activity that finishes ([detach] with
 * `finishing`) ends the wait as refused. A call with a launcher that is not the attached
 * one is ignored. Every call is made on the main thread: there are no locks.
 */
class LocalNetworkAsker {
    /** One prompt and those waiting for its answer. */
    private class Wait {
        val answer = kotlinx.coroutines.CompletableDeferred<Boolean>()
        var waiters = 0

        /** Not yet shown: no launcher was started when it was asked. */
        var toLaunch = false
    }

    private var launch: (() -> Unit)? = null
    private var isStarted = false
    private var pending: Wait? = null

    /** Whether the page should say Open settings; set by the activity with each answer. */
    var openSettings by androidx.compose.runtime.mutableStateOf(false)

    fun attach(launch: () -> Unit) {
        this.launch = launch
        isStarted = false
    }

    /** The activity of [launch] is started: a prompt asked for meanwhile is shown now. */
    fun started(launch: () -> Unit) {
        if (this.launch !== launch) return
        isStarted = true
        pending?.takeIf { it.toLaunch }?.let {
            it.toLaunch = false
            launch()
        }
    }

    /** The activity of [launch] is stopped. */
    fun stopped(launch: () -> Unit) {
        if (this.launch === launch) isStarted = false
    }

    /**
     * Detaches [launch] only if it is still the one attached: a new activity's stays. A
     * [finishing] activity ends a wait as refused; one being recreated leaves it for the
     * new activity, whose result answers it.
     */
    fun detach(launch: () -> Unit, finishing: Boolean = false) {
        if (this.launch !== launch) return
        this.launch = null
        isStarted = false
        if (finishing) onResult(false)
    }

    /** The launcher's answer. */
    fun onResult(granted: Boolean) {
        pending?.answer?.complete(granted)
        pending = null
    }

    /** Shows Android's prompt; true when the permission was granted. A second ask joins the first. */
    suspend fun ask(): Boolean {
        val wait = pending ?: Wait().also {
            pending = it
            val go = launch
            if (go != null && isStarted) go() else it.toLaunch = true
        }
        wait.waiters++
        try {
            return wait.answer.await()
        } finally {
            // Nobody left waiting: the next ask starts its own prompt.
            if (--wait.waiters == 0 && pending === wait) pending = null
        }
    }
}
