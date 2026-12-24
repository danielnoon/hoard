package dev.beaw.hoard.testing

import dev.beaw.hoard.core.HttpClient
import dev.beaw.hoard.core.HttpException
import dev.beaw.hoard.core.HttpHeader
import dev.beaw.hoard.core.HttpRequest
import dev.beaw.hoard.core.HttpResponse
import dev.beaw.hoard.core.HttpResponseHead
import dev.beaw.hoard.core.OpenResponse
import dev.beaw.hoard.core.ResponseBody
import dev.beaw.hoard.core.SecretStore
import dev.beaw.hoard.core.StreamTimeouts
import dev.beaw.hoard.core.proofAnswer
import java.time.Duration
import java.util.concurrent.CopyOnWriteArrayList

/** A pairing link the canned server answers to. */
val PAIRING_LINK = "hoard://pair?to=http%3A%2F%2F10.0.0.5%3A4673&code=${"ab".repeat(16)}"

/** The token pairing with [CannedHttp] gives a device. */
val DEVICE_TOKEN = "cd".repeat(32)

/** The ID of the library [CannedHttp] answers as at [host]: each host is a library of its own. */
fun libraryId(host: String): String =
    host.toByteArray().joinToString("") { "%02x".format(it) }.padEnd(32, '0').take(32)

/**
 * The core's [HttpClient] with canned answers for pairing with [PAIRING_LINK]: by path,
 * 404 for any other; renaming this device answers with the name asked for, and a request for
 * a proof with the proof. Records the paths asked. Streams are not answered.
 */
class CannedHttp : HttpClient {
    val paths = CopyOnWriteArrayList<String>()

    /** Refusals by path, in place of the answer: the status and the error's code. */
    val refusals = java.util.concurrent.ConcurrentHashMap<String, Pair<Int, String>>()

    /** Nothing answers: every request fails to connect. */
    @Volatile var down = false

    /** Paths that fail to connect, whatever [down] says. */
    val unreachable: MutableSet<String> = java.util.concurrent.ConcurrentHashMap.newKeySet()

    /** Hosts where nothing answers. */
    val downHosts: MutableSet<String> = java.util.concurrent.ConcurrentHashMap.newKeySet()

    /** Every host answers as this host's library, in place of one of its own. */
    @Volatile var oneLibrary: String? = null

    /** The hosts asked, in the order of [paths]. */
    val hosts = CopyOnWriteArrayList<String>()

    /**
     * A path whose request waits: it completes [reached] when it arrives and answers once
     * [release] is completed, so a test can act while the request is in flight.
     */
    @Volatile var holdPath: String? = null
    val reached = kotlinx.coroutines.CompletableDeferred<Unit>()
    val release = kotlinx.coroutines.CompletableDeferred<Unit>()

    /** What `/api/server-info` answers with, to make the server newer or older. */
    @Volatile var apiVersion = 1

    /** More answers by path, for a test to set: a grid's items, say. */
    val extra = java.util.concurrent.ConcurrentHashMap<String, String>()

    /** Stands in the answers for the ID of the library at the host asked. */
    private val CANNED_ID = "the library's id"

    private val answers = mapOf(
        "/api/server-info" to
            """{"api_version":1,"server_version":"9","library_name":"lounge","library_id":"$CANNED_ID"}""",
        "/api/codes/read" to
            """{"kind":"device","library_name":"lounge","user_name":"ann","role":"editor","expires_at":1000}""",
        // Revoking this device, which forgetting a library does.
        "/api/devices/7" to "",
        "/api/codes/use" to
            """{"token":"$DEVICE_TOKEN","user":{"id":1,"name":"ann","role":"editor","sensitive_granted":false,"owner":false,"created_at":1},"device":{"id":7,"user_id":1,"name":"Phone","local":false,"shows_sensitive":false,"created_at":2,"last_seen_at":null},"library_name":"lounge"}""",
    )

    override suspend fun send(request: HttpRequest, timeout: Duration): HttpResponse {
        val full = request.url.substringAfter("://").substringAfter('/').let { "/$it" }
        paths.add(full)
        val host = request.url.substringAfter("://").substringBefore('/').substringBefore(':')
        hosts.add(host)
        // A request is answered by its path, whatever its query.
        val path = full.substringBefore('?')
        if (path == holdPath) {
            reached.complete(Unit)
            release.await()
        }
        if (down || path in unreachable || host in downHosts) throw HttpException.Connect("refused")
        refusals[path]?.let { (status, code) ->
            return reply(status, """{"code":"$code","message":"canned"}""")
        }
        if (path == "/api/me/device") {
            // Renaming this device: the answer names it as the request did.
            val name = Regex("\"name\":\"([^\"]*)\"").find(request.body.decodeToString())?.groupValues?.get(1)
            return reply(
                200,
                """{"id":7,"user_id":1,"name":"$name","local":false,"shows_sensitive":false,"created_at":2,"last_seen_at":null}""",
            )
        }
        val library = libraryId(oneLibrary ?: host)
        if (path == "/api/prove") return reply(200, proofAnswer(DEVICE_TOKEN, library, request.body))
        val body = (extra[path] ?: answers[path])
            ?.replace("\"api_version\":1", "\"api_version\":$apiVersion")
            ?.replace(CANNED_ID, library)
        return if (body == null) {
            reply(404, """{"code":"not_found","message":"no"}""")
        } else {
            reply(200, body)
        }
    }

    /** The event stream opens and stays open; else it does not open. */
    @Volatile var streamUp = false

    /** Completed to cut the stream that is open: the next read fails. */
    @Volatile var cut = kotlinx.coroutines.CompletableDeferred<Unit>()

    /** The status and error code the stream is refused with, in place of opening. */
    @Volatile var streamRefusal: Pair<Int, String>? = null

    /** The streams opened, for a test to wait on. */
    val opened = java.util.concurrent.atomic.AtomicInteger()

    /** Set, an open waits for it before it is answered: the attempt hangs. */
    @Volatile var holdStream: kotlinx.coroutines.CompletableDeferred<Unit>? = null

    override suspend fun open(request: HttpRequest, timeouts: StreamTimeouts): OpenResponse {
        opened.incrementAndGet()
        holdStream?.await()
        streamRefusal?.let { (status, code) ->
            var sent = false
            return OpenResponse(
                HttpResponseHead(status.toUShort(), listOf(HttpHeader("content-type", "application/json"))),
                object : ResponseBody {
                    override suspend fun nextChunk(): ByteArray? =
                        if (sent) null else "{\"code\":\"$code\",\"message\":\"canned\"}".toByteArray().also { sent = true }
                    override fun release() = Unit
                },
            )
        }
        if (!streamUp || down) throw HttpException.Connect("refused")
        val mine = cut
        return OpenResponse(
            HttpResponseHead(200u, listOf(HttpHeader("content-type", "text/event-stream"))),
            object : ResponseBody {
                override suspend fun nextChunk(): ByteArray? {
                    mine.await()
                    throw HttpException.ConnectionLost("cut")
                }
                override fun release() = Unit
            },
        )
    }

    private fun reply(status: Int, body: String) = HttpResponse(
        HttpResponseHead(status.toUShort(), listOf(HttpHeader("content-type", "application/json"))),
        body.toByteArray(),
    )
}

/** The core's [SecretStore] in memory. */
class MemorySecrets : SecretStore {
    val kept = HashMap<String, String>()
    override fun get(key: String): String? = kept[key]
    override fun set(key: String, secret: String) {
        kept[key] = secret
    }
    override fun remove(key: String) {
        kept.remove(key)
    }
}
