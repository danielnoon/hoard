# 0012: The core pulls a streamed HTTP response; the platform does not push it

- Date: 2026-12-07
- Status: Accepted

## Context

[Decision 0005](0005-platform-http-behind-a-trait.md) put the core's HTTP behind a trait
each platform implements, and expected the event stream to be "delivered through a
callback", because the binding tool has no stream type.

The `spike-android-bindings` spike built both shapes with UniFFI 0.33.0 and ran each for
60 seconds on a Pixel 11 Pro (Android 17) on 2026-12-07, OkHttp reading the server's
event stream and a parser in Rust turning it into events:

- **Push:** `async fn stream(request, sink)`. Kotlin reads the body and feeds a sink
  object the core owns. 239 events, arriving as sent; cancelling closed the connection.
- **Pull:** `async fn open(request)` returns the response head and a body handle Kotlin
  implements; the core calls `async fn next_chunk()` on it. 240 events, arriving as
  sent; cancelling closed the connection.

Both work. They differ in what has to be written around them:

- Push needs a bounded channel in the core for backpressure, and a rule for the end of
  the body: the sink stays alive on the Kotlin side until Java's garbage collector runs,
  so the channel closing cannot be the signal, and the core must wait on the call and
  the channel together and drain the channel when the call returns. Kotlin needs a
  watcher that cancels the OkHttp call when its coroutine is cancelled, because a
  blocking read does not notice cancellation.
- Pull needs none of that. The core asks for a chunk when it wants one, a failed read
  is the error of that call, and stopping is one call that releases the body.

## Decision

The HTTP trait's streamed response is pulled: the platform returns the response head
with a body the core reads chunk by chunk and releases when it stops. The owner chose
this on 2026-12-07 over keeping the push shape and over leaving the choice to M1.

## Consequences

- A streamed body maps directly onto a Rust `Stream`, onto `reqwest`'s chunked body on
  the desktop, and onto a queue of chunks in the in-memory implementation used by tests.
- The core must release a body explicitly. Dropping the last Rust reference to a
  foreign object frees only its handle; the Kotlin object is told nothing.
- With UniFFI 0.33.0 an async method of a foreign-implemented trait cannot return
  `Arc<dyn Trait>` directly; it compiles when the handle is a field of a record. The
  trait method that releases the body cannot be named `close` or `destroy`.
- The platform's body implementation must cope with a release arriving while a read is
  blocked on another thread. On Android, cancelling the OkHttp call ends the read.
- Continuous updates from the core to the UI are unaffected: those stay listener
  callbacks. Only the HTTP seam changes.
- Each chunk costs one async call across the binding layer. At the event stream's rate
  this is nothing; it was not measured for bulk downloads, which the core does not do
  (media bytes are fetched by the platform's own libraries).
