package dev.beaw.hoard

import android.app.Application
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.http.OkHttpHttpClient
import dev.beaw.hoard.secrets.KeystoreCipher
import dev.beaw.hoard.secrets.KeystoreSecretStore
import dev.beaw.hoard.ui.grid.MissingThumbnails
import java.io.File
import okhttp3.OkHttpClient

/**
 * The app's one core and one HTTP client, made when first asked for
 * (docs/design/android.md, "The app's structure").
 */
class HoardApplication : Application(), SingletonImageLoader.Factory {

    /** The app's OkHttp client, kept here so the image loader and player can share its pool. */
    val okHttp: OkHttpClient by lazy { OkHttpClient() }

    /** The thumbnails the library answered 404 for, never asked for again in this process. */
    val missingThumbnails = MissingThumbnails()

    /**
     * The image loader, over the app's one [okHttp] (so the request's own headers are the
     * core's), with Coil's default memory and disk caches.
     */
    override fun newImageLoader(context: PlatformContext): ImageLoader =
        ImageLoader.Builder(context)
            .components { add(OkHttpNetworkFetcherFactory(callFactory = { okHttp })) }
            .build()

    /** Asks for the local-network permission on behalf of whichever activity is showing. */
    val localNetworkAsker = dev.beaw.hoard.net.LocalNetworkAsker()

    val core: HoardCore by lazy {
        HoardCore(
            OkHttpHttpClient(okHttp),
            // The tokens are not backed up: they are sealed by a key that stays on the device.
            KeystoreSecretStore(File(noBackupFilesDir, "device-tokens"), KeystoreCipher()),
            File(filesDir, "core").apply { mkdirs() }.path,
            null,
        )
    }
}
