package dev.beaw.hoard.http

import dev.beaw.hoard.core.HttpClient
import dev.beaw.hoard.core.HttpException
import dev.beaw.hoard.core.HttpRequest
import dev.beaw.hoard.core.HttpResponse
import dev.beaw.hoard.core.OpenResponse
import dev.beaw.hoard.core.StreamTimeouts

class OkHttpHttpClient : HttpClient {
    override suspend fun send(request: HttpRequest, timeout: java.time.Duration): HttpResponse =
        throw HttpException.Unexpected("not built yet")

    override suspend fun open(request: HttpRequest, timeouts: StreamTimeouts): OpenResponse =
        throw HttpException.Unexpected("not built yet")
}
