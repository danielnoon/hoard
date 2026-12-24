// How the app asks for a library's pictures and files at an address that changes
// (docs/design/android.md, "Network").
package dev.beaw.hoard.ui

import android.content.Context
import androidx.compose.runtime.staticCompositionLocalOf
import coil3.Extras
import coil3.getExtra
import coil3.intercept.Interceptor
import coil3.network.NetworkHeaders
import coil3.network.httpHeaders
import coil3.request.CachePolicy
import coil3.request.ImageRequest
import coil3.request.ImageResult
import dev.beaw.hoard.core.HttpRequest

/** The part of a file's [url] that no address has a part of: from `/api/items/`. */
fun filePath(url: String): String {
    val at = url.lastIndexOf("/api/items/")
    return if (at < 0) url else url.substring(at)
}

/** What names a file of [library] whatever address it is asked at: Coil's memory and disk keys. */
fun pictureKey(library: String, url: String): String = library + filePath(url)

/**
 * The whole of a request: the core gives the same address with a new header, so what is kept
 * about a request follows this and not its URL alone.
 */
data class Asked(val url: String, val headers: List<Pair<String, String>>) {
    /** Whether it carries the device's token: the core gives it without while no address is in use. */
    val authorized get() = headers.any { it.first.equals("authorization", ignoreCase = true) }
}

fun HttpRequest.asked(): Asked = Asked(url, headers.map { it.name to it.value })

/**
 * A request as the core gave it, with how often until then it had given one without the token
 * ([tokenless]): what a picture is made for and a failure stands for. So a failure is forgotten
 * when the same request is given again after one without the token, though nothing was drawn
 * in between, and one reported after that is dropped.
 */
data class Ask(val asked: Asked, val tokenless: Int = 0)

/**
 * What a picture on screen is drawn from: what is made for the newest request, until it was
 * [shown]; from then on that, so a picture already shown is not loaded again for a new address.
 */
class HeldPicture<T> {
    var shown = false
    private var held: Pair<Ask, T>? = null

    /** The newest request given to [of]: what is sent when the picture is asked for again. */
    @Volatile
    var newest: Ask? = null
        private set

    /** The request drawn from and what was made of it, for the newest request [ask]. */
    fun of(ask: Ask, make: (Ask) -> T): Pair<Ask, T> {
        newest = ask
        return held?.takeIf { shown || it.first == ask } ?: (ask to make(ask)).also { held = it }
    }
}

/** How a request reads the newest one of the picture it was made for ([HeldPicture.newest]). */
private val Newest = Extras.Key<(() -> Ask?)?>(default = null)

private val Sent = Extras.Key<Ask?>(default = null)

/** What was sent in the place of what the request was built with; null when it was sent as built. */
val ImageRequest.sent: Ask? get() = getExtra(Sent)

/**
 * This request as it is to be sent now: with the URL, the headers and the network policy of the
 * newest request its picture was given. Coil executes a request again when the content it is
 * drawn in is detached and attached with its composition kept, and by then the request it was
 * built with may name an address the library has left.
 */
fun ImageRequest.asSent(): ImageRequest {
    val newest = getExtra(Newest)?.invoke() ?: return this
    return newBuilder().sends(newest.asked).apply { extras[Sent] = newest }.build()
}

/** Sends each picture's request as [asSent] has it. */
class SendsNewest : Interceptor {
    override suspend fun intercept(chain: Interceptor.Chain): ImageResult = chain.withRequest(chain.request.asSent()).proceed()
}

/**
 * What [asked] sends. Without the token nothing goes to the network, only Coil's caches
 * answer: the address may by now be another machine's, whose answer would be kept under the
 * library's key.
 */
private fun ImageRequest.Builder.sends(asked: Asked): ImageRequest.Builder {
    val headers = NetworkHeaders.Builder().apply { asked.headers.forEach { (name, value) -> add(name, value) } }.build()
    return data(asked.url).httpHeaders(headers)
        .networkCachePolicy(if (asked.authorized) CachePolicy.ENABLED else CachePolicy.DISABLED)
}

/** Coil's request for a file of [library]: every picture the app loads is made here. */
fun pictureRequest(context: Context, library: String, asked: Asked, newest: (() -> Ask?)? = null): ImageRequest.Builder {
    val key = pictureKey(library, asked.url)
    return ImageRequest.Builder(context).sends(asked).memoryCacheKey(key).diskCacheKey(key)
        .apply { if (newest != null) extras[Newest] = newest }
}

/** The library whose pictures are drawn, for the viewer's composables. */
val LocalPictureLibrary = staticCompositionLocalOf<String> { error("No library for the pictures") }
