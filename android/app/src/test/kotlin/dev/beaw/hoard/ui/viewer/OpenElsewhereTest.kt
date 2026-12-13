package dev.beaw.hoard.ui.viewer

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
import java.nio.file.Files
import java.time.Duration
import java.util.concurrent.atomic.AtomicInteger
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Open in another app's fetch (docs/design/android-screens.md, "Open in another app"), over a
 * double whose body is held from the start: each chunk after the first waits for the test.
 */
class OpenElsewhereTest {
    /** Answers one stream of [chunks] with [status]; after the first chunk it waits on [gate]. */
    private class HeldHttp(
        private val chunks: List<ByteArray>,
        private val status: Int = 200,
        private val failConnect: Boolean = false,
        private val loseAfterFirst: Boolean = false,
    ) : HttpClient {
        val opened = AtomicInteger()
        val firstSent = CompletableDeferred<Unit>()
        val gate = CompletableDeferred<Unit>()
        val released = CompletableDeferred<Unit>()

        override suspend fun send(request: HttpRequest, timeout: Duration): HttpResponse =
            throw HttpException.Unexpected("not used")

        override suspend fun open(request: HttpRequest, timeouts: StreamTimeouts): OpenResponse {
            opened.incrementAndGet()
            if (failConnect) throw HttpException.Connect("refused")
            var next = 0
            return OpenResponse(
                HttpResponseHead(status.toUShort(), listOf(HttpHeader("content-type", "image/png"))),
                object : ResponseBody {
                    override suspend fun nextChunk(): ByteArray? {
                        if (next == 1) {
                            firstSent.complete(Unit)
                            gate.await()
                            if (loseAfterFirst) throw HttpException.ConnectionLost("cut")
                        }
                        return chunks.getOrNull(next++)
                    }

                    override fun release() {
                        released.complete(Unit)
                    }
                },
            )
        }
    }

    private val request = HttpRequest(HttpMethod.GET, "http://x/api/items/i/files/b", emptyList(), ByteArray(0))
    private val cache = Files.createTempDirectory("hoard-open-test").toFile()
    private val bytes = listOf("hello ".toByteArray(), "world".toByteArray())

    private fun <T> within(block: suspend () -> T): T = runBlocking { withTimeout(30.seconds) { block() } }

    @Test
    fun a_fetch_writes_the_whole_file_reporting_its_progress_and_a_second_is_offered_at_once() {
        val http = HeldHttp(bytes)
        val open = OpenElsewhere(http, cache)
        val progress = mutableListOf<Long>()
        assertNull(open.cached("item", "a b.png", 11))
        http.gate.complete(Unit)
        val fetched = within { open.fetch("item", "a b.png", request) { progress.add(it) } }
        val file = (fetched as Fetched.Ready).file
        assertArrayEquals("hello world".toByteArray(), file.readBytes())
        assertEquals(listOf(6L, 11L), progress)
        assertEquals(file, open.cached("item", "a b.png", 11))
        assertTrue(within { http.released.await(); true })
        // A file of another size is not the item's file.
        assertNull(open.cached("item", "a b.png", 12))
    }

    @Test
    fun cancelling_stops_the_fetch_and_leaves_no_partial_file() {
        val http = HeldHttp(bytes)
        val open = OpenElsewhere(http, cache)
        within {
            val fetching = kotlinx.coroutines.coroutineScope {
                val job = async(Dispatchers.Default, start = CoroutineStart.DEFAULT) { open.fetch("item", "a.png", request) {} }
                http.firstSent.await()
                job.cancel()
                job.join()
                job
            }
            assertTrue(fetching.isCancelled)
        }
        within { http.released.await() }
        val dir = open.place("item", "a.png").parentFile!!
        assertFalse(open.place("item", "a.png").exists())
        assertEquals(emptyList<String>(), dir.list()?.toList().orEmpty())
    }

    @Test
    fun a_library_that_does_not_answer_or_loses_the_connection_is_no_answer_with_nothing_left() {
        val down = OpenElsewhere(HeldHttp(bytes, failConnect = true), cache)
        assertEquals(Fetched.Failed(FetchFailure.NoAnswer), within { down.fetch("item", "a.png", request) {} })
        val lost = HeldHttp(bytes, loseAfterFirst = true)
        val open = OpenElsewhere(lost, cache)
        lost.gate.complete(Unit)
        assertEquals(Fetched.Failed(FetchFailure.NoAnswer), within { open.fetch("item", "a.png", request) {} })
        assertEquals(emptyList<String>(), open.place("item", "a.png").parentFile!!.list()?.toList().orEmpty())
    }

    @Test
    fun an_answer_that_is_not_the_file_is_refused() {
        val http = HeldHttp(bytes, status = 404)
        val open = OpenElsewhere(http, cache)
        assertEquals(Fetched.Failed(FetchFailure.Refused), within { open.fetch("item", "a.png", request) {} })
        within { http.released.await() }
        assertFalse(open.place("item", "a.png").exists())
    }

    @Test
    fun a_full_device_is_told_apart() {
        assertTrue(isNoRoom(IOException("write failed: ENOSPC (No space left on device)")))
        assertFalse(isNoRoom(IOException("connection reset")))
    }

    @Test
    fun a_file_name_is_made_safe_for_the_cache() {
        assertEquals("photo.png", safeFileName("photo.png"))
        assertEquals("a_b_c", safeFileName("a/b\\c"))
        assertEquals("hidden", safeFileName("..hidden"))
        assertEquals("file", safeFileName(null))
        assertEquals("file", safeFileName(".."))
    }
}
