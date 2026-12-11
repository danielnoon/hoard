package dev.beaw.hoard

import android.app.Application
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.http.OkHttpHttpClient
import dev.beaw.hoard.secrets.KeystoreCipher
import dev.beaw.hoard.secrets.KeystoreSecretStore
import java.io.File
import okhttp3.OkHttpClient

/**
 * The app's one core and one HTTP client, made when first asked for
 * (docs/design/android.md, "The app's structure").
 */
class HoardApplication : Application() {

    /** The app's OkHttp client, kept here so the image loader and player can share its pool. */
    val okHttp: OkHttpClient by lazy { OkHttpClient() }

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
