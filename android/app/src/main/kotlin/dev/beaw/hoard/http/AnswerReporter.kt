package dev.beaw.hoard.http

import okhttp3.Interceptor
import okhttp3.Response

/**
 * Tells [report] of each answer to a request the app sends itself, with the request's URL and
 * the answer's status, so the core knows that the library answers (`HoardCore.answered`,
 * docs/design/core.md, "Listeners"). A request that gets no answer reports nothing, nor one
 * that never goes to the network (only the cache may answer it).
 */
class AnswerReporter(private val report: (url: String, status: Int) -> Unit) : Interceptor {
    override fun intercept(chain: Interceptor.Chain): Response =
        chain.proceed(chain.request()).also {
            // What only the cache may answer never reaches the library: OkHttp answers it itself.
            if (!it.request.cacheControl.onlyIfCached) report(it.request.url.toString(), it.code)
        }
}
