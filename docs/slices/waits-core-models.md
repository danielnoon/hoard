# Slice: waits-core-models

- Track: backlog-flaky, milestone M2
- Design areas: [tooling.md, "Tests and time"](../design/tooling.md#tests-and-time),
  [core.md](../design/core.md) (the upload queue's test hooks, the sharing model, the
  contract suite's `http::testing` module)
- Issues taken: #189
- Model: medium. The hardest decision left to the implementer is each absence check's
  sentinel: an action whose effect provably comes after anything the test rules out.
  The plan names each one and the order it relies on; the implementer confirms that
  order in the model's code and writes it in a comment.

## Goal

No test of the sharing, upload queue, grid, viewer, shell and libraries view-models
waits a fixed time: each waits for the state or event it checks, through a request gate
shared by the core's test clients, and sharing's tests no longer depend on a free port
staying free.

## Acceptance checks

- [ ] `crates/hoard-core/src/http/testing/gate.rs` has `RequestGate` and `GatedClient`
  as in Plan step 1, with unit tests of their own (held until released, `reached` that
  does not miss a request that arrived first, `open` letting every request through).
- [ ] `grep -nE 'sleep\(|timeout\(' crates/hoard-core/tests/{sharing,upload_queue,grid,viewer,shell,libraries}.rs`
  shows only (a) a poll's sleep inside a deadline loop, (b) a `timeout` with `SOON` or
  longer that only bounds a hang, and (c) the 3 ms sleeps that keep two items' creation
  milliseconds apart (`grid.rs` and `viewer.rs`, left for `waits-server`). The
  implementer's report lists each remaining line with its class.
- [ ] `grep -rn 'set_add_delay\|walk_delay' crates docs` finds nothing.
- [ ] `grep -n 'SystemTime\|delay' crates/hoard-core/tests/sharing.rs` finds no
  `Tap.delay` and no expiry computed from the wall clock as now-plus-a-duration; a code
  meant to run out is written with an `expires_at` in the past.
- [ ] `grep -n 'free_port' crates/hoard-core/tests/sharing.rs` finds nothing (#189): the
  sharing listener binds port 0 and the test reads the port it got; the tests of a port
  in use still bind and hold their own listener.
- [ ] Every absence check names its sentinel in a comment that says why the sentinel's
  effect comes after the effect ruled out.
- [ ] `cargo test -p hoard-core --test sharing --test upload_queue --test grid --test viewer --test shell --test libraries`
  passes, and `cargo test -p hoard-core --lib http::testing` passes.
- [ ] Each rewritten test file, built once, passes 20 runs in a row pinned to two cores
  (`taskset -c 0,1`, one file at a time, stop at the first failure), with `TMPDIR` on a
  short directory under `/var/tmp` that is deleted afterwards.
- [ ] If `hoard-server` changed for #189: `cargo test -p hoard-server --lib network`
  passes.
- [ ] `cargo clippy -p hoard-core --all-targets --features reqwest,http-testing` is
  clean, and `cargo fmt --all` leaves nothing.
- [ ] `docs/design/core.md` no longer lists `set_add_delay`, and names `RequestGate` and
  `GatedClient` where it describes `http::testing`.

## Out of scope

- The 3 ms sleeps that keep two items' ids or creation times apart (`grid.rs` ~192,
  ~446, ~834; `viewer.rs` ~151, ~153): `waits-server`, with the server's id source.
- Polls (look, sleep ~10 ms, look again, inside a deadline): they stay, and get their
  `#[allow]` when the lint lands in `waits-server`.
- The events tests, `runtime.rs`, `http/mod.rs` and the contract suite's cases:
  `waits-core-runtime`.
- The shell races of #100 and the hardening of #81: they will use the gate, later, in
  `core-streams` and a backlog track.
- An injected clock in `SharingModel`: not needed (Decisions made here).

## Plan

Line numbers are from the files at the `Plan slice` commit.

1. **The shared gate**, `crates/hoard-core/src/http/testing/gate.rs`, exported from
   `http::testing` (feature `http-testing`, not through the bindings: no `uniffi`
   attributes).
   - `pub struct RequestGate`: holds each request that reaches it until the test lets it
     go. `pub fn new() -> Arc<RequestGate>`; `pub async fn pass(&self)` (called by a
     client: counts the arrival, then waits for a permit or for the gate to be open);
     `pub async fn reached(&self, n: usize)` (waits until `n` requests in all have
     arrived; it panics with a message after 10 s, so a test needs no timeout around
     it); `pub fn release(&self)` (lets one held or next request through);
     `pub fn open(&self)` (lets every request through, now and from then on);
     `pub async fn passed(&self, n: usize)` (waits until `n` have gone through `pass`,
     same 10 s panic). Build it on `tokio::sync` (a `Semaphore` for permits, a
     `watch` for the counts), which the feature already enables.
   - `pub enum At { Send, Answer }`: before the request is sent, or after its answer
     has come back and before the caller gets it.
   - `pub struct GatedClient`: an `HttpClient` that passes everything to an inner one,
     holding the requests that match a rule at their gate, and logs each request as
     `"METHOD path"`. `pub fn new(inner: Arc<dyn HttpClient>) -> Arc<GatedClient>`;
     `pub fn hold(&self, method: HttpMethod, path_ends_with: &str, at: At) -> Arc<RequestGate>`
     (every matching request from then on passes that gate; for a later one, the test
     `release`s the earlier ones); `pub fn hold_opens(&self) -> Arc<RequestGate>` (for
     `open`, before it is made); `pub fn log(&self) -> Vec<String>`. `path` is the URL
     without scheme, host and query.
   - Unit tests in the same file, on `MemoryHttpClient` and a `ScriptedServer`, as the
     contract suite's `memory.rs` tests do.
2. **sharing.rs.** The `Tap` keeps its fault switches (`fail_first`, `fail_change`), its
   open counter and its `expires_at` rewrite; its three ad-hoc gates and `delay` become
   holds of a `GatedClient` it wraps (or the `Tap` wraps a `GatedClient`; either, as
   long as the local `Gate` type is gone).
   - Expiry: `Taps::expiry` becomes "write this `expires_at`" for the first code made
     (one in the past, e.g. `1`), so it runs out at once. The `Tap` records every link
     it hands back, in order; a test compares a `Ready` link against that record, since
     the first code may be replaced before the listener sees it.
   - `a_device_using_the_code_…` (~480-488): wait with `SOON`, drop the elapsed-time
     assert: a real code lives minutes, so a new one within `SOON` comes from the use.
   - `a_code_that_runs_out_is_replaced`, `a_code_from_new_code_after_a_failure_is_renewed_at_expiry`:
     the first code expired, wait for a `Ready` with another link.
   - `leaving_while_a_code_is_being_made_leaves_no_code` (~663-678): hold the first
     `POST …/api/me/codes` at `Send`; `reached(1)`, `unwatch`, `release`. Sentinel: the
     made code is withdrawn after `make_code` sees nobody watches, so wait (hold
     `DELETE …/api/me/codes/` at `Answer`, `open` it, `passed(1)`) for its withdrawal,
     then assert `code == None`; `open == 0` stays a poll.
   - `leaving_while_a_code_is_renewed_leaves_no_code` (~681-702): first code expired;
     hold the second `POST` (release the first at once); `reached(2)` shows the renewal
     began; then as above, and `readable(first)` still.
   - `a_use_of_the_code_being_replaced_is_still_named` (~731-775): first code expired,
     renewal held at `reached(2)`; the phone pairs with the first link; `release`.
     Sentinel for "named once": a second phone pairs with the new code; wait for
     `added: Phone2`, then assert exactly one `added: Phone` before it (events are
     handled one at a time, in order).
   - `the_last_listener_leaving_…` (~586): the first `unwatch` returns while listeners
     remain. Sentinel: `new_code()` answered (it runs on the same `turn` as a withdraw),
     then assert the log holds no `DELETE …/api/me/codes/` and `readable(link)`.
     Confirm in `sharing/mod.rs` that an `unwatch` with listeners left starts nothing
     asynchronous; if it does, choose a sentinel that orders after it, and say which.
   - #189: delete `free_port()`. Callers use `Harness::local_only(0)`; the harness's
     fixed address takes the port the listener got when it opens (in
     `crates/hoard-core/tests/support/mod.rs` `launch` and, if needed, `Sharing::fix_addresses`
     in `crates/hoard-server/src/network.rs`, which already binds any free port for
     port 0 and remembers it). The port-in-use tests keep their held listener.
3. **upload_queue.rs.** `Shared`'s `hold` and `hold_create` `AtomicBool`s, polled every
   5 ms, become `RequestGate`s from a `GatedClient` (PATCHes of uploads; the
   `POST …/api/uploads`). A `desk.until("… held", …)` that waits for a held request
   becomes `reached(n)`.
   - `wait_for_batches` (~652-660): drop the 100 ms sleep. Its callers that rule out a
     second batch use the sentinel `forget_finished()` then the state with no rows:
     `announce` (`upload_queue/mod.rs` ~340-353) calls `on_change` and then
     `on_batch_finished` per wake, in order, so a second batch would arrive before that
     state.
   - `an_add_being_read_is_busy_and_joins_the_batch` (~873-900): no `set_add_delay`;
     hold `a.bin`'s first upload request, so the batch cannot end while `pics/` is
     added; assert busy, add `pics/`, `release`/`open`, wait for three rows done; the
     sentinel above for "one batch".
   - Delete `set_add_delay`, `walk_delay` and `Inner::delay` from
     `src/upload_queue/mod.rs`, and the line in `core.md` (~541).
4. **grid.rs and viewer.rs.** `wait_for_stream` (grid ~643-653, viewer ~89-99): drop
   the 200 ms settle. The server subscribes the stream before it answers the head
   (`hoard-server/src/api/events.rs` ~55) and `Counting` counts an open only after the
   head, so `open >= 1` means subscribed; say so in its comment.
   - grid ~794 (`two_grids_…_share_one_event_stream`): `Counting` gets an ordered log of
     opens and releases; the test pushes a marker before `drop(two)`; after `open == 0`
     assert the order is open, marker, release.
   - grid ~815 (`a_grid_dropped_with_a_read_out_…`): hold the answer of the grid's first
     read at `Answer`; `drop(grid)`, `release`, `passed(1)`. Sentinel: a request the
     test sends itself through the same client after `passed(1)`, then assert no
     `…/items` request between the held one and the sentinel in the log. Confirm in
     `grid/mod.rs` that `run` checks `stopped` before its next request without an await
     between (if not, find an order that holds and say which).
   - grid ~1407: drop (the `loaded()` state already means the page came back). grid
     ~1420: sentinel, a request the test sends itself after `Empty`; assert exactly one
     request between `before` and it.
5. **shell.rs** ~551, ~578, ~627 (300 ms, then "still ended" or "one stream open").
   Each gets a sentinel that orders after the `unwatch`/`watch` it follows: for ~551 and
   ~578 a `core.switch` to another library and the shell's state naming it (the follower
   reads the switch and its toggles in one loop, `shell/mod.rs` ~413-419), then back;
   for ~627 `harness.add_item_announced()` and the remaining listener's `inbox_count`
   rising, with `Counting` asserting one open in all. Confirm each order in the code
   and write it in a comment.
6. **libraries.rs.** ~61: the 2 ms `thread::sleep` in the listener becomes a hold on a
   `std::sync::Barrier` or channel released once the changing threads have all
   finished, so overlapping calls are caught without a time. ~553: a second, live
   `Recorder` watched after the failing one is the sentinel; after the rename, wait for
   it to see the change, then assert the failed one's count is unchanged
   (`listener.rs` ~114-139 notifies in registration order).
7. **Docs.** `core.md`: drop `set_add_delay`; describe `RequestGate` and `GatedClient`
   beside `MemoryHttpClient` in the `http::testing` paragraph. `tooling.md`'s table:
   the row "To force an order" names `http::testing::RequestGate` as the core's gate.
8. **Proof.** The 20-run pinned loop of each rewritten file (acceptance checks), run
   one file at a time, nothing else building.

## Decisions made here

Owner, 2026-12-11, through the question tool:

- Expiry: the `Tap` writes an `expires_at` in the past for a code a test wants to run
  out, and a gate on the renewal decides when it goes on. No clock is injected into
  `SharingModel`. The roadmap line is reworded to say so.
- `set_add_delay` goes with nothing in production in its place; its test holds the
  first upload with the gate.
- #189 is taken into this slice.

## State

Approved by the owner, 2026-12-11. Implementation complete (5ddbb37..bbcaca0). Orchestrator's
check: acceptance greps hold; the six test files and `http::testing` pass locally; docs
compared (server.md names `fix_loopback`, 25863d1); CI on bbcaca0 running. Independent
review (large model) done; its findings are the next step. `Sharing::fix_loopback` is
accepted as the plan's "if needed" change to `Sharing`.

## Next step

Review fixes, to the implementer (each one not reviewed again):

1. `tests/shell.rs` ~633: `two.last().unwrap().inbox_count.unwrap()` can see `None`:
   `session` tells `Connected` before `reload` reads the inbox. Wait with
   `|s| connected(s) && s.inbox_count.is_some()`.
2. `tests/sharing.rs` `a_use_of_the_code_being_replaced_is_still_named`: nothing waits
   for the event stream before `phone.pair(link(0))`; if the stream connects after, the
   `CodeUsed` is never seen (resync looks only at the shown code). Wait for
   `desktop.open_streams(1)` (or equivalent) before pairing.
3. `tests/grid.rs` ~811 `two_grids_…_share_one_event_stream_closed_with_the_last`: the
   marker does not rule out a close caused by `drop(one)`, since the stream's share is
   dropped later on the core's runtime. After `drop(one)`, `harness.add_item_announced()`
   and wait for `two` to react; assert `events == ["open"]`; then the marker and
   `drop(two)`.
4. `tests/upload_queue.rs` `no_more_batches`: a duplicate pushed by the `forget_finished`
   change is told after the empty-rows state in the same wake, so it can be missed. After
   the empty state, make one more change in a later wake and wait for its state (e.g.
   hold the upload creates, add a file, wait for the one-row state), then assert the
   count, then let it go. Fix its doc comment. Use it also in
   `a_batch_of_cancelled_rows_still_ends_once` (~809), which checks no second batch today.
5. `tests/shell.rs` ~553 and ~584 (revoked end; no token kept): they have no sentinel, so
   a follower that restarted the state on a toggle would go unseen. Find an action that
   wakes the follower without changing its library (e.g. a change on the active-library
   watch for the same library, or another toggle whose effect is observable) and wait
   for its effect before asserting `Ended`. If the code offers no observable one, leave
   the assert as is, say so in the test's comment, and say so in your report (it
   becomes an issue).
6. `tests/grid.rs` ~836 and ~1459: a request of the test's own is not ordered after a
   request the grid's task might still send. Find an order that holds (e.g. a sentinel
   that goes through the grid's own task), or reword the comments to say what is and is
   not guaranteed.
7. `gate.rs`: (a) `reached`/`passed`'s 10 s limit uses tokio's timer, which a paused
   clock auto-advances: say in the doc comment and in `core.md` that the gate is not for
   `start_paused` tests (or measure the limit with a clock that is not paused). (b) Say
   in `release()`'s doc that with several held it lets one go, not necessarily the
   earliest.

Then run the changed test files, the 20-run pinned loop for each file changed in this
round, clippy and fmt, and report.
