package dev.beaw.hoard.http

import dev.beaw.hoard.core.HttpClient
import dev.beaw.hoard.core.HttpException
import dev.beaw.hoard.core.HttpHeader
import dev.beaw.hoard.core.HttpMethod
import dev.beaw.hoard.core.HttpRequest
import dev.beaw.hoard.core.HttpResponse
import dev.beaw.hoard.core.HttpResponseHead
import dev.beaw.hoard.core.OpenResponse
import dev.beaw.hoard.core.ResponseBody
import dev.beaw.hoard.core.StreamTimeouts
import java.io.IOException
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.SocketTimeoutException
import java.util.Locale
import java.util.concurrent.Executor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import kotlin.coroutines.cancellation.CancellationException
import kotlin.time.toKotlinDuration
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.asExecutor
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.isActive
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import okhttp3.Call
import okhttp3.Connection
import okhttp3.EventListener
import okhttp3.Headers
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response

/**
 * The core's [HttpClient] over OkHttp, following the contract in docs/design/core.md
 * ("The contract"); what it does and why is in docs/design/android.md ("The HTTP trait in
 * Kotlin").
 *
 * Every time limit the core gives is a coroutine timeout that cancels the OkHttp call,
 * which closes its connection; OkHttp's own read, write and call timeouts are off, and
 * only its connect timeout is set. Blocking work runs on its own budget of threads, and a
 * coroutine cancelled while it waits cancels the call.
 */
class OkHttpHttpClient(
    base: OkHttpClient = OkHttpClient(),
    /**
     * Where the blocking work runs: a view of [Dispatchers.IO] with a budget of its own,
     * whose threads do not count against the 64 of `Dispatchers.IO` itself, so a read
     * that waits cannot starve the rest of the app, nor the rest the reads (issue #38).
     */
    private val blocking: CoroutineDispatcher = Dispatchers.IO.limitedParallelism(BLOCKING_THREADS),
    /**
     * Called on the reading thread as it begins to block in a read of a response's body;
     * the contract suite waits for it.
     */
    private val onRead: () -> Unit = {},
) : HttpClient {

    private val client: OkHttpClient = base.newBuilder()
        // As the desktop's client: a proxy set for the network would not reach a server
        // on the local network or the tailnet.
        .proxy(Proxy.NO_PROXY)
        .followRedirects(false)
        .followSslRedirects(false)
        .retryOnConnectionFailure(false)
        .connectTimeout(CONNECT_LIMIT_SECONDS, TimeUnit.SECONDS)
        .readTimeout(0, TimeUnit.MILLISECONDS)
        .writeTimeout(0, TimeUnit.MILLISECONDS)
        .callTimeout(0, TimeUnit.MILLISECONDS)
        .addInterceptor(RetryAfterOnUnavailable.restore)
        .addNetworkInterceptor(RetryAfterOnUnavailable.hide)
        .build()

    override suspend fun send(request: HttpRequest, timeout: java.time.Duration): HttpResponse {
        return withLimit(timeout, "the response did not arrive within $timeout") {
            exchanging(request) { exchange ->
                exchange.blocking {
                    exchange.call.execute().use { response ->
                        onRead()
                        HttpResponse(response.head(), response.body.bytes())
                    }
                }
            }
        }
    }

    override suspend fun open(request: HttpRequest, timeouts: StreamTimeouts): OpenResponse {
        // A response that arrives as the call is cancelled or times out must be closed,
        // wherever between the reading thread and here the cancellation lands.
        val arrived = AtomicReference<Response?>()
        val (exchange, response) = try {
            withLimit(timeouts.head, "the head did not arrive within ${timeouts.head}") {
                exchanging(request) { exchange ->
                    exchange to exchange.blocking(onDiscard = Response::close) {
                        exchange.call.execute().also(arrived::set)
                    }
                }
            }
        } catch (e: Throwable) {
            arrived.getAndSet(null)?.close()
            throw e
        }
        val body = OkHttpResponseBody(exchange, response, timeouts.idle, onRead)
        val opened = OpenResponse(response.head(), body)
        if (!currentCoroutineContext().isActive) {
            // Nobody will release a body the core is no longer waiting for.
            opened.body.release()
            throw CancellationException("open was cancelled as the head arrived")
        }
        return opened
    }

    /**
     * Runs [work] on an exchange of [request], and once more on a new one when the first went
     * out on a kept connection that turned out to be dead ([Exchange.foundDead]): the server
     * closes one idle for 30 seconds or when it stops, which OkHttp does not look for before a
     * GET. Only for a request that is safe to repeat. The other idle connections were kept as
     * long, so they are dropped first, and the second try is not spent on another dead one.
     */
    private suspend fun <T> exchanging(request: HttpRequest, work: suspend (Exchange) -> T): T {
        val first = newExchange(request)
        try {
            return work(first)
        } catch (e: HttpException.ConnectionLost) {
            val repeatable = request.method == HttpMethod.GET || request.method == HttpMethod.HEAD
            if (!repeatable || !first.foundDead) throw e
        }
        // Closing a TLS connection writes to it, which Android refuses on the main thread.
        withContext(blocking) { client.connectionPool.evictAll() }
        return work(newExchange(request))
    }

    private fun newExchange(request: HttpRequest): Exchange {
        val okRequest = try {
            request.toOkHttp()
        } catch (e: IllegalArgumentException) {
            throw HttpException.Unexpected("the request could not be formed: ${e.message}")
        }
        val state = CallState()
        val call = client.newCall(okRequest)
        call.addEventListener(ConnectionTracker(state))
        return Exchange(call, state, blocking.asExecutor())
    }

    private companion object {
        const val CONNECT_LIMIT_SECONDS = 10L
        const val BLOCKING_THREADS = 64
    }
}

