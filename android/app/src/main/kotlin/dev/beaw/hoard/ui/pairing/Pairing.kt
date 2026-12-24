// The pairing screens' logic, with no Android types so host tests run it
// (docs/design/android.md, "Screen state"): looking at a code, pairing, and which page a
// failure leads to (docs/design/android-screens.md, "When pairing does not work").
package dev.beaw.hoard.ui.pairing

import dev.beaw.hoard.core.CodeKind
import dev.beaw.hoard.core.CodeLook
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.LibrariesState
import dev.beaw.hoard.core.LibraryEntry
import dev.beaw.hoard.core.LibraryRole
import dev.beaw.hoard.core.LinkRead
import dev.beaw.hoard.core.PairingException
import dev.beaw.hoard.core.pairingLink
import dev.beaw.hoard.net.LocalNetworkGate
import java.net.URI
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.Serializable

/** Where pairing was started, which is where back from its pages goes. */
@Serializable
enum class PairingOrigin {
    /** Pair with a link. */
    Link,

    /** The scanner. */
    Scanner,

    /** A link opened from another app. */
    External,
}

@Serializable
enum class LookedKind { Invite, Device }

@Serializable
enum class LookedRole { Viewer, Editor, Admin, Other }

/** What a code says, kept in the confirmation's key so it needs no second look. */
@Serializable
data class LookedCode(
    val libraryName: String,
    val address: String,
    val userName: String,
    val role: LookedRole,
    val kind: LookedKind,
    /** The `id` of the listed library pairing would replace (`CodeLook.replaces`). */
    val replaces: String? = null,
)

/** The pages for a pairing that did not work. [library] is its name, else its host. */
@Serializable
sealed interface Problem {
    @Serializable data object Used : Problem
    @Serializable data object Expired : Problem
    @Serializable data object NotHoards : Problem
    /** Nothing answered at any of the link's [addresses]. */
    @Serializable data class NoAnswer(val addresses: List<String>) : Problem
    /** The library is at a local address and Android has not been given the permission. */
    @Serializable data class LocalNetwork(val library: String?, val address: String) : Problem
    @Serializable data class UpdateApp(val library: String) : Problem
    /** [library] is null for a link from a library older than the app, which names none. */
    @Serializable data class UpdateServer(val library: String?) : Problem
    @Serializable data class NameTaken(val library: String, val userName: String) : Problem
    @Serializable data object Failed : Problem

    /** This device could not save the pairing. */
    @Serializable data object Storage : Problem
}

data class AddressInWords(val host: String, val port: Int)

/**
 * `http://100.101.12.7:4673` as host `100.101.12.7` and port `4673`; a URL without a port
 * has its scheme's. A host [URI] cannot read (an underscore) is taken from the authority
 * by hand.
 */
fun addressInWords(address: String): AddressInWords {
    val scheme = address.substringBefore("://", "").lowercase()
    val authority = address.substringAfter("://", "").substringBefore('/').substringAfterLast('@')
    val uri = runCatching { URI(address) }.getOrNull()
    val (host, explicit) = if (uri?.host != null) {
        uri.host to uri.port.takeIf { it != -1 }
    } else {
        if (authority.startsWith("[")) {
            val end = authority.indexOf(']') + 1
            authority.substring(0, end) to authority.substring(end).removePrefix(":").toIntOrNull()
        } else {
            authority.substringBefore(':') to authority.substringAfter(':', "").toIntOrNull()
        }
    }
    if (host.isEmpty()) return AddressInWords(address, 0)
    return AddressInWords(host, explicit ?: if (scheme == "https") 443 else 80)
}

/** Several addresses as hosts and ports; [sharedPort] is the port they all have, if they do. */
data class AddressesInWords(val each: List<AddressInWords>, val sharedPort: Int?)

fun addressesInWords(addresses: List<String>): AddressesInWords {
    val each = addresses.map(::addressInWords)
    return AddressesInWords(each, each.map { it.port }.distinct().singleOrNull())
}

/**
 * The addresses as the no-answer page says them: the hosts joined by [or] and the port once
 * when they share it, else each host with its port, joined by [orApart].
 */
fun placeInWords(
    addresses: AddressesInWords,
    hostAndPort: (String, Int) -> String,
    or: (String, String) -> String,
    orApart: (String, String) -> String,
): String {
    val shared = addresses.sharedPort
    if (shared == null) return addresses.each.map { hostAndPort(it.host, it.port) }.reduceOrNull(orApart).orEmpty()
    return hostAndPort(addresses.each.map { it.host }.reduce(or), shared)
}

/** The listed library with the [id] a look said pairing would replace (`CodeLook.replaces`), if any. */
fun alreadyPaired(state: LibrariesState, id: String?): LibraryEntry? =
    state.libraries.firstOrNull { it.id == id }

/**
 * The page for [error], while looking at a link with [addresses] or while pairing with one.
 * [look] is what the code said, once it has been looked at. An invalid device name is
 * not a page: pairing keeps it on the confirmation, and it cannot happen while looking.
 */
