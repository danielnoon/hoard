package dev.beaw.hoard

import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Assert.assertThrows
import org.junit.Test

/** The core's maker runs once, on the dispatcher it is given (docs/design/android.md, "The app's structure"). */
class CoreStartupTest {
    private val executor = Executors.newSingleThreadExecutor { Thread(it, "core-maker") }
    private val dispatcher = executor.asCoroutineDispatcher()
    private val scope = CoroutineScope(SupervisorJob())

    @After
    fun stop() {
        scope.cancel()
        executor.shutdownNow()
    }

    @Test
    fun the_maker_runs_once_on_the_given_dispatcher_and_await_returns_its_core() = runBlocking {
        val core = Any()
        val runs = AtomicInteger()
        var thread = ""
        val startup = CoreStartup(scope, dispatcher) {
            runs.incrementAndGet()
            thread = Thread.currentThread().name
            core
        }
        assertSame(core, startup.await())
        assertSame(core, startup.await())
        assertEquals(1, runs.get())
        assertTrue(thread, thread.startsWith("core-maker"))
        assertTrue(startup.ready)
    }

    @Test
    fun a_failure_is_rethrown_by_await_and_counts_as_ready() = runBlocking {
        val startup = CoreStartup<Any>(scope, dispatcher) { throw IllegalStateException("no core") }
        val error = runCatching { startup.await() }.exceptionOrNull()
        assertTrue(error is IllegalStateException)
        assertEquals("no core", error!!.message)
        assertTrue(startup.ready)
        assertNull(startup.made)
    }

    @Test
    fun it_is_not_ready_while_the_maker_runs() = runBlocking {
        val inside = java.util.concurrent.CountDownLatch(1)
        val go = java.util.concurrent.CountDownLatch(1)
        val startup = CoreStartup(scope, dispatcher) {
            inside.countDown()
            go.await()
            1
        }
        inside.await()
        assertFalse(startup.ready)
        assertNull(startup.made)
        go.countDown()
        assertEquals(1, startup.await())
        assertEquals(1, startup.made)
    }

    @Test
    fun restart_after_a_failure_makes_the_core_again() = runBlocking {
        val runs = AtomicInteger()
        val startup = CoreStartup(scope, dispatcher) {
            if (runs.incrementAndGet() == 1) throw IllegalStateException("no core") else "core"
        }
        assertTrue(runCatching { startup.await() }.isFailure)
        startup.restart()
        assertEquals("core", startup.await())
        assertEquals(2, runs.get())
    }

    @Test
    fun restart_does_nothing_unless_the_last_make_failed() = runBlocking {
        val runs = AtomicInteger()
        val startup = CoreStartup(scope, dispatcher) { runs.incrementAndGet() }
        assertEquals(1, startup.await())
        startup.restart()
        assertEquals(1, startup.await())
        assertEquals(1, runs.get())
    }
}
