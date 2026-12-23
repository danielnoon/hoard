package dev.beaw.hoard.http

import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume
import kotlinx.coroutines.suspendCancellableCoroutine
import okhttp3.Call
import okhttp3.Callback
import okhttp3.ConnectionPool
import okhttp3.Dispatcher
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response

/**
 * Asks a library whether it answers, by the one request that needs no token and reads nothing
 * of the library's. [reporting] tells the core of the answer (`HoardApplication.reportingOkHttp`).
 *
 * Each check opens a connection of its own, since one kept from before the network went may
 * be dead without saying so, and has a dispatcher of its own, so that it does not queue
 * behind thumbnails that hang.
 */
class LibraryCheck(reporting: OkHttpClient) {
    private val client = reporting.newBuilder()
        .connectionPool(ConnectionPool(0, 1, TimeUnit.SECONDS))
        .dispatcher(Dispatcher())
        .callTimeout(5, TimeUnit.SECONDS)
        .build()

    /** Returns once the library at [address] answered or did not. */
    suspend fun ask(address: String) {
        val url = "${address.trimEnd('/')}/api/server-info".toHttpUrlOrNull() ?: return
        val call = client.newCall(Request.Builder().url(url).build())
        suspendCancellableCoroutine { waiting ->
            waiting.invokeOnCancellation { call.cancel() }
            call.enqueue(object : Callback {
                override fun onResponse(call: Call, response: Response) {
                    response.close()
                    waiting.resume(Unit)
                }

                override fun onFailure(call: Call, e: IOException) = waiting.resume(Unit)
            })
        }
    }
}
