package dev.beaw.hoard.http

import dev.beaw.hoard.core.HttpMethod
import dev.beaw.hoard.core.HttpRequest
import java.net.ServerSocket
import java.time.Duration
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The client's blocking work has a budget of threads of its own (issue #38): a request
 * completes while every thread of `Dispatchers.IO` itself is held. Nothing here waits a
 * fixed time: the threads are held on a latch, and the bound only turns a hang into a
 * failure.
 */
class ReadBudgetTest {
    @Test
    fun a_request_completes_while_every_thread_of_the_shared_io_pool_is_held() = runBlocking {
        val server = ServerSocket(0, 1, java.net.InetAddress.getLoopbackAddress())
        val serving = Thread {
            server.accept().use { socket ->
                // Read the request's head, up to its blank line, then answer.
                val head = socket.getInputStream().bufferedReader(Charsets.ISO_8859_1)
                do { val line = head.readLine().orEmpty() } while (line.isNotEmpty())
                socket.getOutputStream().apply {
                    write("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".toByteArray())
                    flush()
                }
            }
        }.apply { isDaemon = true; start() }

        // As many threads as Dispatchers.IO may run: 64, or the processors if more.
        val threads = maxOf(64, Runtime.getRuntime().availableProcessors())
        val started = CountDownLatch(threads)
        val release = CountDownLatch(1)
        val held = (1..threads).map {
            launch(Dispatchers.IO) {
                started.countDown()
                release.await()
            }
        }
        try {
            assertTrue("every thread is held", started.await(30, TimeUnit.SECONDS))
            val request = HttpRequest(HttpMethod.GET, "http://127.0.0.1:${server.localPort}/", emptyList(), ByteArray(0))
            val response = withTimeout(WITHIN) { OkHttpHttpClient().send(request, Duration.ofSeconds(30)) }
            assertEquals(200, response.head.status.toInt())
            assertEquals("ok", response.body.decodeToString())
        } finally {
            release.countDown()
            held.forEach { it.cancelAndJoin() }
            server.close()
            serving.join()
        }
    }

    private companion object {
        /** A bound that turns a hang into a failure, not a wait. */
        val WITHIN = kotlin.time.Duration.parse("30s")
    }
}