fun problemFor(error: PairingException, addresses: List<String>, look: LookedCode?): Problem {
    // An older library's link, and text that is no link, have no addresses.
    val named = look?.libraryName ?: addresses.firstOrNull()?.let { addressInWords(it).host }
    val library = named.orEmpty()
    return when (error) {
        is PairingException.Used -> Problem.Used
        is PairingException.Expired -> Problem.Expired
        is PairingException.NotAHoardCode -> Problem.NotHoards
        is PairingException.NoAnswer -> Problem.NoAnswer(addresses)
        is PairingException.UpdateApp -> Problem.UpdateApp(library)
        is PairingException.UpdateServer -> Problem.UpdateServer(named)
        is PairingException.NameTaken -> Problem.NameTaken(library, look?.userName.orEmpty())
        is PairingException.InvalidDeviceName, is PairingException.Unreadable, is PairingException.Failed -> Problem.Failed
        is PairingException.Storage -> Problem.Storage
    }
}

fun CodeLook.toLooked(): LookedCode? = LookedCode(
    libraryName = libraryName,
    address = address,
    userName = userName,
    role = when (role) {
        LibraryRole.VIEWER -> LookedRole.Viewer
        LibraryRole.EDITOR -> LookedRole.Editor
        LibraryRole.ADMIN -> LookedRole.Admin
        LibraryRole.OTHER -> LookedRole.Other
    },
    kind = when (kind) {
        CodeKind.INVITE -> LookedKind.Invite
        CodeKind.DEVICE -> LookedKind.Device
        // A kind this app does not know: a library newer than the app.
        CodeKind.OTHER -> return null
    },
    replaces = replaces,
)

sealed interface Looked {
    data class Code(val code: LookedCode) : Looked
    data class Failed(val problem: Problem) : Looked
}

sealed interface Paired {
    data object Done : Paired
    /** The library refused the device's name; the confirmation stays. */
    data object NameRefused : Paired
    data class Failed(val problem: Problem) : Paired
}

/** The addresses the pairing link [text] names; none for an older library's link and for other text. */
fun linkAddresses(text: String): List<String> = (pairingLink(text) as? LinkRead.Addresses)?.addresses.orEmpty()

/** The local network would be needed and was not allowed; [address] is one that was held back. */
private class HeldBack(val address: String) : Exception()

/** The look and pair calls over the core. [log] gets the detail of a failure with no page of its own. */
class Pairing(
    private val core: HoardCore,
    private val log: (String) -> Unit = {},
    private val gate: LocalNetworkGate = LocalNetworkGate(),
) {

    /**
     * Looks at the code in [link]; uses nothing up. [ask] asks for the local-network
     * permission when nothing else can do ([askingForTheNetwork]); false is a refusal.
     */
    suspend fun look(link: String, ask: suspend () -> Boolean = { true }): Looked {
        val addresses = linkAddresses(link)
        return try {
            val look = askingForTheNetwork(addresses, ask) { core.look(link) }
            val code = look.toLooked()
                ?: return Looked.Failed(Problem.UpdateApp(look.libraryName))
            Looked.Code(code)
        } catch (e: HeldBack) {
            Looked.Failed(Problem.LocalNetwork(null, e.address))
        } catch (e: PairingException) {
            Looked.Failed(problemFor(e, addresses, null).also { note(e, it) })
        } catch (e: Exception) {
            if (e is CancellationException) throw e
            log("looking at a code failed: $e")
            Looked.Failed(Problem.Failed)
        }
    }

    /** Pairs with the code in [link] under [deviceName]. [look] is what it said, if known. */
    suspend fun pair(
        link: String,
        look: LookedCode?,
        deviceName: String,
        ask: suspend () -> Boolean = { true },
    ): Paired {
        val addresses = linkAddresses(link)
        return try {
            askingForTheNetwork(addresses, ask) { core.pair(link, deviceName) }
            Paired.Done
        } catch (e: HeldBack) {
            Paired.Failed(Problem.LocalNetwork(look?.libraryName, e.address))
        } catch (e: PairingException.InvalidDeviceName) {
            if (look != null) Paired.NameRefused else Paired.Failed(Problem.Failed)
        } catch (e: PairingException) {
            Paired.Failed(problemFor(e, addresses, look).also { note(e, it) })
        } catch (e: Exception) {
            if (e is CancellationException) throw e
            log("pairing failed: $e")
            Paired.Failed(Problem.Failed)
        }
    }

    /**
     * [call], with [ask] first when every one of [addresses] is held back, and once more
     * after [ask] when nothing answered and some were. It is asked once at most; refused,
     * or still nothing with some held back, is [HeldBack].
     */
    private suspend fun <T> askingForTheNetwork(
        addresses: List<String>,
        ask: suspend () -> Boolean,
        call: suspend () -> T,
    ): T {
        var asked = false
        if (addresses.isNotEmpty() && addresses.none { gate.mayAsk(it) }) {
            if (!ask()) throw HeldBack(addresses.first())
            asked = true
        }
        while (true) {
            try {
                return call()
            } catch (e: PairingException.NoAnswer) {
                val held = e.heldBack.firstOrNull() ?: throw e
                if (asked || !ask()) throw HeldBack(held)
                asked = true
            }
        }
    }

    private fun note(e: PairingException, problem: Problem) {
        if (problem == Problem.Failed || problem == Problem.Storage) log("pairing failed: ${e.message}")
    }

    /** The library pairing would replace, from the core's current state. */
    fun alreadyPaired(id: String?): LibraryEntry? = alreadyPaired(core.state(), id)
}
