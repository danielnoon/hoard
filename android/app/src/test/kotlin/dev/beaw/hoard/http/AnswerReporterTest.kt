package dev.beaw.hoard.http

import java.io.IOException
import okhttp3.CacheControl
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Request
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

/** What the core is told of the requests the app sends itself, with canned answers. */
class AnswerReporterTest {
    private val told = mutableListOf<Pair<String, Int>>()

    private fun get(url: String, answer: Interceptor) =
        OkHttpClient.Builder()
            .addInterceptor(AnswerReporter { at, status -> told.add(at to status) })
            .addInterceptor(answer)
            .build()
            .newCall(Request.Builder().url(url).build())
            .execute()

    private fun status(code: Int) = Interceptor { chain ->
        Response.Builder().request(chain.request()).protocol(Protocol.HTTP_1_1)
            .code(code).message("canned").body("ok".toResponseBody()).build()
    }

    @Test
    fun every_answer_is_told_with_its_address_and_status() {
        val url = "http://10.0.0.5:4673/api/items/1/files/ab/thumbnails/256"
        get(url, status(200)).use { assertEquals("ok", it.body.string()) }
        get(url, status(404)).close()
        assertEquals(listOf(url to 200, url to 404), told)
    }

    @Test
    fun a_request_that_gets_no_answer_tells_nothing() {
        assertThrows(IOException::class.java) { get("http://10.0.0.5:4673/api/me") { throw IOException("refused") } }
        assertEquals(emptyList<Any>(), told)
    }

    @Test
    fun a_request_only_the_cache_may_answer_tells_nothing() {
        // OkHttp answers it 504 itself, without the network: that is no answer of the library's.
        val client = OkHttpClient.Builder().addInterceptor(AnswerReporter { at, status -> told.add(at to status) }).build()
        val request = Request.Builder().url("http://127.0.0.1:1/api/me").cacheControl(CacheControl.FORCE_CACHE).build()
        client.newCall(request).execute().use { assertEquals(504, it.code) }
        assertEquals(emptyList<Any>(), told)
    }
}