/** A response body the core pulls; [release] cancels the call and closes the response. */
private class OkHttpResponseBody(
    private val exchange: Exchange,
    private val response: Response,
    private val idle: java.time.Duration,
    private val onRead: () -> Unit,
) : ResponseBody {

    private val source = response.body.source()
    private val buffer = ByteArray(CHUNK_SIZE)
    private val lock = Any()
    private var reading = false
    private var closed = false

    override suspend fun nextChunk(): ByteArray? {
        if (exchange.released) throw HttpException.Cancelled()
        return withLimit(idle, "no byte of the body arrived for $idle") {
            exchange.blocking(onEnd = ::endRead) {
                // Marked on the reading thread, so a release either comes first and
                // the read never starts, or comes during it and leaves the close to it.
                synchronized(lock) {
                    if (exchange.released) throw HttpException.Cancelled()
                    reading = true
                }
                onRead()
                val count = source.read(buffer, 0, buffer.size)
                if (count == -1) {
                    close()
                    null
                } else {
                    buffer.copyOf(count)
                }
            }
        }
    }

    /** Called on the reading thread once its read is over, however it ended. */
    private fun endRead() {
        synchronized(lock) {
            reading = false
            if (exchange.released) close()
        }
    }

    override fun release() {
        synchronized(lock) {
            if (exchange.released) return
            exchange.released = true
            // Ends a read blocked on another thread; that thread closes the response
            // once its read is over, since an Okio source is not safe to share.
            exchange.call.cancel()
            if (!reading) close()
        }
    }

    private fun close() {
        synchronized(lock) {
            if (closed) return
            closed = true
        }
        response.close()
    }

    private companion object {
        const val CHUNK_SIZE = 64 * 1024
    }
}

/** One call, and what is known about it. */
private class Exchange(val call: Call, val state: CallState, private val executor: Executor) {
    @Volatile
    var released = false

    /** Whether the call, now failed, was sent on a connection kept from an earlier one, and no answer's head came. */
    val foundDead: Boolean get() = state.connected && !state.opened && !state.answered

    /**
     * Runs [work] on the client's blocking dispatcher and waits for it. If the waiting coroutine is
     * cancelled, the call is cancelled, which ends the work; its result is then passed
     * to [onDiscard]. [onEnd] runs on the working thread when the work is over. Failures
     * are classified by [classify].
     */
    suspend fun <T> blocking(
        onDiscard: (T) -> Unit = {},
        onEnd: () -> Unit = {},
        work: () -> T,
    ): T = suspendCancellableCoroutine { continuation ->
        continuation.invokeOnCancellation { call.cancel() }
        executor.execute {
            val result = try {
                Result.success(work())
            } catch (e: Throwable) {
                Result.failure(classify(e))
            } finally {
                onEnd()
            }
            result.fold(
                onSuccess = { value -> continuation.resume(value) { _, discarded, _ -> onDiscard(discarded) } },
                onFailure = { error -> continuation.resumeWith(Result.failure(error)) },
            )
        }
    }

