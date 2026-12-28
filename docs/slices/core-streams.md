# Slice: core-streams

- Track: `backlog-core`, milestone M3
- Design areas: [core.md](../design/core.md) ("Listeners", "Platform seams", "Implementations" of the HTTP trait, the shell and `uploads()` in "Bindings"), [android-screens.md](../design/android-screens.md) (Couldn't open), [windows-screens.md](../design/windows-screens.md) ("A paired library that cannot be reached")
- Issues taken: #199, #232, #245, #293, #337
- Model: large. The hardest decisions left are in the event stream's task, where answers, choices of address, changes of network and refusals race, and in the locks around a save.

## Goal

A library's event stream comes back by itself from everything but a device the library no longer knows, never shows Connected while no address passes, and neither a slow disk nor a slow secret store holds up the core's threads.

## Acceptance checks

- [x] #199: a stream refused with a 403 or a 404 is tried again with the usual doubling waits, and is `Connected` once the server takes it. A 401 to a client with one address still ends it. (tests in `events/tests.rs`)
- [x] #199: a paired library over plain HTTP that is refused with such a 4xx has its address chosen again once and is tried there at once; refused again, it waits its backoff, with no further choice made until a stream has opened. (test in `route/tests.rs`)
- [x] #199: while the stream waits after such a refusal, an answer to another request neither changes the connection's state nor shortens the wait; `retry_now` and a change of network still end it. (test in `events/tests.rs`)
- [x] #199: the shell shows such a refusal as `Ended { Refused { status, .. } }` and then `Connected`, with no `Retrying` between, once the server takes the stream. (test in `tests/shell.rs` or `shell/mod.rs`)
- [x] #199: an upload row waiting for its item through a stream refused with a 403 stays `Processing` and becomes `Added` when the item is ready. (test in `tests/upload_queue.rs`)
- [x] #337: with a stream open and no address passing at a new choice, the stream's connection is closed and the state becomes `Retrying` with the choice's `NoAnswer`, its `held_back` included; when an address passes again it is `Connected`. A choice at which the same address passes leaves the stream alone, as now. (tests in `route/tests.rs`)
- [x] #337: a choice at which the library says it no longer knows the device makes an open stream `Unpaired`. (test in `route/tests.rs`)
- [x] #337: a change of network starts the backoff over: after several failures, a failed attempt made because the network changed is followed by the first wait. (test in `route/tests.rs` or `events/tests.rs`)
- [x] #232: the desktop's client opens a new connection for a request made more than 20 seconds after the last one, and uses the kept one before that. (test over `ScriptedServer`)
- [x] #245: the shell's waits between tries of a failed read are those of `EventSettings::clamped()`, and doubling cannot overflow. (unit test)
- [x] #293: with a core of one worker thread, other work on the core runs while a `SecretStore` call made by `pair` does not return, and while a save of a store file does not. `HoardCore::state()` answers during such a save. (tests in `libraries`)
- [ ] `cargo test -p hoard-core` for the files touched, `cargo clippy -p hoard-core --all-targets --all-features` and `cargo fmt --all --check` pass; CI passes on the pushed head.

## Out of scope

- Any change to an app's code, the bindings' types or the strings: `ShellConnection` and `ConnectionEnd` keep their shapes, and Android's Couldn't open page is shown as now.
- #386 and #387, which the owner gave to `core-tests` (2026-12-28).
- A wait other than the stream's for a request that fails while no address passes: requests go on beginning a choice each.
- Moving the app's own synchronous calls (`switch`, `keep_order` and the like) off the thread the app calls them on.

## Plan

Test first, one issue after another, a commit each.

1. **#245** (`shell/mod.rs`). `ShellModel::with_events` keeps `events.clamped()`; the session doubles with `wait.saturating_mul(2).min(longest_wait)`. Put the doubling in one small method on `EventSettings` (`fn after(&self, wait: Duration) -> Duration`) that the stream's `run` uses too.
2. **#232** (`http/mod.rs`, `reqwest_client.rs`, `local_client.rs`). Move `KEPT_IDLE` (20 s) to `http/mod.rs` as `pub(crate)` and set `pool_idle_timeout(KEPT_IDLE)` in `ReqwestHttpClient::builder`, so both constructors have it. Android's pool is 20 s already; change nothing there. The test sends real requests to a `ScriptedServer` and moves tokio's clock between them with `pause`, `advance`, `resume` (paused only while no request is out, since the clock would jump past the client's limits), and reads the connection each request came on from the server's log. If the pool turns out not to follow tokio's clock, return with that as a question.
3. **#199** (`events/mod.rs`, `shell/records.rs`, `upload_queue/wait.rs`).
   - `is_final` becomes "a 401". A helper names the other refusals: a 4xx that is not 401, 408 or 429 (`refused_otherwise(&ClientError) -> bool`, `pub(crate)`, for the shell's mapping too).
   - `run`: a 401 with a route is `Unpaired`, without one `Ended`, both as now. For a refusal otherwise, the existing doubt-once rule stays (`refused`, over plain HTTP, reset when a stream opens); then it falls through to the backoff in place of `Ended`.
   - While waiting after such a refusal an answer means nothing, since the library was known to be reachable: pass no `answers` to `set_retrying`, no `answer` to `wait_or_retry`, and have `Shared::answered` leave a `Retrying` whose error is such a refusal as it is.
   - `From<Connection> for ShellConnection`: `Retrying` with such an error is `Ended { Refused { status, detail } }`. `Connection::Ended` is then only a 401; keep its mapping total.
   - `wait.rs` needs no change of behaviour: `Retrying` already has the waiting rows read again, and the `Ended` arm is now only a revoked device. Bring its comment in line.
   - Update the doc comments of `Connection`, `ShellConnection::Ended` and `ConnectionEnd::Refused`. In `tests`, the ones that assert a 403 or 404 ends the stream (`a_4xx_ends_the_stream_and_no_further_request_is_made`, `a_stream_the_library_itself_refuses_ends`, and `after_the_bundled_stream_ended_...` if it refuses with one) change to the new rule; no other existing test should need to.
4. **#337** (`route.rs`, `events/mod.rs`).
   - `Route::ended` carries how the last choice ended: `watch::Sender<Option<Failed>>`, `Failed { epoch: u64, error: ClientError }`, `None` when an address passed. `Route::end` sends it under the state's lock, as `chosen` is sent, so the two are told in order; `current` goes on using it only as a wake.
   - `moved` becomes the wait for what takes an open stream away, answering which: another address in use (as now), or a failed choice whose epoch is later than the one the stream was opened at, with its error. It must not see an earlier failure, nor miss one that ended between the stream's opening and its subscribing: compare epochs with the value held, not only changes.
   - `run`: on the second, drop the body and take the choice's error through the same path as a failed attempt: a 401 is `Unpaired`, anything else `Retrying` with the backoff. A stream that had stayed open for `longest_wait` starts the backoff over, as for any loss. An error from a choice doubts nothing: the address is already given up.
   - `wait_or_retry` says what ended the wait (the time, `retry_now`, the network, an answer). After the network, `wait` is `first_wait` and `may_hurry` is true. So too after `Unpaired`'s wait for the network.
5. **#293** (`runtime.rs`, `libraries/mod.rs`, `kept.rs`, `secrets.rs`).
   - `runtime::blocking(work: impl FnOnce() -> R) -> R`: on a thread of a multi-thread tokio runtime it runs `work` in `tokio::task::block_in_place`, so the worker's other tasks move to another thread; anywhere else (an app's thread, `Core::paused`'s current-thread runtime) it just runs it. Chosen over `spawn_blocking` because the callers are synchronous and hold what they do together under a lock; a cancelled `pair` still cannot stop between the token and the entry.
   - Every `SecretStore` call of the core goes through it: `with_core` wraps the store it is given in a private `SecretStore` that does so.
   - `Shared::commit` and `Kept::change` do not hold the lock that readers take while they save. Each gets a second mutex, held by a writer for the whole change: take it, copy the state under the state's lock, change the copy, save, then install it under the state's lock. `note_chosen` changes the state with no save and takes the same writer's mutex, or its address is lost under a save. Order of locks: `commit_lock`, the writer's, the state's.
   - Waiting for a writer's lock, or for `commit_lock`, blocks as long as the disk does, so it is inside `blocking` too: wrap the bodies of `commit`, `Kept::change` and `note_chosen`, and the parts of `keep` and `forget` that hold `commit_lock`. `block_in_place` may be nested.
   - The test's core has one worker: a `#[cfg(test)]` constructor of `Core` beside `Core::paused`. The store's fake holds a call until the test lets it go; for the file, hold the save by a seam as small as the code allows (a `#[cfg(test)]` hook as `events::Shared::after_retrying` is). The proof that a worker is free is that `core.run(async {})` answers while the call is held.
6. **Documents**, to the present state: core.md "Listeners" (what stops the stream, what an answer does after a refusal, a choice with no address, the backoff after a change of network), "Addresses" (no address passes while connected), `ShellConnection`'s and the upload list's paragraphs, `ReqwestHttpClient` (idle connections), the two stores (off the workers, readers do not wait for a save); android-screens.md "Couldn't open" (the core goes on trying, the page leaves by itself; the retry is not said); windows-screens.md's row (the core does try again).

## Decisions made here

- 2026-12-28, #199: only a 401 ends the stream; any other 4xx is tried again with the usual waits, upload rows wait on, and the shell goes on showing `Ended { Refused }` meanwhile, so the apps' Couldn't open page stays and leaves by itself. Over showing it as Retrying, and over mending only the uploads. (core.md, "Listeners")
- 2026-12-28, #337: when no address passes at a choice, the open stream is closed at once and the state is `Retrying`. Over keeping it open and only showing Retrying. (core.md, "Listeners")
- 2026-12-28: `core-tests` also takes #386 and #387; `gnome-viewer-points` takes #384. (ROADMAP.md)

## State

Approved by the owner, 2026-12-28.

Built: every step. Reviewed once (extra-large model), 2026-12-28: no blocking defect. Scope: every file changed is the plan's, or a test of one.

Dropped from the review: the second choice made at once after a change of network has left no address. It costs one round of requests, and telling the change from a later one needs the route to number them.

## Next step

The implementer fixes what the review found; then the orchestrator checks, pushes and closes.

1. `events/mod.rs`, `run`: a stream whose opening ends after a later choice has failed is not published as `Connected`: look at the held failure first. Test in `route/tests.rs`: hold the open, fail a choice, let the open answer; no `Connected` is seen.
2. `events/mod.rs`, `run`: a stream closed because no address passed was not dropped by the server, so an answer while it waits always hurries the next attempt, to the first wait at most, also when the last wait was cut short by an answer. Test in `route/tests.rs`. Bring core.md's "Listeners" in line if it says otherwise.
3. `events/tests.rs`, `an_answer_to_another_request_changes_nothing_after_a_refusal`: wait until the attempt has reached the platform before the answer that comes "during the attempt".
4. `libraries/tests.rs`, `a_save_of_the_libraries_that_does_not_return_...`: the test must show that `note_chosen` waits: make sure that it has begun, and not finished, before the save is let go. It must fail with the writer's lock taken out of `note_chosen`.
5. `query/mod.rs`, `kept_fields` and `keep_fields`: the `fields` lock is held across `shared.active()`, which may wait for the secret store or a save. Run both through `runtime::blocking`. Look for any other lock of the core held across `active()`, `client_for` or a commit, and treat it alike.
6. A test in `libraries/tests.rs` that a `remove` which does not return, made by `forget`, holds up no other work.
7. `libraries/tests.rs`, `dir`: remove the directories the tests make.
