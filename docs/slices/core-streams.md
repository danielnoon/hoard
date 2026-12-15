# Slice: core-streams

- Track: backlog-events, milestone M2
- Design areas: [core.md](../design/core.md) (Bindings: `shell()`, `sharing()`;
  Listeners), [server.md](../design/server.md) (Events, Listening),
  [auth.md](../design/auth.md) (Pairing)
- Issues taken: #81, #98, #100
- Model: large. The hardest decisions left to the implementer are the concurrency in
  sharing: a watching task that outlives its stop, two `set_sharing` calls in flight, and
  a shared stream's lifetime across the shell's switches.

## Goal

The shell and sharing hold no event stream of their own but share the library's one
stream with its grids; the server announces a change to sharing and sharing follows it;
sharing's watching task, its overlapping changes and the server's `code_used` audience
are hardened, and the shell's races and a revoke during an open stream are tested.

## Acceptance checks

- [ ] **One stream per library (#98).** With the shell watched, sharing watched and a
  grid of the bundled library open, the bundled library has one `GET /api/events`
  connection. Test in `crates/hoard-core/tests/shell.rs` or `tests/sharing.rs`, counting
  opens through `tests/support`'s `Counting`.
- [ ] **The shell's stream follows the library.** A switch drops the shell's share of
  the old library's stream (closed when nothing else holds it) and subscribes to the
  new one; the shell's last `unwatch` drops its share. The existing shell tests of a
  switch, `retry_now` and the last listener pass, rewritten where a grid holding the
  stream changes what they can see.
- [ ] **Sharing's stream is the bundled library's shared one.** Sharing's last
  `unwatch` drops its share; the existing `tests/sharing.rs` tests pass.
- [ ] **Sharing is announced.** `PUT /api/sharing` publishes `sharing_changed`
  (carrying `device`) to every stream once the listener has opened or closed; asking
  for the state it is in publishes nothing. Test in `crates/hoard-server/tests/sharing.rs`.
  OpenAPI regenerated; `hoard-api` read-back test.
- [ ] **Sharing follows it.** On `sharing_changed`, sharing reads the switch again, as on
  a `reset`. Test in `crates/hoard-core/tests/sharing.rs`: another admin device turns
  sharing off, and a watching model's state follows.
- [ ] **A listener dropped for an error (#81).** When the last listener is dropped
  because it returned an error, sharing stops watching exactly as at the last
  `unwatch` (the task ends, the shown code is withdrawn, its stream share is dropped).
  Test with a listener that fails.
- [ ] **Two watching tasks do not overlap (#81).** A watching task does nothing once
  told to stop: after an `unwatch` and a quick `watch`, a `code_used` names the device
  once. Test with a gate holding the old task.
- [ ] **Overlapping `set_sharing` calls (#81).** The answer of the latest call is the one
  the state keeps, and `changing` stays true until that call answers. Test with two calls
  in flight, the earlier answered last.
- [ ] **No name, no announcement (#81).** A code read as used with no `used_by` calls no
  `on_device_added`. Unit test with a scripted client.
- [ ] **`code_used` is checked against who holds the stream (#81).** An event for one
  user (`code_used`, `me_changed`) is sent only after the stream reads its principal
  again, as a hidden notice is, so a device of the maker revoked before the hub is told
  does not get it. Test in `crates/hoard-server/tests/events.rs`: revoke the device in
  the database without telling the hub, publish a `code_used` for its user, and the
  stream ends without it.
- [ ] **Sharing's missing tests (#81).** An `unwatch` during the first resync after
  `Connected` leaves no code and no task; a `ServerEvent` set without `CodeUsed` reads a
  `code_used` as `Unknown` (`hoard-api`).
- [ ] **The shell's races (#100).** In `tests/shell.rs`, with requests held by the
  harness's gate: a reload's read of the top-level collections begun before a
  `make_collection` does not overwrite its result; the read again after
  `make_collection` is answered after the call returns, and the state then holds it; a
  switch away and back (A→B→A) while the `POST` is in flight puts no collection of
  another library in A's state.
- [ ] **A revoke during an open stream (#100).** A device revoked while its shell's
  stream is open ends the shell with `Ended { DeviceRevoked }`.
- [ ] **`Harness::add_item_announced` (#100).** Removed, its callers making their items
  through an upload and a commit (`add_upload`); or, if a caller cannot, kept with the
  reason in its doc comment and in the report.
- [ ] **Docs.** core.md: `shell()` and `sharing()` hold a share of the library's
  stream, not their own; Listeners lists them among the subscribers and drops "(issue
  #98)"; sharing follows `sharing_changed`. server.md: the `sharing_changed` row, who
  gets it, and that an event for one user is checked against the stream's principal.
- [ ] `cargo test -p hoard-core`, `cargo test -p hoard-server --test sharing --test
  events`, `cargo test -p hoard-api`, `cargo clippy -p hoard-core -p hoard-server
  --all-targets` pass locally; the GNOME crate builds (`cargo build -p hoard-gnome`) if
  anything it calls changed; CI passes on the slice's last code commit.

## Out of scope

- **The event stream's own hardening** (#76): the next slice, `stream-hardening`.
- **Other sharing settings announced** (a port, addresses): `sharing_changed` says only
  that it changed; the model reads the rest.
- **A change to any signature the apps call.** `HoardCore::sharing()`, `SharingModel`,
  `SharingListener` (`on_device_added(String)` included), `ShellModel` and
  `ShellListener` keep their signatures; if one must change, return the question.

## Plan

1. **Shared streams with settings, `events/shared.rs`.** Add
   `Streams::subscribe_with(core, key, client, settings: EventSettings)`, which uses
   `settings` only when it starts the stream; `subscribe` calls it with the defaults.
   Unit test: a second subscriber's settings do not restart the stream.

2. **The shell on the shared stream, `shell/mod.rs`.** `session` takes its stream from
   `inner.shared.streams.subscribe_with(&inner.core, key, client, inner.events)` in
   place of `EventStream::start_with`, keeps the `Arc` for the session's life, and
   registers `stream.retry_handle()` as now. Dropping the session future (a switch, the
   last `unwatch`) drops the share. Nothing else in the session changes.

3. **Sharing on the shared stream, `sharing/mod.rs` and `libraries/mod.rs`.**
   `SharingModel::new` also takes `Arc<Shared>` and the bundled library's key (its id
   and the local device's id, as the shell and grids build their `Key`); `watch` takes
   a share with `shared.streams.subscribe(...)` and the watching task holds the `Arc`
   and its `Subscription` in place of an owned `EventStream`.

4. **Sharing's hardening (#81), `sharing/mod.rs`.**
   - The watching task captures the `generation` it was started for; before handling
     an update, renewing or reconciling, it returns if its stop was sent or the
     generation moved on.
   - `announce` (or wherever `Listeners` drops a failed listener) stops watching as the
     last `unwatch` does when the listeners are left empty; factor that out of `unwatch`.
   - `set_sharing`: each call takes a sequence number under the data lock; its answer is
     applied only if no later call has started; `changing` is cleared only by the latest
     call's answer.
   - `resync`: a used code with `used_by: None` is claimed and renewed but announces
     nothing.
   - On `ServerEvent::SharingChanged`, `handle` resyncs as on `Reset`.

5. **The server: `sharing_changed` and the one-user audience.**
   - `hoard_api::ServerEvent::SharingChanged { device: Option<i64> }`; `Events::sharing_changed(device)`
     to every stream; `api/sharing.rs`'s `change` publishes it when the state changed
     (compare before and after), after the open or close returns, with the principal's
     device. Regenerate `openapi.json`.
   - `api/events.rs`, `next`: an event with `for_user` that matches the stream's user is
     sent only after `recheck_principal` succeeds, as a hidden notice is; a failed
     recheck ends the stream.

6. **Tests.** Server tests follow `tests/events.rs` and `tests/sharing.rs`. Core tests
   follow `tests/sharing.rs` (`Tap`, a `GatedClient` wrapper) and `tests/shell.rs`;
   `Desktop` keeps an `Arc<GatedClient>` (the `Counting`'s `gate`) so a test can hold a
   chosen request with `hold(method, path, At::…)`. No fixed waits; where nothing
   announces a state, a poll inside a deadline with the lint's `allow` and a reason.

7. **Docs, in the same commits as the code**, as the acceptance checks say.

## Decisions made here

- The server announces a change to sharing, and sharing follows it (owner's choice,
  2026-12-15, taking in the realtime audit's point I). `sharing_changed` goes to every
  stream: it says only that the switch changed, which any client could ask. Written into
  server.md, Events.
- The roadmap's `core-streams` is split (owner's choice, 2026-12-15): this slice keeps
  #81, #98 and #100 with the sharing notice; `stream-hardening` takes #76.
- A used code with no name announces nothing: the server sets the name with the use, so
  it does not happen; the core does not invent a name. (Orchestrator's reading, within
  #81's own text.)

## State

Approved by the owner, 2026-12-15.

All seven steps built; every acceptance check's test passes locally (`cargo test -p
hoard-core`, `cargo test -p hoard-server --test sharing --test events`, `cargo test -p
hoard-api`, `cargo clippy -p hoard-core -p hoard-server -p hoard-api --all-targets`).
The GNOME crate is not built: nothing it calls changed. Docs: core.md (shell, sharing,
Listeners), server.md (Events, Listening), auth.md (Pairing). Departures, for the
report: the grid's tests keep `Harness::add_item_announced` (reason in its doc
comment); `RequestGate::release` is documented as releasing the earliest held, which
the races test relies on.

finish-slice (orchestrator, 2026-12-15): step 1, every acceptance check has its named
test (CI's run is the evidence that they pass); step 3, every changed file is in the
plan but `http/testing/gate.rs`, a doc line the races test relies on, accepted; the
departure on `add_item_announced` accepted (a grid's tests need another device's
notice). Pushed 12641ef; CI running on it. Review on the extra-large model returned; its
findings are the next step. Dropped: the `hoard-api` test of an older set is a stand-in
by nature (the crate's own fallback is tested by the newer-type test), and an event both
hidden and for one user reading the principal twice is harmless and has no instance.

Review findings fixed by the implementer, 2026-12-15 (commits 24eb398 to e1dd125), each
code fix with its test seen failing first except where noted:

1. `Sharing::change` (network.rs) opens or closes in a task of its own and calls the
   publish under the control lock when the state changed; `api/sharing.rs` uses it.
   Tests: network.rs `a_change_is_told_once_and_asking_for_the_state_it_is_in_tells_nothing`,
   `a_change_whose_caller_is_dropped_is_still_made_and_told`, `a_refused_open_tells_nothing`;
   tests/sharing.rs `changes_of_the_switch_at_once_are_each_announced_once` (a race test:
   it passed before the fix too, as such a test may).
2. `resync` applies the switch only while its generation is current. Unit test
   `a_watching_task_told_to_stop_does_nothing_more_though_its_read_was_out` (awaits the
   task's end); the integration test asserts the unwatched state is untouched.
3. `Streams::subscribe_with` skips a live stream whose connection has ended; the
   watching task drops its share when its updates end. Tests: shared.rs
   `a_stream_that_ended_is_not_handed_out_again`, sharing unit test
   `a_watching_task_lets_go_of_a_stream_that_ended`, shell
   `after_the_bundled_stream_ended_a_shell_watched_again_makes_a_fresh_attempt` (passes
   with either fix alone; each unit test fails without its own).
4. An `Unanswered` guard in `set_sharing` ends `changing` when the latest call is
   dropped unanswered. Test `a_latest_change_dropped_in_flight_does_not_leave_it_changing`.
5. Departure: the end of the old task cannot be seen end to end while the new task holds
   the same stream, so an absence there has no sentinel. The check moved to the unit
   test of item 2, and the integration test was renamed to what it checks,
   `a_device_is_named_once_across_an_unwatch_and_a_quick_watch`.
6. The read-race test has another client make a second collection while the make is
   held, and waits for the shell to hold both from the read again.
7. core.md `sharing()`: a dropped call ends `changing`; an unwatched model's switch is
   read again at the next `watch`. core.md's shared-stream text: an ended stream is not
   handed out again. server.md: `Sharing::change`.
8. Tests: shell `sharing_leaving_while_the_shell_watches_leaves_the_stream_open` (unwatch
   and a failing listener), `the_shell_switching_away_leaves_sharings_stream_open`;
   sharing `a_last_listener_failing_at_a_new_device_stops_the_watching`. They pass on
   the code as it was: they cover behaviour already there.

Local runs, one at a time: `cargo test -p hoard-core` (all pass: lib 198, shell 23,
sharing 24, …), `cargo test -p hoard-server --test sharing --test events` (12, 22),
`cargo test -p hoard-server --lib network::` (16), `cargo test -p hoard-api` (28),
`cargo clippy -p hoard-core -p hoard-server -p hoard-api --all-targets` (clean). Not
pushed.

CI on c57d544 (run 49662466034) failed in one test, `events::tests::try_next_ends_with_an_ended_stream_and_with_a_closed_one`
(from `change-notices`): it assumed `Connecting` was always read before `Connected`,
which a stream connected before the subscription breaks. Fixed in the test by the
orchestrator, as a small detour in the way (it reads `Connecting` then `Connected`, or
`Connected` alone); passed five runs locally.

CI on e3b0ee3 (run 49664105126) failed in `events::shared::tests::a_stream_that_ended_is_not_handed_out_again`:
on `Core::new()`'s threads the fresh stream can try and end before the test reads its
first update. The orchestrator fixed it in the test (it reads the fresh stream's
updates until its own `Ended`), and replaced the earlier tolerant fix: the three
`try_next` tests now take both subscriptions before the platform's gate opens
(`started_twice`), so the order they assert is fixed. Thirty local runs passed.

## Next step

The orchestrator pushes and reads CI on the head commit, then closes the slice.
