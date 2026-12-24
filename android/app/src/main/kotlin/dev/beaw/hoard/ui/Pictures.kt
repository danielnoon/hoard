// How the app asks for a library's pictures and files at an address that changes
// (docs/design/android.md, "Network").
package dev.beaw.hoard.ui

import android.content.Context
import androidx.compose.runtime.staticCompositionLocalOf
import coil3.network.NetworkHeaders
import coil3.network.httpHeaders
import coil3.request.ImageRequest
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
 * What a picture on screen is drawn from: what is made for the newest request, until it was
 * [shown]; from then on that, so a picture already shown is not loaded again for a new address.
 */
class HeldPicture<T> {
    var shown = false
    private var held: Pair<Asked, T>? = null

    /** The request drawn from and what was made of it, for the newest request [asked]. */
    fun of(asked: Asked, make: (Asked) -> T): Pair<Asked, T> =
        held?.takeIf { shown || it.first == asked } ?: (asked to make(asked)).also { held = it }
}

/** Coil's request for a file of [library]: every picture the app loads is made here. */
fun pictureRequest(context: Context, library: String, asked: Asked): ImageRequest.Builder {
    val headers = NetworkHeaders.Builder().apply { asked.headers.forEach { (name, value) -> add(name, value) } }.build()
    val key = pictureKey(library, asked.url)
    return ImageRequest.Builder(context).data(asked.url).httpHeaders(headers).memoryCacheKey(key).diskCacheKey(key)
}

/** The library whose pictures are drawn, for the viewer's composables. */
val LocalPictureLibrary = staticCompositionLocalOf<String> { error("No library for the pictures") }
