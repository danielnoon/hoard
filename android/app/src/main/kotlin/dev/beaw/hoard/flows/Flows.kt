// The core's listeners, each wrapped once as a Flow (docs/design/core.md, "Listeners").
// A listener is called on a core thread and returns at once; the core sends a state when
// it changes and may skip one between, so each Flow conflates.
package dev.beaw.hoard.flows

import dev.beaw.hoard.core.BatchSummary
import dev.beaw.hoard.core.GridListener
import dev.beaw.hoard.core.GridModel
import dev.beaw.hoard.core.GridState
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.ItemViewer
import dev.beaw.hoard.core.LibrariesListener
import dev.beaw.hoard.core.LibrariesState
import dev.beaw.hoard.core.ShellListener
import dev.beaw.hoard.core.ShellModel
import dev.beaw.hoard.core.ShellState
import dev.beaw.hoard.core.UploadListState
import dev.beaw.hoard.core.UploadListener
import dev.beaw.hoard.core.UploadQueue
import dev.beaw.hoard.core.ViewerListener
import dev.beaw.hoard.core.ViewerState
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.conflate

/** The paired libraries: the current state first, then each change. */
fun HoardCore.libraries(): Flow<LibrariesState> = callbackFlow {
    val id = watchLibraries(object : LibrariesListener {
        override fun onChange(state: LibrariesState) {
            trySend(state)
        }
    })
    awaitClose { unwatchLibraries(id) }
}.conflate()

/** The shell's state: the current state first, then each change. */
fun ShellModel.states(): Flow<ShellState> = callbackFlow {
    val id = watch(object : ShellListener {
        override fun onChange(state: ShellState) {
            trySend(state)
        }
    })
    awaitClose { unwatch(id) }
}.conflate()

/** A grid's state: the current state first, then each change. */
fun GridModel.states(): Flow<GridState> = callbackFlow {
    val id = watch(object : GridListener {
        override fun onChange(state: GridState) {
            trySend(state)
        }
    })
    // A late unwatch on a model that was closed meanwhile has nothing left to stop.
    awaitClose { try { unwatch(id) } catch (_: IllegalStateException) {} }
}.conflate()

/** A viewer's state: the current state first, then each change. */
fun ItemViewer.states(): Flow<ViewerState> = callbackFlow {
    val id = watch(object : ViewerListener {
        override fun onChange(state: ViewerState) {
            trySend(state)
        }
    })
    // A late unwatch on a viewer that was closed meanwhile has nothing left to stop.
    awaitClose { try { unwatch(id) } catch (_: IllegalStateException) {} }
}.conflate()

/**
 * The upload queue's state: the current state first, then each change. The end of a
 * batch is not in it; a screen that tells it watches the queue itself.
 */
fun UploadQueue.states(): Flow<UploadListState> = callbackFlow {
    val id = watch(object : UploadListener {
        override fun onChange(state: UploadListState) {
            trySend(state)
        }

        override fun onBatchFinished(batch: BatchSummary) = Unit
    })
    awaitClose { unwatch(id) }
}.conflate()