    /** The one place a failure becomes an [HttpException] (docs/design/core.md, "Errors"). */
    fun classify(e: Throwable): Throwable = when {
        e is HttpException -> e
        released -> HttpException.Cancelled()
        // OkHttp's only timeout here is the connect limit; the core's own limits are
        // coroutine timeouts, which end in withLimit.
        e is SocketTimeoutException -> HttpException.Timeout(e.describe())
        e !is IOException -> HttpException.Unexpected(e.describe())
        state.connected -> HttpException.ConnectionLost(e.describe())
        else -> HttpException.Connect(e.describe())
    }
}

/** How far a call came. */
private class CallState {
    /** It had a connection: a failure before it is `Connect`, after it `ConnectionLost`. */
    @Volatile
    var connected = false

    /** It opened a connection of its own, rather than being given one kept from an earlier call. */
    @Volatile
    var opened = false

    /** The head of its answer came. */
    @Volatile
    var answered = false
}

/**
 * Keeps a call's [CallState]: connected once OkHttp hands it a connection, which is after
 * connecting and TLS. Added to each call, beside any listener the base client has.
 */
private class ConnectionTracker(private val state: CallState) : EventListener() {
    override fun connectionAcquired(call: Call, connection: Connection) {
        state.connected = true
    }

    override fun connectEnd(call: Call, inetSocketAddress: InetSocketAddress, proxy: Proxy, protocol: Protocol?) {
        state.opened = true
    }

    override fun responseHeadersEnd(call: Call, response: Response) {
        state.answered = true
    }
}

/**
 * OkHttp sends a request again when it is answered by a 503 with `Retry-After: 0`, and
 * no setting stops it; the contract allows no such retry. Below OkHttp's follow-up step,
 * [hide] renames that header on a 503; above it, [restore] puts the name back, in place,
 * so the core sees the response as it arrived.
 */
private object RetryAfterOnUnavailable {
    private const val NAME = "retry-after"
    private const val HIDDEN = "x-hoard-okhttp-hidden-retry-after"
    private const val UNAVAILABLE = 503

    val hide = Interceptor { chain -> chain.proceed(chain.request()).renamed(NAME, HIDDEN) }
    val restore = Interceptor { chain -> chain.proceed(chain.request()).renamed(HIDDEN, NAME) }

    private fun Response.renamed(from: String, to: String): Response {
        if (code != UNAVAILABLE || headers[from] == null) return this
        val renamed = Headers.Builder()
        for ((name, value) in headers) {
            renamed.add(if (name.equals(from, ignoreCase = true)) to else name, value)
        }
        return newBuilder().headers(renamed.build()).build()
    }
}

/** Runs [block] within [limit]; passing it is [HttpException.Timeout]. */
private suspend fun <T> withLimit(limit: java.time.Duration, detail: String, block: suspend () -> T): T =
    try {
        withTimeout(limit.toKotlinDuration()) { block() }
    } catch (e: TimeoutCancellationException) {
        throw HttpException.Timeout(detail)
    }

private fun Throwable.describe(): String = "${javaClass.simpleName}: $message"

private fun HttpRequest.toOkHttp(): Request {
    val headers = Headers.Builder()
    // OkHttp takes visible ASCII and tab in a value, as the desktop's client does
    // (`HeaderValue::from_str`); anything else is a request it cannot form.
    for (header in this.headers) headers.add(header.name, header.value)
    val body = when {
        body.isNotEmpty() -> body.toRequestBody(null)
        // OkHttp wants a body, even an empty one, on these.
        method == HttpMethod.POST || method == HttpMethod.PUT || method == HttpMethod.PATCH ->
            ByteArray(0).toRequestBody(null)
        else -> null
    }
    return Request.Builder()
        .url(url)
        .headers(headers.build())
        .method(method.name, body)
        .build()
}

private fun Response.head() = HttpResponseHead(
    status = code.toUShort(),
    headers = headers.map { (name, value) -> HttpHeader(name.lowercase(Locale.ROOT), value) },
)
