// The media controls' picture, fetched by the app and handed to the session as bytes
// (docs/design/android-screens.md, "Playing with Hoard out of sight"; rule 3 of mediaItemOf).
package dev.beaw.hoard.ui.viewer

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.annotation.OptIn
import androidx.media3.common.util.BitmapLoader
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSourceBitmapLoader
import androidx.media3.session.MediaSession
import coil3.SingletonImageLoader
import coil3.network.NetworkHeaders
import coil3.network.httpHeaders
import coil3.request.ImageRequest
import coil3.request.SuccessResult
import coil3.request.allowHardware
import coil3.size.Precision
import coil3.toBitmap
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import java.io.ByteArrayOutputStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * The picture at [source], fetched by the app's own image loader with the core's headers for it,
 * scaled to fit the session's bitmap limit and at most [ARTWORK_MAX_PX] ([artworkScale]) and
 * compressed: PNG when it has transparency, else JPEG. Null when it does not come or cannot
 * be decoded: the controls go without a picture.
 */
suspend fun artworkBytes(context: Context, source: ArtworkSource): ByteArray? {
    val limit = MediaSession.getBitmapDimensionLimit(context)
    val side = minOf(limit, ARTWORK_MAX_PX)
    val headers = NetworkHeaders.Builder().apply { source.headers.forEach { (name, value) -> add(name, value) } }.build()
    val request = ImageRequest.Builder(context)
        .data(source.url)
        .httpHeaders(headers)
        // Decoded near the size wanted, never enlarged; scaled exactly below.
        .size(side, side)
        .precision(Precision.INEXACT)
        .allowHardware(false)
        .build()
    val result = SingletonImageLoader.get(context).execute(request) as? SuccessResult ?: return null
    return withContext(Dispatchers.Default) {
        val decoded = result.image.toBitmap()
        val (width, height) = artworkScale(decoded.width, decoded.height, limit)
        val scaled = if (width == decoded.width && height == decoded.height) decoded else Bitmap.createScaledBitmap(decoded, width, height, true)
        ByteArrayOutputStream().use { out ->
            if (scaled.hasAlpha()) {
                scaled.compress(Bitmap.CompressFormat.PNG, 100, out)
            } else {
                scaled.compress(Bitmap.CompressFormat.JPEG, 90, out)
            }
            out.toByteArray()
        }
    }
}

/**
 * The session's bitmap loader: it decodes the bytes the app put in an item ([artworkBytes]) and
 * refuses every URI, so the session never fetches a picture from a link, even one that slipped
 * into an item (rule 3 of [mediaItemOf]). The bytes are already within the limits
 * ([artworkBytes]); Media3 1.11.1's `MediaSession.Builder.build` also wraps any loader it is
 * given in its `SizeLimitedBitmapLoader`, at the session's bitmap limit, and its
 * `CacheBitmapLoader`.
 */
@OptIn(UnstableApi::class)
class BytesOnlyBitmapLoader : BitmapLoader {
    override fun supportsMimeType(mimeType: String): Boolean = mimeType.startsWith("image/")

    // Off the main thread, on the executor Media3's own loader uses.
    override fun decodeBitmap(data: ByteArray): ListenableFuture<Bitmap> =
        DataSourceBitmapLoader.DEFAULT_EXECUTOR_SERVICE.get().submit<Bitmap> {
            BitmapFactory.decodeByteArray(data, 0, data.size) ?: throw IllegalArgumentException("Not a picture")
        }

    override fun loadBitmap(uri: Uri): ListenableFuture<Bitmap> =
        Futures.immediateFailedFuture(UnsupportedOperationException("The session fetches no picture from a link"))
}
