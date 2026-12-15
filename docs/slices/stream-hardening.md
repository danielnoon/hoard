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

- [x] **Flapping.** The wait goes back to `first_wait` only once a stream has stayed
  open for `longest_wait`; a stream that opens and ends sooner leaves the wait doubling
  (owner's choice, 2026-12-15). Tests: a server that answers 200 and ends at once is
  retried at 1×, 2×, 4×… the first wait; a stream that stayed open past the longest wait
  and then ends is retried at the first wait.
- [x] **408 and 429.** A 408 or 429 answer is retried with the usual backoff; any other
  4xx still ends the stream (owner's choice, 2026-12-15). Tests for 408, 429 and a 401
  that still ends it.
- [x] **An ID that cannot be sent back.** An `id:` whose value holds a character outside
  printable ASCII (0x20 to 0x7E) is ignored: the last ID stays what it was. Parser tests
  for a control character and a non-ASCII character; a stream test that the reconnect
  sends the last good ID.
- [x] **Bounded buffers.** A line longer than 1 MiB (`MAX_LINE`), or a block whose `data`
  grows past 8 MiB (`MAX_DATA`), ends that connection as lost (retried with backoff);
  the parser frees what it held. Parser tests at the limits; a stream test that such a
  body is retried.
- [x] **Settings in range.** `EventSettings` is clamped where a stream starts: the first
  wait at least 10 ms, the longest at least the first and at most one hour; doubling and
  jitter cannot overflow. Unit tests of the clamp, and of a zero first wait not retrying
  in a tight loop.
- [x] **`Debug`.** `EventStream` and `Subscription` implement `Debug` (a manual impl
  naming what they hold where a field is not `Debug`). A test formats each.
- [x] **`hoard-dev events`.** A unit test of `update_line` for each `Update` kind; on
  Ctrl-C, `events` drops the stream, prints that it stopped, and exits with status 0
  (`tokio::signal::ctrl_c`, tokio added to `hoard-dev` with its `signal` feature, no new
  crate in `Cargo.lock`).
- [x] **Docs.** core.md, Listeners: the wait's reset rule, the two retried 4xx, the ID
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

Planned 2026-12-15; approved by the owner 2026-12-15. Built 2026-12-15 on the track's
branch, one commit per step.

- Flapping: `events/mod.rs` `run` measures each stream's open time on tokio's clock and
  resets the wait only past `longest_wait`. Tests (`events/tests.rs`):
  `a_server_that_answers_and_ends_at_once_is_backed_off_from`,
  `the_wait_starts_over_once_a_stream_stayed_open_for_the_longest_wait` (a scripted
  `Read::After` holds a body open on the paused clock), and
  `the_waits_double_to_a_cap_with_jitter` (the old test, which relied on the reset).
- 408 and 429: `is_final`. Test
  `a_408_and_a_429_are_retried_with_backoff_and_a_401_ends_the_stream`; the existing
  `a_4xx_ends_the_stream_and_no_further_request_is_made` covers 401, 403, 404.
- ID: parser test `an_id_with_a_byte_outside_printable_ascii_is_ignored`; stream test
  `a_stream_that_gives_a_bad_id_resumes_from_the_last_good_one`.
- Buffers: `ParseError`, `MAX_LINE`, `MAX_DATA`; parser tests
  `a_line_of_the_longest_length_is_read_and_a_longer_one_is_an_error`,
  `a_line_too_long_is_an_error_across_chunks`,
  `data_of_the_most_is_read_and_more_is_an_error`; stream test
  `a_body_past_a_buffer_limit_is_lost_and_retried_from_the_last_id`. `push` drops the
  events of the chunk that overran; the reconnect resumes from the last ID kept.
- Clamp: `EventSettings::clamped` (crate-private), applied in `start_inner`, doubling
  with `saturating_mul`. Tests `settings_are_clamped_into_range`,
  `a_zero_first_wait_does_not_retry_in_a_tight_loop`,
  `settings_of_the_greatest_durations_do_not_overflow`.
- Debug: test `an_event_stream_and_a_subscription_can_be_printed`.
- `hoard-dev`: tokio (`macros`, `signal`; `sync` as a dev-dependency) added; `follow`
  races `Subscription::next` against a stop future; `events` passes Ctrl-C. Tests
  `an_update_prints_as_one_json_line_of_each_kind` and
  `following_stops_when_the_stop_comes_and_prints_what_came_before` (the stop is a
  oneshot; Ctrl-C itself is not sent in a test). Checked by hand: the built binary,
  with `--socket` at a missing path, printed its lines, and on SIGINT printed
  `{"stopped": true}` and exited 0.
- Local runs, all passing: `cargo test -p hoard-core --lib events::` (53),
  `cargo test -p hoard-dev` (19), `cargo clippy -p hoard-core -p hoard-dev
  --all-targets` (no warnings), `cargo fmt --all`. `git diff Cargo.lock` adds one
  `"tokio",` line to hoard-dev's dependencies and no `[[package]]`.
- Orchestrator (finish-slice): every changed file is named by the plan; the design
  files match, except dependencies.md, which named only tokio's `signal` (the
  orchestrator added `macros` and the tests' `sync`). CI run 49673257329 on 5347b5c
  started.
- Independent review (large model, 2026-12-15): no defect in the core logic. Findings
  1, 2, 3, 5 and 6 below are fixed in this slice; 4 was the dependencies.md wording
  (fixed); 7, the shell's read-retry loop not clamping its settings, is in
  `shell/mod.rs`, outside this slice's files: issue #245.

## Next step

The implementer fixes these review findings, then the orchestrator pushes and reads CI:

1. `crates/hoard-dev/src/main.rs`, test
   `following_stops_when_the_stop_comes_and_prints_what_came_before`: it uses a real
   `ReqwestHttpClient` against `http://localhost`, so it depends on nothing listening
   on port 80 (a 4xx there fails it; a 200 event stream there hangs it). Make it use the
   `http-testing` fakes already in hoard-dev's dev-dependencies (a scripted or refusing
   client), so it is deterministic and cannot hang.
2. No test covers what `events()` does with a stop: `Followed::Stopped` becomes the
   `{"stopped": true}` result and the stream is dropped. Factor `events` so the stop
   future is a parameter (Ctrl-C passed in by the command, a oneshot in the test) and
   test that path, including the line printed. A real SIGINT stays checked by hand.
3. The stop result goes through `print_output`'s `to_string_pretty`, so it prints over
   three lines while every update is one compact JSON line, and the slice says it
   prints `{"stopped": true}`. Print it as one compact line, like the updates, and
   test that.
4. (Done by the orchestrator.)
5. `crates/hoard-core/src/events/parser.rs`, `give_up`: it clears the buffers but
   leaves `last_id`, `started` and `after_cr` as they were. Make the state after an
   error consistent: document on `push` that a parser is finished after `Err` and make
   a later `push` return the error again (or reset fully), with a unit test.
6. core.md, Listeners: say that an event too large for the limits keeps the stream
   `Retrying` (each reconnect gets it again) until the server's buffer has moved past
   it and it sends `reset`; one sentence, after the buffer limits.

