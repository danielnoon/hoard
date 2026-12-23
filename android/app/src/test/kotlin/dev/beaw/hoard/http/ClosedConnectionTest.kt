package dev.beaw.hoard.http

import dev.beaw.hoard.core.HttpException
import dev.beaw.hoard.core.HttpMethod
import dev.beaw.hoard.core.HttpRequest
import dev.beaw.hoard.core.StreamTimeouts
import java.io.BufferedReader
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.time.Duration
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test

/**
 * A connection the server closed while it was kept for the next request: Hoard's closes one
 * idle for 30 seconds (docs/design/server.md, "Listening"), and any server does when it stops.
 */
class ClosedConnectionTest {
    private val server = ServerSocket(0, 50, InetAddress.getLoopbackAddress())
    private val base = "http://127.0.0.1:${server.localPort}"

    /** The connections the server took, in order, and the requests it read, as "connection: METHOD path". */
    private val sockets = CopyOnWriteArrayList<Socket>()
    private val requests = CopyOnWriteArrayList<String>()

    /** Whether the server answers a request it read, or closes the connection without a word. */
    @Volatile
    private var answers: (path: String) -> Boolean = { true }

    private val accepting = Thread {
        while (true) {
            val socket = try { server.accept() } catch (_: java.io.IOException) { return@Thread }
            sockets.add(socket)
            val number = sockets.size
            Thread { serve(number, socket) }.apply { isDaemon = true }.start()
        }
    }.apply { isDaemon = true; start() }

    private fun serve(number: Int, socket: Socket) = try {
        socket.use {
            val from = it.getInputStream().bufferedReader(Charsets.ISO_8859_1)
            while (true) {
                val (method, path) = readRequest(from) ?: break
                requests.add("$number: $method $path")
                if (!answers(path)) break
                it.getOutputStream().apply {
                    write("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".toByteArray())
                    flush()
                }
            }
        }
    } catch (_: java.io.IOException) {
        // The client, or the test, closed it.
    }

    private fun readRequest(from: BufferedReader): Pair<String, String>? {
        val line = from.readLine() ?: return null
        do { val header = from.readLine().orEmpty() } while (header.isNotEmpty())
        return line.split(" ").let { it[0] to it[1] }
    }

    private val client = OkHttpHttpClient()

    private fun request(path: String, method: HttpMethod = HttpMethod.GET) = HttpRequest(method, base + path, emptyList(), ByteArray(0))

    private suspend fun send(path: String, method: HttpMethod = HttpMethod.GET): String =
        client.send(request(path, method), LONG).body.decodeToString()

    @After
    fun stop() {
        server.close()
        sockets.forEach(Socket::close)
        accepting.join()
    }

    @Test
    fun a_read_after_the_server_closed_the_kept_connection_is_answered_on_a_new_one() = runBlocking {
        assertEquals("ok", send("/first"))
        sockets.single().close()
        assertEquals("ok", send("/item"))
        assertEquals(listOf("1: GET /first", "2: GET /item"), requests.toList())
    }

    @Test
    fun a_streamed_read_is_answered_on_a_new_connection_too() = runBlocking {
        assertEquals("ok", send("/first"))
        sockets.single().close()
        val opened = client.open(request("/file"), StreamTimeouts(LONG, LONG))
        assertEquals("ok", opened.body.nextChunk()?.decodeToString())
        assertNull(opened.body.nextChunk())
        assertEquals(listOf("1: GET /first", "2: GET /file"), requests.toList())
    }

    @Test
    fun one_new_try_is_enough_however_many_kept_connections_the_server_closed() = runBlocking {
        // Three at once, each answered once all are read: three connections are kept.
        val read = CountDownLatch(3)
        answers = { read.countDown(); read.await(30, TimeUnit.SECONDS) }
        listOf("/a", "/b", "/c").map { async { send(it) } }.awaitAll()
        assertEquals(3, sockets.size)
        sockets.forEach(Socket::close)
        assertEquals("ok", send("/item"))
        assertEquals("4: GET /item", requests.last())
    }

    @Test
    fun a_request_that_changes_something_is_not_sent_again() = runBlocking {
        assertEquals("ok", send("/first"))
        answers = { false }
        assertLost { send("/item", HttpMethod.POST) }
        assertEquals(listOf("1: GET /first", "1: POST /item"), requests.toList())
    }

    @Test
    fun a_read_lost_on_a_connection_of_its_own_is_not_sent_again() = runBlocking {
        answers = { false }
        assertLost { send("/item") }
        assertEquals(listOf("1: GET /item"), requests.toList())
    }

    @Test
    fun a_read_lost_again_on_the_new_connection_fails() = runBlocking {
        assertEquals("ok", send("/first"))
        answers = { false }
        assertLost { send("/item") }
        assertEquals(listOf("1: GET /first", "1: GET /item", "2: GET /item"), requests.toList())
    }

    private fun assertLost(work: suspend () -> Unit) {
        assertThrows(HttpException.ConnectionLost::class.java) { runBlocking { work() } }
    }
}

/** A bound that turns a hang into a failure, not a wait. */
private val LONG = Duration.ofSeconds(30)
