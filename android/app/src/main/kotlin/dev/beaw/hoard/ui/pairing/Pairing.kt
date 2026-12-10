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
import dev.beaw.hoard.core.PairingException
import java.net.URI
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.Serializable

/** Where pairing was started, which is where back from its pages goes. */
@Serializable
enum class PairingOrigin {
    /** Pair with a link. */
    Link,

    /** The first screen, through the scanner once there is one. */
    FirstScreen,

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
)

/** The pages for a pairing that did not work. [library] is its name, else its host. */
@Serializable
sealed interface Problem {
    @Serializable data object Used : Problem
    @Serializable data object Expired : Problem
    @Serializable data object NotHoards : Problem
    @Serializable data class NoAnswer(val address: String) : Problem
    @Serializable data class UpdateApp(val library: String) : Problem
    @Serializable data class UpdateServer(val library: String) : Problem
    @Serializable data class NameTaken(val library: String, val userName: String) : Problem
    @Serializable data object Failed : Problem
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

/** The library already listed at [address], if any. */
fun alreadyPaired(state: LibrariesState, address: String): LibraryEntry? =
    state.libraries.firstOrNull { it.address == address }

/**
 * The page for [error], while looking at a code at [address] or while pairing with one.
 * [look] is what the code said, once it has been looked at. An invalid device name is
 * not a page: pairing keeps it on the confirmation, and it cannot happen while looking.
 */
fun problemFor(error: PairingException, address: String, look: LookedCode?): Problem {
    val library = look?.libraryName ?: addressInWords(address).host
    return when (error) {
        is PairingException.Used -> Problem.Used
        is PairingException.Expired -> Problem.Expired
        is PairingException.NotAHoardCode -> Problem.NotHoards
        is PairingException.NoAnswer -> Problem.NoAnswer(address)
        is PairingException.UpdateApp -> Problem.UpdateApp(library)
        is PairingException.UpdateServer -> Problem.UpdateServer(library)
        is PairingException.NameTaken -> Problem.NameTaken(library, look?.userName.orEmpty())
        is PairingException.InvalidDeviceName, is PairingException.Failed -> Problem.Failed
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

/** The look and pair calls over the core. [log] gets the detail of a failure with no page of its own. */
class Pairing(private val core: HoardCore, private val log: (String) -> Unit = {}) {

    /** Looks at the code in [link]; uses nothing up. */
    suspend fun look(link: String): Looked {
        val address = dev.beaw.hoard.core.pairingLinkAddress(link) ?: link
        return try {
            val look = core.look(link)
            val code = look.toLooked()
                ?: return Looked.Failed(Problem.UpdateApp(look.libraryName))
            Looked.Code(code)
        } catch (e: PairingException) {
            Looked.Failed(problemFor(e, address, null).also { note(e, it) })
        } catch (e: Exception) {
            if (e is CancellationException) throw e
            log("looking at a code failed: $e")
            Looked.Failed(Problem.Failed)
        }
    }

    /** Pairs with the code in [link] under [deviceName]. [look] is what it said, if known. */
    suspend fun pair(link: String, look: LookedCode?, deviceName: String): Paired {
        val address = look?.address ?: dev.beaw.hoard.core.pairingLinkAddress(link) ?: link
        return try {
            core.pair(link, deviceName)
            Paired.Done
        } catch (e: PairingException.InvalidDeviceName) {
            if (look != null) Paired.NameRefused else Paired.Failed(Problem.Failed)
        } catch (e: PairingException) {
            Paired.Failed(problemFor(e, address, look).also { note(e, it) })
        } catch (e: Exception) {
            if (e is CancellationException) throw e
            log("pairing failed: $e")
            Paired.Failed(Problem.Failed)
        }
    }

    private fun note(e: PairingException, problem: Problem) {
        if (problem == Problem.Failed) log("pairing failed: ${e.message}")
    }

    /** The library already paired at [address], from the core's current state. */
    fun alreadyPaired(address: String): LibraryEntry? = alreadyPaired(core.state(), address)
}
