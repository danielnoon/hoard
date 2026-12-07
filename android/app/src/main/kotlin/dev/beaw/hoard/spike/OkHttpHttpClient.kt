package dev.beaw.hoard.spike

import dev.beaw.hoard.spike.core.BodySink
import dev.beaw.hoard.spike.core.Header
import dev.beaw.hoard.spike.core.HttpClient
import dev.beaw.hoard.spike.core.HttpException
import dev.beaw.hoard.spike.core.HttpRequest
import dev.beaw.hoard.spike.core.HttpResponse
import dev.beaw.hoard.spike.core.HttpResponseHead
import dev.beaw.hoard.spike.core.OpenResponse
import dev.beaw.hoard.spike.core.ResponseBody
import java.io.IOException
import java.net.ConnectException
import java.net.NoRouteToHostException
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlin.coroutines.cancellation.CancellationException
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import okhttp3.Call
import okhttp3.Callback
import okhttp3.Headers
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response

/** The core's HTTP trait, implemented with the app's one OkHttp client. */
class OkHttpHttpClient(private val client: OkHttpClient) : HttpClient {
    /** How many calls were cancelled because the core dropped its future. */
    val cancelledCalls = AtomicInteger()

    override suspend fun send(request: HttpRequest): HttpResponse = classify {
        // For the error check: an exception that is not an HttpException.
        check(!request.url.endsWith("/throw")) { "deliberately unclassified" }
        client.newCall(request.toOkHttp()).await().use { response ->
            val body = withContext(Dispatchers.IO) { response.body.bytes() }
            HttpResponse(response.code.toUShort(), response.headers.toCore(), body)
        }
    }

    // Push shape: this side reads the body and feeds the core's sink.
    override suspend fun stream(request: HttpRequest, sink: BodySink) = classify {
        val call = client.newCall(request.toOkHttp())
        call.await().use { response ->
            // A blocking read does not notice coroutine cancellation; cancelling the
            // call is what unblocks it.
            cancellingCallWhenCancelled(call) {
                if (!sink.onHead(response.head())) return@cancellingCallWhenCancelled
                val source = response.body.source()
                val buffer = ByteArray(CHUNK)
                while (true) {
                    val n = withContext(Dispatchers.IO) { source.read(buffer) }
                    if (n == -1) break
                    // Suspends while the core's channel is full: backpressure.
                    if (!sink.onChunk(buffer.copyOf(n))) break
                }
            }
        }
    }

    // Pull shape: this side hands back the open body and the core reads it.
    override suspend fun open(request: HttpRequest): OpenResponse = classify {
        val call = client.newCall(request.toOkHttp())
        val response = call.await()
        OpenResponse(response.head(), OkHttpBody(call, response))
    }

    private suspend fun Call.await(): Response = suspendCancellableCoroutine { continuation ->
        continuation.invokeOnCancellation {
            cancelledCalls.incrementAndGet()
            cancel()
        }
        enqueue(object : Callback {
            override fun onFailure(call: Call, e: IOException) {
                continuation.resumeWithException(e)
            }

            override fun onResponse(call: Call, response: Response) {
                continuation.resume(response) { _, unused, _ -> unused.close() }
            }
        })
    }

    private suspend fun <T> cancellingCallWhenCancelled(call: Call, block: suspend () -> T): T =
        coroutineScope {
            val watcher = launch(start = CoroutineStart.UNDISPATCHED) {
                try {
                    awaitCancellation()
                } finally {
                    if (!this@coroutineScope.isActive) {
                        cancelledCalls.incrementAndGet()
                        call.cancel()
                    }
                }
            }
            try {
                block()
            } finally {
                watcher.cancel()
            }
        }

    companion object {
        const val CHUNK = 8 * 1024
    }
}

private class OkHttpBody(private val call: Call, private val response: Response) : ResponseBody {
    private val source = response.body.source()
    private val reading = AtomicBoolean(false)
    private val closed = AtomicBoolean(false)

    override suspend fun nextChunk(): ByteArray? = classify {
        val buffer = ByteArray(OkHttpHttpClient.CHUNK)
        reading.set(true)
        try {
            val n = withContext(Dispatchers.IO) { source.read(buffer) }
            if (n == -1) null else buffer.copyOf(n)
        } catch (e: IOException) {
            if (closed.get()) throw HttpException.Cancelled() else throw e
        } finally {
            reading.set(false)
            if (closed.get()) response.close()
        }
    }

    // Called by the core when it stops reading, possibly while a read is blocked on
    // another thread: cancelling the call is what ends that read.
    override fun release() {
        closed.set(true)
        call.cancel()
        if (!reading.get()) response.close()
    }
}

/** The explicit part of the trait's contract: which failure becomes which error. */
private suspend inline fun <T> classify(block: () -> T): T =
    try {
        block()
    } catch (e: CancellationException) {
        throw e
    } catch (e: HttpException) {
        throw e
    } catch (e: ConnectException) {
        throw HttpException.Connect(e.toString())
    } catch (e: UnknownHostException) {
        throw HttpException.Connect(e.toString())
    } catch (e: NoRouteToHostException) {
        throw HttpException.Connect(e.toString())
    } catch (e: SocketTimeoutException) {
        throw HttpException.Timeout(e.toString())
    } catch (e: IOException) {
        // OkHttp reports its own cancellation as an IOException.
        if (!currentCoroutineContext().isActive) throw CancellationException("cancelled", e)
        throw HttpException.Unexpected(e.toString())
    }

private fun HttpRequest.toOkHttp(): Request {
    val builder = Request.Builder().url(url)
    headers.forEach { builder.addHeader(it.name, it.value) }
    builder.method(method, body?.toRequestBody())
    return builder.build()
}

private fun Headers.toCore(): List<Header> = map { (name, value) -> Header(name, value) }

private fun Response.head() = HttpResponseHead(code.toUShort(), headers.toCore())
