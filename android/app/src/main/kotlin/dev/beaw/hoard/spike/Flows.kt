package dev.beaw.hoard.spike

import dev.beaw.hoard.spike.core.Core
import dev.beaw.hoard.spike.core.EventListener
import dev.beaw.hoard.spike.core.HttpException
import dev.beaw.hoard.spike.core.ServerEvent
import dev.beaw.hoard.spike.core.StreamShape
import dev.beaw.hoard.spike.core.TickListener
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.callbackFlow

// The whole of the hand-written layer between a core listener and a Flow. The listener
// is synchronous and is called on a core thread, so it must not block: `trySend` into
// an unlimited buffer for events that must all arrive. A view-model's state would use
// `conflate()` instead and keep only the latest.

fun Core.ticks(intervalMs: ULong, limit: ULong, threads: MutableSet<String>): Flow<ULong> =
    callbackFlow {
        val subscription = subscribeTicks(intervalMs, limit, object : TickListener {
            override fun onTick(tick: ULong) {
                threads.add(Thread.currentThread().name)
                trySend(tick)
            }

            override fun onDone() {
                close()
            }
        })
        awaitClose {
            subscription.cancel()
            subscription.close()
        }
    }.buffer(Channel.UNLIMITED)

fun Core.events(baseUrl: String, shape: StreamShape): Flow<ServerEvent> =
    callbackFlow {
        val subscription = watchEvents(baseUrl, shape, object : EventListener {
            override fun onEvent(event: ServerEvent) {
                trySend(event)
            }

            // A stream that ends by itself ends the Flow, with the error if there is one.
            override fun onEnd(error: HttpException?) {
                close(error)
            }
        })
        awaitClose {
            subscription.cancel()
            subscription.close()
        }
    }.buffer(Channel.UNLIMITED)
