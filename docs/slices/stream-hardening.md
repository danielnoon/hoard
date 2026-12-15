# Slice: stream-hardening

- Track: backlog-events, milestone M2
- Design areas: [core.md](../design/core.md) (Listeners; the contract's stream limits),
  [dependencies.md](../design/dependencies.md) (tokio in `hoard-dev`)
- Issues taken: #76 (outcome: closed by this slice)
- Model: medium. Each point is local to `hoard_core::events` or `hoard-dev`, and the
  plan fixes every rule and limit; the tests follow `events/tests.rs`' scripted platform
  on the paused core.

## Goal

The core's event stream backs off from a server that drops at once, retries a 408 or a
429, keeps a usable last ID, bounds what it buffers, takes only settings in range and
can be printed for debugging; `hoard-dev events` is tested and stops cleanly on Ctrl-C.

## Acceptance checks

All in `crates/hoard-core/src/events/tests.rs` (or `parser.rs`'s tests) on
`Core::paused()` with the scripted `Platform`, unless named otherwise; none waits a fixed
time.

- [ ] **Flapping.** The wait goes back to `first_wait` only once a stream has stayed
  open for `longest_wait`; a stream that opens and ends sooner leaves the wait doubling
  (owner's choice, 2026-12-15). Tests: a server that answers 200 and ends at once is
  retried at 1×, 2×, 4×… the first wait; a stream that stayed open past the longest wait
  and then ends is retried at the first wait.
- [ ] **408 and 429.** A 408 or 429 answer is retried with the usual backoff; any other
  4xx still ends the stream (owner's choice, 2026-12-15). Tests for 408, 429 and a 401
  that still ends it.
- [ ] **An ID that cannot be sent back.** An `id:` whose value holds a character outside
  printable ASCII (0x20 to 0x7E) is ignored: the last ID stays what it was. Parser tests
  for a control character and a non-ASCII character; a stream test that the reconnect
  sends the last good ID.
- [ ] **Bounded buffers.** A line longer than 1 MiB (`MAX_LINE`), or a block whose `data`
  grows past 8 MiB (`MAX_DATA`), ends that connection as lost (retried with backoff);
  the parser frees what it held. Parser tests at the limits; a stream test that such a
  body is retried.
- [ ] **Settings in range.** `EventSettings` is clamped where a stream starts: the first
  wait at least 10 ms, the longest at least the first and at most one hour; doubling and
  jitter cannot overflow. Unit tests of the clamp, and of a zero first wait not retrying
  in a tight loop.
- [ ] **`Debug`.** `EventStream` and `Subscription` implement `Debug` (a manual impl
  naming what they hold where a field is not `Debug`). A test formats each.
- [ ] **`hoard-dev events`.** A unit test of `update_line` for each `Update` kind; on
  Ctrl-C, `events` drops the stream, prints that it stopped, and exits with status 0
  (`tokio::signal::ctrl_c`, tokio added to `hoard-dev` with its `signal` feature, no new
  crate in `Cargo.lock`).
- [ ] **Docs.** core.md, Listeners: the wait's reset rule, the two retried 4xx, the ID
  rule (a departure from the HTML standard, which takes any ID without NUL), the buffer
  limits, the clamp. dependencies.md: tokio in `hoard-dev`.
- [ ] `cargo test -p hoard-core events`, `cargo test -p hoard-dev`, `cargo clippy -p
  hoard-core -p hoard-dev --all-targets` pass locally; CI passes on the slice's last
  code commit.

## Out of scope

- `Retry-After` on a 429: the usual backoff applies.
- Limits on the platform side (the HTTP trait's own timeouts): unchanged.

## Plan

1. `events/mod.rs`: the open time of each stream measured on tokio's clock; after the
   body ends or fails, `wait = first_wait` only if it had stayed open for
   `longest_wait`, else the doubling goes on. The 4xx test becomes `(400..500)` minus
   408 and 429.
2. `events/parser.rs`: `MAX_LINE` and `MAX_DATA` constants; `push` returns an error (a
   new `ParseError` or a variant the read loop maps to a lost stream) past either; the
   `id` field ignores a value with a byte outside 0x20..=0x7E.
3. `EventSettings::clamped(self) -> EventSettings`, applied in `start_with` and
   `start_inner`; the doubling with `saturating_mul` or `min` before multiplying; the
   jitter applied to an already clamped wait.
4. `Debug` for `EventStream` and `Subscription`.
5. `hoard-dev`: tokio with `signal` (and whatever `ctrl_c` needs) in
   `crates/hoard-dev/Cargo.toml`; `events` races `updates.next()` against
   `tokio::signal::ctrl_c()` inside `core.block_on`, prints `{"stopped": true}` and
   returns success; tests of `update_line` in the existing `mod tests`.
6. Docs, in the same commits as the code.

## Decisions made here

- The wait goes back to the first only after a stream stayed open for the longest wait
  (owner's choice, 2026-12-15, over the first event and over leaving it). Written into
  core.md, Listeners.
- 408 and 429 are retried; every other 4xx ends the stream (owner's choice,
  2026-12-15). Written into core.md, Listeners.
- `hoard-dev events` stops cleanly on Ctrl-C, with tokio's `signal` feature in
  `hoard-dev` (owner's choice, 2026-12-15). Written into dependencies.md.

## State

Planned 2026-12-15; awaiting the owner's approval.

## Next step

The owner approves the plan; then the implementer starts at step 1.
