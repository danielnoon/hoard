package dev.beaw.hoard.core

import java.nio.file.Files
import java.time.Duration
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The paired-libraries view-model across the real binding layer, on the host's JVM:
 * Kotlin implements the core's [HttpClient] with canned answers and its [SecretStore] in
 * memory, and the core pairs through them (docs/design/core.md, "Bindings").
 */
class LibrariesTest {

    private val code = "ab".repeat(16)
    private val link = "hoard://pair?at=http%3A%2F%2F10.0.0.5%3A4673&code=$code"

    /** Answers by path; records the paths asked. */
    private class CannedHttp : HttpClient {
        val paths = CopyOnWriteArrayList<String>()

        private val answers = mapOf(
            "/api/server-info" to
                """{"api_version":1,"server_version":"9","library_name":"lounge"}""",
            "/api/codes/read" to
                """{"kind":"device","library_name":"lounge","user_name":"ann","role":"editor","expires_at":1000}""",
            "/api/codes/use" to
                """{"token":"tok","user":{"id":1,"name":"ann","role":"editor","sensitive_granted":false,"owner":false,"created_at":1},"device":{"id":7,"user_id":1,"name":"Phone","local":false,"shows_sensitive":false,"created_at":2,"last_seen_at":null},"library_name":"lounge"}""",
        )

        override suspend fun send(request: HttpRequest, timeout: Duration): HttpResponse {
            val path = request.url.substringAfter("://").substringAfter('/').let { "/$it" }
            paths.add(path)
            val body = answers[path]
            return if (body == null) {
                reply(404, """{"code":"not_found","message":"no"}""")
            } else {
                reply(200, body)
            }
        }

        override suspend fun open(request: HttpRequest, timeouts: StreamTimeouts): OpenResponse =
            throw IllegalStateException("not used")

        private fun reply(status: Int, body: String) = HttpResponse(
            HttpResponseHead(status.toUShort(), listOf(HttpHeader("content-type", "application/json"))),
            body.toByteArray(),
        )
    }

    private class MemorySecrets : SecretStore {
        val kept = HashMap<String, String>()
        override fun get(key: String): String? = kept[key]
        override fun set(key: String, secret: String) {
            kept[key] = secret
        }
        override fun remove(key: String) {
            kept.remove(key)
        }
    }

    private class Recording : LibrariesListener {
        val states = CopyOnWriteArrayList<LibrariesState>()
        override fun onChange(state: LibrariesState) {
            states.add(state)
        }
    }

    private class Throwing : LibrariesListener {
        @Volatile var calls = 0
        override fun onChange(state: LibrariesState) {
            calls++
            throw IllegalStateException("a listener that throws")
        }
    }

    private fun waitUntil(timeoutMillis: Long = 10_000, condition: () -> Boolean) {
        val deadline = System.currentTimeMillis() + timeoutMillis
        while (!condition()) {
            check(System.currentTimeMillis() < deadline) { "timed out waiting for the listener" }
            Thread.sleep(10)
        }
    }

    @Test
    fun looks_pairs_and_tells_listeners_and_a_throwing_one_is_dropped() = runBlocking {
        val http = CannedHttp()
        val secrets = MemorySecrets()
        val dir = Files.createTempDirectory("hoard-libraries-test")
        val core = HoardCore(http, secrets, dir.toString(), null)
        val throwing = Throwing()
        val recording = Recording()
        core.watchLibraries(throwing)
        core.watchLibraries(recording)

        val look = core.look(link)
        assertEquals("lounge", look.libraryName)
        assertEquals("http://10.0.0.5:4673", look.address)
        assertEquals("ann", look.userName)
        assertEquals(LibraryRole.EDITOR, look.role)
        assertEquals(CodeKind.DEVICE, look.kind)
        assertTrue(core.state().libraries.isEmpty())

        val entry = core.pair(link, "Phone")
        assertEquals("http://10.0.0.5:4673", entry.id)
        assertEquals("Phone", entry.deviceName)
        assertEquals("tok", secrets.kept["device-token http://10.0.0.5:4673"])
        assertEquals(listOf(entry), core.state().libraries)
        assertEquals(entry.id, core.state().active)

        // A second change reaches the listener that still works, not the one that threw.
        // The core tells listeners from its own thread, so wait for it.
        core.pair(link, "Phone")
        waitUntil { recording.states.lastOrNull() == core.state() && recording.states.size >= 2 }
        assertEquals(1, throwing.calls)
        Unit
    }
}
