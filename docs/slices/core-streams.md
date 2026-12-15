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

## Next step

The implementer fixes the review's findings below (review on the extra-large model,
2026-12-15), each code fix with a test written first, runs the tests of what changed,
and reports. Line numbers are as of 12641ef.

1. **Defect: overlapping `PUT /api/sharing` calls mis-announce, and a dropped request
   announces nothing** (`hoard-server/src/api/sharing.rs` near 49-57). `before` is read
   outside the listener's control lock, so of `PUT on` and `PUT off` racing from closed,
   the close can go unannounced; and the notice is published from inside the handler,
   so a request dropped mid-close announces nothing. Decide "changed" under the control
   lock (`Sharing::open` and `close` report whether they changed the state), and run the
   change and its publish in a task of its own, as `write_and_publish` does. Server
   tests: two concurrent `PUT`s from closed (on and off) announce each real change once;
   two concurrent `PUT on` announce once.
2. **Defect: a stopped watching task still writes the view** (`sharing/mod.rs` near
   280-300). `resync`'s switch loop applies `on`, `addresses` and `failure` without the
   `current(generation)` check, against core.md ("does nothing more, even while a
   request of its own is still out"). Check before applying; extend
   `an_unwatch_during_the_first_read_after_the_connection_leaves_no_code_and_no_task` to
   assert the unwatched model's state and `version` are untouched by the late answer.
3. **Defect: sharing pins an ended stream, and `Streams` hands it out again**
   (`sharing/mod.rs` near 359 and 409; `events/shared.rs` near 44). Sharing drops its
   share when its updates end; `Streams::subscribe` starts a new stream in place of a
   live one whose connection has `Ended`. Tests: after the bundled stream ends, a shell
   re-watched gets a fresh attempt; a unit test in `shared.rs`.
4. **Defect: a dropped latest `set_sharing` leaves `changing` stuck** (`Core::run`
   aborts a dropped call's task). A guard held by the call clears `changing` if it is
   dropped while it is still the latest. Test with the latest call's future dropped
   mid-request.
5. **Test that passes without its behaviour:**
   `a_watching_task_told_to_stop_does_nothing_more` (`tests/sharing.rs` near 833-887).
   Release only the old task's held read, keep the new task's held, and assert that no
   `POST /api/me/codes` appears in the gate's log until the new one is released.
6. **Test that does not check its clause:**
   `a_read_of_the_collections_begun_before_a_make_does_not_overwrite_it`
   (`tests/shell.rs`, final assertion). Make the read again's answer differ from the
   state before it (for example, another client makes a second collection before the
   read is released) and wait for the shell's state to hold it.
7. **core.md, `sharing()`:** an unwatched model has no stream to correct its switch
   after overlapping calls; the next `watch` reads it again. One sentence.
8. **Missing tests:** sharing's last `unwatch`, and a listener dropped for an error,
   while the shell or a grid still holds the bundled stream: the stream stays open (one
   `open`, no `release`); the shell switching away from the bundled library while
   sharing is watched leaves sharing's stream open; `on_device_added` returning an error
   as the last listener stops watching.
