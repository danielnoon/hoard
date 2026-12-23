package dev.beaw.hoard.http

import java.io.IOException
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.runBlocking
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import org.junit.Assert.assertEquals
import org.junit.Test

/** The request that asks whether a library answers, with canned answers. */
class LibraryCheckTest {
    private val told = CopyOnWriteArrayList<Pair<String, Int>>()

    private fun check(address: String, answer: Interceptor) = runBlocking {
        LibraryCheck(
            OkHttpClient.Builder()
                .addInterceptor(AnswerReporter { at, status -> told.add(at to status) })
                .addInterceptor(answer)
                .build(),
        ).ask(address)
    }

    private val ok = Interceptor { chain ->
        Response.Builder().request(chain.request()).protocol(Protocol.HTTP_1_1)
            .code(200).message("canned").body("{}".toResponseBody()).build()
    }

    @Test
    fun an_answer_is_told_by_the_time_the_check_returns() {
        check("http://10.0.0.5:4673", ok)
        assertEquals(listOf("http://10.0.0.5:4673/api/server-info" to 200), told.toList())
    }

    @Test
    fun a_library_that_does_not_answer_is_no_error_and_tells_nothing() {
        check("http://10.0.0.5:4673") { throw IOException("refused") }
        check("not an address", ok)
        assertEquals(emptyList<Any>(), told.toList())
    }
}
