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

- Review fixes (2026-12-15):
  1. The stop test no longer uses a real `ReqwestHttpClient`: it runs on
     `http-testing`'s `MemoryHttpClient`, which refuses the connection whatever listens
     on port 80. Test `events_stops_cleanly_when_the_stop_comes_and_prints_one_compact_line`.
  2. `events(core, client, stop, out)` takes the stop future and the line printer; the
     command passes `ctrl_c()` and `println!`. The same test covers the stop path.
  3. The stop prints one compact line, `{"stopped":true}`, through `out`, and `events`
     returns `Value::Null` so `print_output` prints nothing more. Same test (no newline
     in any line). Re-checked by hand with a real SIGINT: exit 0.
  5. `SseParser` records the error and every later `push` returns it; documented on
     `push`. Test `a_parser_that_gave_up_gives_the_same_error_for_ever`.
  6. core.md, Listeners: one sentence on an event too large for the limits.
- Local after the fixes: `cargo test -p hoard-dev` (19), `cargo test -p hoard-core --lib
  events::parser` (21), clippy clean.

- Orchestrator, 2026-12-15 (finish-slice): steps 1, 3, 4 and 5 done. Every named
  test exists and passes locally (`cargo test -p hoard-core --lib events::` 54,
  `cargo test -p hoard-dev` 19); the only new sleep is the scripted body's on the
  paused clock, with its allow. core.md's stop line now matches the output
  (`{"stopped":true}`). Review fixes not reviewed again. CI run 49674345603 on
  b80077b was in progress when the session stopped at its usage limit.

## Next step

The orchestrator reads CI on the head (run 49674345603 on b80077b, or a newer one);
when every job passes, it closes the slice: tick `stream-hardening` in the roadmap,
delete this file, and commit `Close slice stream-hardening` with a body built from
this file (goal, what changed, the owner's three decisions, the tests per check, the
review: no core defect, six findings fixed, #245 filed; not verified: the fixes not
re-reviewed, a real Ctrl-C only by hand) and `Closes #76`. Then the track's PR: merge
`origin/main`, write the description, mark #231 ready, wait for green CI.
