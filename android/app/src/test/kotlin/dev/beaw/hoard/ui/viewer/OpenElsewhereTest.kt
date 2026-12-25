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
import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.nio.file.Files
import java.time.Duration
import java.util.concurrent.atomic.AtomicInteger
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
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
        val fetched = within { open.fetch("item", "a b.png", request, 11) { progress.add(it) } }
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
                val job = async(Dispatchers.Default, start = CoroutineStart.DEFAULT) { open.fetch("item", "a.png", request, 11) {} }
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
        assertEquals(Fetched.Failed(FetchFailure.NoAnswer), within { down.fetch("item", "a.png", request, 11) {} })
        val lost = HeldHttp(bytes, loseAfterFirst = true)
        val open = OpenElsewhere(lost, cache)
        lost.gate.complete(Unit)
        assertEquals(Fetched.Failed(FetchFailure.NoAnswer), within { open.fetch("item", "a.png", request, 11) {} })
        assertEquals(emptyList<String>(), open.place("item", "a.png").parentFile!!.list()?.toList().orEmpty())
    }

    @Test
    fun an_answer_that_is_not_the_file_is_refused() {
        val http = HeldHttp(bytes, status = 404)
        val open = OpenElsewhere(http, cache)
        assertEquals(Fetched.Failed(FetchFailure.Refused), within { open.fetch("item", "a.png", request, 11) {} })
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

    @Test
    fun a_body_that_ends_early_is_not_kept_as_the_file() {
        val http = HeldHttp(bytes)
        val open = OpenElsewhere(http, cache)
        http.gate.complete(Unit)
        // The library said 20 bytes and sent 11.
        assertEquals(Fetched.Failed(FetchFailure.NoAnswer), within { open.fetch("item", "a.png", request, 20) {} })
        assertFalse(open.place("item", "a.png").exists())
        assertEquals(emptyList<String>(), open.place("item", "a.png").parentFile!!.list()?.toList().orEmpty())
    }

    @Test
    fun a_kept_file_of_the_wrong_size_is_fetched_again_and_replaced() {
        val http = HeldHttp(bytes)
        val open = OpenElsewhere(http, cache)
        val old = open.place("item", "a.png")
        old.parentFile!!.mkdirs()
        old.writeText("stale")
        assertNull(open.cached("item", "a.png", 11))
        http.gate.complete(Unit)
        val fetched = within { open.fetch("item", "a.png", request, 11) {} }
        assertArrayEquals("hello world".toByteArray(), (fetched as Fetched.Ready).file.readBytes())
        assertEquals(old, open.cached("item", "a.png", 11))
    }

    @Test
    fun a_full_device_while_writing_is_no_room_with_nothing_left() {
        val http = HeldHttp(bytes)
        val full = object : OutputStream() {
            override fun write(b: Int) = throw IOException("write failed: ENOSPC (No space left on device)")
            override fun write(b: ByteArray, off: Int, len: Int) = throw IOException("write failed: ENOSPC (No space left on device)")
        }
        val open = OpenElsewhere(http, cache, sink = { _: File -> full })
        http.gate.complete(Unit)
        assertEquals(Fetched.Failed(FetchFailure.NoRoom), within { open.fetch("item", "a.png", request, 11) {} })
        assertEquals(emptyList<String>(), open.place("item", "a.png").parentFile!!.list()?.toList().orEmpty())
    }

    @Test
    fun a_fetch_clears_partial_files_a_killed_process_left_for_its_item() {
        val http = HeldHttp(bytes)
        val open = OpenElsewhere(http, cache)
        val dir = open.place("item", "a.png").parentFile!!
        dir.mkdirs()
        File(dir, "a.png.part").writeText("half")
        File(dir, "other.mov.part").writeText("half")
        File(dir, "kept.txt").writeText("whole")
        http.gate.complete(Unit)
        within { open.fetch("item", "a.png", request, 11) {} }
        assertEquals(listOf("a.png", "kept.txt"), dir.list()!!.sorted())
    }

    @Test
    fun a_long_file_name_fits_the_file_system_with_its_part_suffix_and_keeps_its_extension() {
        val ascii = "a".repeat(400) + ".jpeg"
        val safe = safeFileName(ascii)
        assertTrue(safe.endsWith(".jpeg"))
        assertTrue((safe + ".part").toByteArray(Charsets.UTF_8).size <= 255)
        // Three bytes a character in UTF-8: 120 characters would be 360 bytes.
        val wide = "写".repeat(120) + ".png"
        val safeWide = safeFileName(wide)
        assertTrue(safeWide.endsWith(".png"))
        assertTrue((safeWide + ".part").toByteArray(Charsets.UTF_8).size <= 255)
        assertTrue(safeWide.removeSuffix(".png").all { it == '写' })
        // A pair of surrogates is never split.
        val emoji = safeFileName("😀".repeat(100))
        assertTrue((emoji + ".part").toByteArray(Charsets.UTF_8).size <= 255)
        assertEquals(emoji, String(emoji.toByteArray(Charsets.UTF_8), Charsets.UTF_8))
        assertEquals("😀".repeat(emoji.length / 2), emoji)
    }

    private val scope = kotlinx.coroutines.CoroutineScope(Dispatchers.Default)

    @org.junit.After
    fun stopScope() {
        scope.coroutineContext[kotlinx.coroutines.Job]?.cancel()
    }

    @Test
    fun open_in_another_app_offers_a_kept_file_at_once_without_a_dialog() {
        val http = HeldHttp(bytes)
        val opener = OpenElsewhere(http, cache)
        val kept = opener.place("item", "a.png")
        kept.parentFile!!.mkdirs()
        kept.writeText("hello world")
        val app = OpenInAnotherApp(opener, scope)
        app.open("item", "a.png", Which.Shown, "a.png", 11, "image/png") { ToFetch.With(request) }
        assertEquals(OpenOutcome.Offer(kept, "image/png"), within { app.outcomes.receive() })
        assertNull(app.fetching.value)
        assertEquals(0, http.opened.get())
    }

    @Test
    fun open_in_another_app_fetches_once_at_a_time_under_its_dialog_then_offers_the_file() {
        val http = HeldHttp(bytes)
        val app = OpenInAnotherApp(OpenElsewhere(http, cache), scope)
        app.open("item", "a.png", Which.Shown, "a.png", 11, "image/png") { ToFetch.With(request) }
        assertEquals(Fetching("a.png", 11), app.fetching.value)
        within { http.firstSent.await() }
        // A second Open in another app while the first fetches does nothing.
        app.open("item", "a.png", Which.Shown, "a.png", 11, "image/png") { ToFetch.With(request) }
        assertEquals(1, http.opened.get())
        assertEquals(6L, within { app.fetched.first { it == 6L } })
        http.gate.complete(Unit)
        val offered = within { app.outcomes.receive() } as OpenOutcome.Offer
        assertArrayEquals("hello world".toByteArray(), offered.file.readBytes())
        assertNull(within { app.fetching.first { it == null } })
    }

    @Test
    fun open_in_another_app_says_why_a_fetch_failed() {
        val http = HeldHttp(bytes, status = 404)
        val app = OpenInAnotherApp(OpenElsewhere(http, cache), scope)
        app.open("item", "a.png", Which.Shown, "a.png", 11, null) { ToFetch.With(request) }
        assertEquals(OpenOutcome.Failed(FetchFailure.Refused), within { app.outcomes.receive() })
    }

    @Test
    fun cancel_closes_the_dialog_at_once_offers_nothing_and_a_cancelled_fetch_never_closes_a_newer_ones_dialog() {
        val http = HeldHttp(bytes)
        val app = OpenInAnotherApp(OpenElsewhere(http, cache), scope)
        app.open("item", "a.png", Which.Shown, "a.png", 11, null) { ToFetch.With(request) }
        within { http.firstSent.await() }
        app.cancel()
        assertNull(app.fetching.value)
        // A new fetch at once, before the cancelled one has wound down.
        app.open("item", "b.png", Which.Shown, "b.png", 11, null) { ToFetch.With(request) }
        within { http.released.await() }
        // The cancelled fetch has ended: the new one's dialog stays.
        assertEquals(Fetching("b.png", 11), app.fetching.value)
        http.gate.complete(Unit)
        val offered = within { app.outcomes.receive() } as OpenOutcome.Offer
        assertEquals("b.png", offered.file.name)
        // Nothing came of the cancelled one, and nothing of it is kept.
        assertTrue(app.outcomes.tryReceive().isFailure)
        assertFalse(OpenElsewhere(http, cache).place("item", "a.png").exists())
    }

    @Test
    fun the_original_and_the_shown_file_of_one_item_are_kept_apart_under_the_same_name_and_size() {
        val http = HeldHttp(bytes)
        val opener = OpenElsewhere(http, cache)
        http.gate.complete(Unit)
        val shown = (within { opener.fetch("item", "a.png", request, 11) {} } as Fetched.Ready).file
        assertNull(opener.cached("item", "a.png", 11, Which.Original))
        val original = (within { opener.fetch("item", "a.png", request, 11, Which.Original) {} } as Fetched.Ready).file
        assertEquals(File(cache, "open/item/a.png"), shown)
        assertEquals(File(cache, "open/item/original/a.png"), original)
        assertEquals(original, opener.cached("item", "a.png", 11, Which.Original))
        assertEquals(shown, opener.cached("item", "a.png", 11))
        assertEquals(2, http.opened.get())
    }

    @Test
    fun a_kept_file_is_offered_without_asking_for_its_request() {
        val opener = OpenElsewhere(HeldHttp(bytes), cache)
        val kept = opener.place("item", "a.jxl", Which.Original)
        kept.parentFile!!.mkdirs()
        kept.writeText("hello world")
        val app = OpenInAnotherApp(opener, scope)
        app.open("item", "a.jxl", Which.Original, "a.jxl", 11, "image/jxl") { error("not asked") }
        assertEquals(OpenOutcome.Offer(kept, "image/jxl"), within { app.outcomes.receive() })
    }

    @Test
    fun no_request_to_fetch_with_fails_with_its_reason_and_nothing_is_fetched() {
        val http = HeldHttp(bytes)
        val app = OpenInAnotherApp(OpenElsewhere(http, cache), scope)
        app.open("item", "a.png", Which.Shown, "a.png", 11, null) { ToFetch.Not(FetchFailure.Refused) }
        assertEquals(OpenOutcome.Failed(FetchFailure.Refused), within { app.outcomes.receive() })
        assertNull(within { app.fetching.first { it == null } })
        assertEquals(0, http.opened.get())
    }

    @Test
    fun the_wait_for_the_request_is_under_the_dialog_and_cancel_ends_it() {
        val http = HeldHttp(bytes)
        val app = OpenInAnotherApp(OpenElsewhere(http, cache), scope)
        val asked = CompletableDeferred<Unit>()
        val ended = CompletableDeferred<Unit>()
        app.open("item", "a.png", Which.Shown, "a.png", 11, null) {
            asked.complete(Unit)
            try {
                CompletableDeferred<ToFetch>().await()
            } finally {
                ended.complete(Unit)
            }
        }
        within { asked.await() }
        assertEquals(Fetching("a.png", 11), app.fetching.value)
        app.cancel()
        within { ended.await() }
        assertNull(app.fetching.value)
        assertTrue(app.outcomes.tryReceive().isFailure)
        assertEquals(0, http.opened.get())
    }

    @Test
    fun a_press_made_as_soon_as_an_outcome_arrives_is_not_dropped() {
        val app = OpenInAnotherApp(OpenElsewhere(HeldHttp(bytes), cache), scope)
        val second = CompletableDeferred<Fetching?>()
        // Unconfined: the press is made inside the send, the earliest there can be one.
        scope.launch(Dispatchers.Unconfined) {
            app.outcomes.receive()
            app.open("item", "b.png", Which.Shown, "b.png", 11, null) { CompletableDeferred<ToFetch>().await() }
            second.complete(app.fetching.value)
        }
        app.open("item", "a.png", Which.Shown, "a.png", 11, null) { ToFetch.Not(FetchFailure.NoAnswer) }
        assertEquals(Fetching("b.png", 11), within { second.await() })
        app.cancel()
    }

    @Test
    fun a_shown_file_named_original_makes_way_for_the_originals_directory() {
        val http = HeldHttp(bytes)
        val opener = OpenElsewhere(http, cache)
        val shown = opener.place("item", "original")
        shown.parentFile!!.mkdirs()
        shown.writeText("hello world")
        http.gate.complete(Unit)
        val fetched = within { opener.fetch("item", "a.jxl", request, 11, Which.Original) {} }
        assertArrayEquals("hello world".toByteArray(), (fetched as Fetched.Ready).file.readBytes())
        assertEquals(File(shown, "a.jxl"), fetched.file)
    }
}
