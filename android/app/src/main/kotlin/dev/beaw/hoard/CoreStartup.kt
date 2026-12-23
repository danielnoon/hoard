package dev.beaw.hoard

import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async

/**
 * Makes the app's one core (a [T]; `HoardCore` in the app) once, on [dispatcher], from
 * [scope], as soon as it is built, so the main thread never does (docs/design/android.md,
 * "The app's structure"). A failure is held until [await], which rethrows it; [restart] tries again.
 */
class CoreStartup<T>(
    private val scope: CoroutineScope,
    private val dispatcher: CoroutineDispatcher,
    private val make: () -> T,
) {
    @Volatile
    private var deferred: Deferred<T> = start()

    private fun start(): Deferred<T> = scope.async(dispatcher, start = CoroutineStart.DEFAULT) { make() }

    /** Makes the core again when the last try failed; does nothing otherwise. */
    @Synchronized
    fun restart() {
        if (deferred.isCancelled) deferred = start()
    }

    /** The core is made, or making it failed: [await] will not wait. */
    val ready: Boolean get() = deferred.isCompleted

    /** The core if it is made; null while it is being made, or when making it failed. */
    @OptIn(ExperimentalCoroutinesApi::class)
    val made: T? get() = deferred.let { if (it.isCompleted && !it.isCancelled) it.getCompleted() else null }

    /** The core, or the failure of making it, rethrown. */
    suspend fun await(): T = deferred.await()
}
