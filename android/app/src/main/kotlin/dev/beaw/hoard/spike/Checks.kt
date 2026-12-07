package dev.beaw.hoard.spike

import android.content.Context
import android.content.pm.PackageManager
import android.os.SystemClock
import android.system.Os
import android.system.OsConstants
import android.util.Log
import dev.beaw.hoard.spike.core.Core
import dev.beaw.hoard.spike.core.StreamShape
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.count
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.OkHttpClient

const val TAG = "HoardSpike"
const val LOCAL_NETWORK_PERMISSION = "android.permission.ACCESS_LOCAL_NETWORK"

enum class State { PENDING, RUNNING, PASS, FAIL, INFO }

data class Check(val id: String, val title: String, val state: State = State.PENDING, val detail: String = "")

/** A check that found something to record, without a right or wrong answer. */
class Info(val detail: String)

class Failed(message: String) : Exception(message)

private fun require(condition: Boolean, message: () -> String) {
    if (!condition) throw Failed(message())
}

/** Process-wide, so a rotated or relaunched activity sees the same run. */
object Spike {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var running: Job? = null

    val checks = MutableStateFlow(emptyList<Check>())

    private val http by lazy {
        OkHttpHttpClient(
            OkHttpClient.Builder()
                // Short, so a connection Android silently blocks fails quickly.
                .connectTimeout(5, TimeUnit.SECONDS)
                .build()
        )
    }
    private val core by lazy { Core(http) }

    private val titles = linkedMapOf(
        "load" to "Native library loads",
        "pagesize" to "Page size of this device",
        "async" to "Async Rust call as a suspend fun",
        "cancel" to "Cancel drops the Rust future",
        "get" to "GET through OkHttp",
        "echo" to "4 MiB body each way",
        "errors" to "Typed errors",
        "cancel-http" to "Cancel reaches OkHttp",
        "ticks" to "1,000 ticks as a Flow",
        "flood" to "Callback throughput",
        "events-push" to "Event stream, push shape",
        "events-pull" to "Event stream, pull shape",
        "tailscale" to "Tailscale address",
        "lan" to "LAN address",
    )

    fun start(context: Context, tailscale: String, lan: String, only: Set<String>?, seconds: Int) {
        val app = context.applicationContext
        val ids = titles.keys.filter { only == null || it in only }
        running?.cancel()
        checks.value = ids.map { Check(it, titles.getValue(it)) }
        running = scope.launch {
            for (id in ids) {
                set(id, State.RUNNING, "")
                val (state, detail) = try {
                    when (val result = run(id, app, tailscale, lan, seconds)) {
                        is Info -> State.INFO to result.detail
                        else -> State.PASS to result.toString()
                    }
                } catch (e: Failed) {
                    State.FAIL to (e.message ?: "failed")
                } catch (e: kotlinx.coroutines.CancellationException) {
                    throw e
                } catch (e: Throwable) {
                    State.FAIL to "${e::class.java.name}: ${e.message}"
                }
                set(id, state, detail)
            }
            Log.i(TAG, "RUN COMPLETE")
        }
    }

    private fun set(id: String, state: State, detail: String, log: Boolean = true) {
        checks.update { list -> list.map { if (it.id == id) it.copy(state = state, detail = detail) else it } }
        if (log) Log.i(TAG, "CHECK $id $state $detail")
    }

