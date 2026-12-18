package dev.beaw.hoard

import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.async

/**
 * Makes the app's one core (a [T]; `HoardCore` in the app) once, on [dispatcher], from
 * [scope], as soon as it is built, so the main thread never does (docs/design/android.md,
 * "The app's structure"). A failure is held until [await], which rethrows it.
 */
class CoreStartup<T>(scope: CoroutineScope, dispatcher: CoroutineDispatcher, make: () -> T) {
    private val deferred: Deferred<T> = scope.async(dispatcher, start = CoroutineStart.DEFAULT) { make() }

    /** The core is made, or making it failed: [await] will not wait. */
    val ready: Boolean get() = deferred.isCompleted

    /** The core, or the failure of making it, rethrown. */
    suspend fun await(): T = deferred.await()
}
