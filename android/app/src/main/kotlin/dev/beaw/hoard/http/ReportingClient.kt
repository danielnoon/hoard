// The client the app's own requests go over (docs/design/android.md, "Network").
package dev.beaw.hoard.http

import okhttp3.Dispatcher
import okhttp3.OkHttpClient

/**
 * [base] for the requests the app sends itself, telling [report] of each answer
 * ([AnswerReporter]). Its calls are its own, so cancelling them reaches none of the core's,
 * and a request whose connection failed is not sent again below the caller, which would send
 * it where it was going with the token it had.
 */
fun reportingClient(base: OkHttpClient, report: (url: String, status: Int) -> Unit): OkHttpClient =
    base.newBuilder()
        .dispatcher(Dispatcher())
        .retryOnConnectionFailure(false)
        .addInterceptor(AnswerReporter(report))
        .build()

/**
 * The device is on another network: the calls of [reporting], queued and running, were made
 * for the one before and are cancelled, and then the core is told ([tellCore]), so nothing
 * the core's new choice brings about is cancelled with them.
 */
fun onNetworkChange(reporting: OkHttpClient, tellCore: () -> Unit) {
    reporting.dispatcher.cancelAll()
    tellCore()
}