    private suspend fun run(id: String, context: Context, tailscale: String, lan: String, seconds: Int): Any =
        when (id) {
            "load" -> {
                core
                "library loaded; dropped=${core.droppedCount()} active=${core.activeTasks()}"
            }

            "pagesize" -> Info("${Os.sysconf(OsConstants._SC_PAGESIZE)} bytes")

            "async" -> {
                val direct = core.pingDirect(50u)
                val spawned = core.pingSpawned(50u)
                require(direct.startsWith("pong") && spawned.startsWith("pong")) { "$direct / $spawned" }
                "direct: $direct | spawned: $spawned | resumed on [${Thread.currentThread().name}]"
            }

            "cancel" -> {
                val direct = dropsWhenCancelled { core.slowDirect(60_000u) }
                val spawned = dropsWhenCancelled { core.slowSpawned(60_000u) }
                "direct: dropped after $direct ms | spawned: dropped after $spawned ms"
            }

            "get" -> {
                val hello = core.fetchHello(tailscale)
                require(hello.status.toInt() == 200 && hello.n == 42u) { "$hello" }
                "status ${hello.status}, n=${hello.n} parsed in Rust from \"${hello.greeting}\""
            }

            "echo" -> {
                val timings = ArrayList<String>()
                for (size in listOf(64 * 1024, 1024 * 1024, 4 * 1024 * 1024)) {
                    // Twice each; the second is the steadier number.
                    core.echo(tailscale, size.toUInt())
                    val report = core.echo(tailscale, size.toUInt())
                    require(report.requestIntact && report.responseIntact) { "$report" }
                    timings.add("${size / 1024} KiB: ${report.millis} ms")
                }
                timings.joinToString(" | ")
            }

            "errors" -> {
                val refused = core.outcomeOf("http://127.0.0.1:9/")
                val thrown = core.outcomeOf("$tailscale/throw")
                val missing = core.outcomeOf("$tailscale/missing")
                require(refused.startsWith("Connect")) { "refused port gave: $refused" }
                require(thrown.startsWith("Unexpected")) { "thrown exception gave: $thrown" }
                require(missing == "Ok 404") { "404 gave: $missing" }
                "refused -> $refused | thrown -> $thrown | 404 -> $missing"
            }

            "cancel-http" -> {
                val cancelledBefore = http.cancelledCalls.get()
                val droppedBefore = core.droppedCount()
                val job = scope.launch { runCatching { core.slowHttp(tailscale) } }
                delay(1_000)
                val started = SystemClock.elapsedRealtime()
                job.cancelAndJoin()
                val ok = withTimeoutOrNull(3_000) {
                    while (http.cancelledCalls.get() == cancelledBefore || core.droppedCount() == droppedBefore) delay(10)
                    true
                }
                require(ok == true) {
                    "calls cancelled: ${http.cancelledCalls.get() - cancelledBefore}, " +
                        "rust drops: ${core.droppedCount() - droppedBefore}"
                }
                "OkHttp call cancelled and Rust task dropped ${SystemClock.elapsedRealtime() - started} ms after cancel"
            }

            "ticks" -> {
                val threads = ConcurrentHashMap.newKeySet<String>()
                val started = SystemClock.elapsedRealtime()
                val seen = core.ticks(1u, 0u, threads).take(1_000).toList()
                val elapsed = SystemClock.elapsedRealtime() - started
                require(seen == (0 until 1_000).map { it.toULong() }) { "out of order or missing: ${seen.take(20)}" }
                val stopped = withTimeoutOrNull(2_000) {
                    while (core.activeTasks() != 0L) delay(10)
                    true
                }
                require(stopped == true) { "task still running after the Flow was cancelled" }
                "1,000 in order in $elapsed ms; callback threads $threads; task stopped on cancel"
            }

            "flood" -> {
                val threads = ConcurrentHashMap.newKeySet<String>()
                val started = SystemClock.elapsedRealtime()
                val n = core.ticks(0u, 200_000u, threads).count()
                val elapsed = (SystemClock.elapsedRealtime() - started).coerceAtLeast(1)
                require(n == 200_000) { "got $n of 200,000" }
                Info("200,000 callbacks in $elapsed ms (${200_000L * 1000 / elapsed}/s) on $threads")
            }

            "events-push" -> events(tailscale, StreamShape.PUSH, seconds, id)
            "events-pull" -> events(tailscale, StreamShape.PULL, seconds, id)

            "tailscale" -> Info("${core.outcomeOf("$tailscale/hello")} | ${permission(context)}")
            "lan" -> Info("${core.outcomeOf("$lan/hello")} | ${permission(context)}")

            else -> throw Failed("no such check")
        }

    /** Starts [call], cancels it, and returns how long Rust took to drop the future. */
    private suspend fun dropsWhenCancelled(call: suspend () -> String): Long {
        val before = core.droppedCount()
        val job = scope.launch { runCatching { call() } }
        delay(300)
        val started = SystemClock.elapsedRealtime()
        job.cancelAndJoin()
        val ok = withTimeoutOrNull(3_000) {
            while (core.droppedCount() == before) delay(5)
            true
        }
        require(ok == true) { "the Rust future was not dropped within 3 s of cancellation" }
        return SystemClock.elapsedRealtime() - started
    }

    private suspend fun events(baseUrl: String, shape: StreamShape, seconds: Int, id: String): String {
        val arrivals = ArrayList<Long>()
        val ids = ArrayList<Long>()
        var lastChunks = 0uL
        val started = SystemClock.elapsedRealtime()
        // The collection is cancelled by the timeout: that is the cancel under test.
        withTimeoutOrNull(seconds * 1_000L) {
            core.events(baseUrl, shape).collect { event ->
                arrivals.add(SystemClock.elapsedRealtime() - started)
                ids.add(event.id?.toLongOrNull() ?: -1)
                lastChunks = event.chunksSeen
                if (ids.size % 4 == 0) {
                    set(id, State.RUNNING, "${ids.size} events, last \"${event.data}\"", log = false)
                }
            }
            throw Failed("the stream ended by itself after ${ids.size} events")
        }
        require(ids.size >= seconds * 2) { "only ${ids.size} events in $seconds s" }
        require(ids == (ids.first() until ids.first() + ids.size).toList()) { "ids not consecutive: ${ids.take(20)}" }
        val gaps = arrivals.zipWithNext { a, b -> b - a }
        require(arrivals.first() < 3_000) { "first event only after ${arrivals.first()} ms" }
        require(gaps.max() < 2_000) { "a gap of ${gaps.max()} ms: events were batched" }
        val stopped = withTimeoutOrNull(3_000) {
            while (core.activeTasks() != 0L) delay(10)
            true
        }
        require(stopped == true) { "core task still running after the Flow was cancelled" }
        return "${ids.size} events in $seconds s, first after ${arrivals.first()} ms, " +
            "gaps ${gaps.min()}-${gaps.max()} ms, $lastChunks chunks; task stopped on cancel"
    }

    private fun permission(context: Context): String {
        val declared = context.packageManager
            .getPackageInfo(context.packageName, PackageManager.GET_PERMISSIONS)
            .requestedPermissions.orEmpty()
            .contains(LOCAL_NETWORK_PERMISSION)
        val granted = context.checkSelfPermission(LOCAL_NETWORK_PERMISSION) == PackageManager.PERMISSION_GRANTED
        return "local-network permission declared=$declared granted=$granted"
    }
}
