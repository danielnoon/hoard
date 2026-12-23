package dev.beaw.hoard

import android.app.Application
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
import coil3.gif.AnimatedImageDecoder
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.http.AnswerReporter
import dev.beaw.hoard.http.LibraryCheck
import dev.beaw.hoard.http.OkHttpHttpClient
import dev.beaw.hoard.secrets.KeystoreCipher
import dev.beaw.hoard.secrets.KeystoreSecretStore
import dev.beaw.hoard.ui.grid.MissingThumbnails
import dev.beaw.hoard.ui.grid.PreferencesTileSizeStore
import dev.beaw.hoard.ui.grid.TileSizeStore
import dev.beaw.hoard.ui.viewer.DetailsOpenStore
import dev.beaw.hoard.ui.viewer.OpenElsewhere
import dev.beaw.hoard.ui.viewer.PlaybackConnection
import dev.beaw.hoard.ui.viewer.PlaybackFiles
import dev.beaw.hoard.ui.viewer.PreferencesDetailsOpenStore
import dev.beaw.hoard.ui.viewer.PreferencesRepeatStore
import dev.beaw.hoard.ui.viewer.RepeatStore
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import okhttp3.OkHttpClient

/**
 * The app's one core, made in [onCreate] off the main thread, and one HTTP client, made
 * when first asked for (docs/design/android.md, "The app's structure").
 */
class HoardApplication : Application(), SingletonImageLoader.Factory {

    /**
     * The app's one OkHttp client, which the core's client, the image loader and the player
     * share: no proxy (a proxy set for the network would carry the device's token to
     * somewhere that is not the library), no redirects, a 10-second connect limit, and idle
     * connections kept for less than the 30 seconds after which the server closes them.
     */
    val okHttp: OkHttpClient by lazy {
        OkHttpClient.Builder()
            .proxy(java.net.Proxy.NO_PROXY)
            .followRedirects(false)
            .followSslRedirects(false)
            .connectTimeout(10, java.util.concurrent.TimeUnit.SECONDS)
            .connectionPool(okhttp3.ConnectionPool(5, 20, java.util.concurrent.TimeUnit.SECONDS))
            .build()
    }

    /**
     * [okHttp] for the requests the app sends itself: the image loader's, the player's and
     * Open in another app's. The core sees the answers to its own requests; it is told of these.
     * They come from pages that have the core; with none made there is nothing to tell.
     */
    val reportingOkHttp: OkHttpClient by lazy {
        okHttp.newBuilder()
            .addInterceptor(AnswerReporter { url, status -> coreStartup.made?.answered(url, status.toUShort()) })
            .build()
    }

    /** Asks a library that is being tried again whether it is back, over [reportingOkHttp]. */
    val libraryCheck: LibraryCheck by lazy { LibraryCheck(reportingOkHttp) }

    /** The thumbnails the library answered 404 for, never asked for again in this process. */
    val missingThumbnails = MissingThumbnails()

    /** The tile size every grid is drawn at, kept in the app's preferences. */
    val tileSizes: TileSizeStore by lazy {
        PreferencesTileSizeStore(getSharedPreferences(PreferencesTileSizeStore.FILE, MODE_PRIVATE))
    }

    /** Whether the viewer's details are open, kept in the same preferences. */
    val detailsOpen: DetailsOpenStore by lazy {
        PreferencesDetailsOpenStore(getSharedPreferences(PreferencesDetailsOpenStore.FILE, MODE_PRIVATE))
    }

    /** Whether a video or a sound starts again at its end, kept in the same preferences. */
    val repeat: RepeatStore by lazy {
        PreferencesRepeatStore(getSharedPreferences(PreferencesRepeatStore.FILE, MODE_PRIVATE))
    }

    /** The viewer's connection to the playback service's player, open while a viewer is on the back stack. */
    val playback: PlaybackConnection by lazy { PlaybackConnection(this) }

    /** The files the player may fetch, with their headers: the viewer sets them, the playback service reads them. */
    val playbackFiles = PlaybackFiles()

    /**
     * The image loader, over [reportingOkHttp] (so the request's own headers are the
     * core's), with Coil's default memory and disk caches; an animated GIF or WebP is decoded
     * by Android's `ImageDecoder`, so it plays.
     */
    override fun newImageLoader(context: PlatformContext): ImageLoader =
        ImageLoader.Builder(context)
            .components {
                add(OkHttpNetworkFetcherFactory(callFactory = { reportingOkHttp }))
                add(AnimatedImageDecoder.Factory())
            }
            .build()

    /** Asks for the local-network permission on behalf of whichever activity is showing. */
    val localNetworkAsker = dev.beaw.hoard.net.LocalNetworkAsker()

    /** The core's HTTP client over [okHttp]. */
    private val http: OkHttpHttpClient by lazy { OkHttpHttpClient(okHttp) }

    /** Fetches an item's file into the cache for another app to open. */
    val openElsewhere: OpenElsewhere by lazy { OpenElsewhere(OkHttpHttpClient(reportingOkHttp), cacheDir) }

    private val applicationScope = CoroutineScope(SupervisorJob())

    /**
     * The app's one core, made on the IO dispatcher from [onCreate]: no code constructs it
     * on the main thread. `MainActivity` holds the splash screen until it is made.
     */
    lateinit var coreStartup: CoreStartup<HoardCore>
        private set

    override fun onCreate() {
        super.onCreate()
        coreStartup = CoreStartup(applicationScope, Dispatchers.IO) {
            HoardCore(
                http,
                // The tokens are not backed up: they are sealed by a key that stays on the device.
                KeystoreSecretStore(File(noBackupFilesDir, "device-tokens"), KeystoreCipher()),
                File(filesDir, "core").apply { mkdirs() }.path,
                null,
            )
        }
    }
}
