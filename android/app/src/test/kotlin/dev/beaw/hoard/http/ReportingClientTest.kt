package dev.beaw.hoard.http

import java.io.IOException
import java.net.InetAddress
import java.net.ServerSocket
import okhttp3.Call
import okhttp3.Callback
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertTrue
import org.junit.Test

/** The client of the app's own requests (docs/design/android.md, "Network"). */
class ReportingClientTest {
    /** Takes connections and never answers. */
    private val server = ServerSocket(0, 50, InetAddress.getLoopbackAddress())
    private val request = Request.Builder().url("http://127.0.0.1:${server.localPort}/api/me").build()
    private val base = OkHttpClient()
    private val reporting = reportingClient(base) { _, _ -> }

    private val unheeded = object : Callback {
        override fun onFailure(call: Call, e: IOException) = Unit

        override fun onResponse(call: Call, response: Response) = response.close()
    }

    @After
    fun stop() {
        base.dispatcher.cancelAll()
        reporting.dispatcher.cancelAll()
        server.close()
    }

    @Test
    fun it_has_a_dispatcher_of_its_own_and_never_sends_a_request_again() {
        assertNotSame(base.dispatcher, reporting.dispatcher)
        assertFalse(reporting.retryOnConnectionFailure)
    }

    @Test
    fun a_change_of_network_cancels_its_calls_queued_and_running_before_the_core_is_told() {
        reporting.dispatcher.maxRequestsPerHost = 1
        val running = reporting.newCall(request).apply { enqueue(unheeded) }
        val queued = reporting.newCall(request).apply { enqueue(unheeded) }
        val cores = base.newCall(request).apply { enqueue(unheeded) }
        val whenTold = mutableListOf<Boolean>()
        onNetworkChange(reporting) { whenTold += listOf(running.isCanceled(), queued.isCanceled(), cores.isCanceled()) }
        assertEquals(listOf(true, true, false), whenTold)
    }
}
