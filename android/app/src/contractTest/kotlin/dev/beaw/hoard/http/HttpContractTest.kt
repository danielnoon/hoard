package dev.beaw.hoard.http

import dev.beaw.hoard.core.HttpContractFailure
import dev.beaw.hoard.core.httpContractCases
import dev.beaw.hoard.core.runHttpContractCase
import kotlinx.coroutines.runBlocking
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized

/**
 * The core's HTTP contract suite against [OkHttpHttpClient], one test per case. Each case
 * runs in Rust, with its scripted server, and drives the client across the real binding
 * layer (docs/design/core.md, "The contract suite"). The same class runs on the host's
 * JVM and on a device.
 */
@RunWith(Parameterized::class)
class HttpContractTest(private val case: String) {

    @Test
    fun passes() = runBlocking {
        try {
            runHttpContractCase(case, client)
        } catch (failure: HttpContractFailure) {
            fail(failure.describe())
        }
    }

    private fun HttpContractFailure.describe() = when (this) {
        is HttpContractFailure.Failed -> detail
        is HttpContractFailure.UnknownCase -> "the core has no case named $name"
    }

    companion object {
        /** One client for every case, as the app will share one. */
        private val client = OkHttpHttpClient()

        @JvmStatic
        @Parameterized.Parameters(name = "{0}")
        fun cases(): List<String> = httpContractCases().also {
            check(it.isNotEmpty()) { "the core reports no contract cases" }
        }
    }
}
