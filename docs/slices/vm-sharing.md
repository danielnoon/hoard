# Slice: vm-sharing

- Track: core-client, milestone M1
- Design areas: [interaction.md](../design/interaction.md#libraries-and-pairing)
  (Sharing), [gnome-screens.md](../design/gnome-screens.md#share-with-other-devices),
  [server.md](../design/server.md#events), [auth.md](../design/auth.md#pairing),
  [core.md](../design/core.md) (Bindings, Listeners)
- Model: medium. The hardest decision left to the implementer is the event's audience
  in the server's hub (who may hear which device was added), which this plan fixes
  and the review checks; the view-model follows `vm-libraries`.

## Goal

The server tells the user who made a pairing code, on their event streams, when a
device uses it; and the core's sharing view-model, for the bundled library, turns the
network listener on and off with the reason it could not, keeps an add-a-device code
ready, renews it when it runs out or is used, and says which device used it.

## Acceptance checks

- [x] `cargo xtask check` passes, the Android step included (the new exports compile
  into the Kotlin bindings).
- [x] Server (`crates/hoard-server/tests/`): after `POST /api/codes/use`, every event
  stream of the user who made the code receives `code_used` with the code's id and the
  new device's name; a stream of another user, an admin included, does not; a stream
  resumed with `Last-Event-ID` from before the use gets it if and only if it is the
  maker's; a use that is refused publishes nothing.
- [x] `openapi.json` and `hoard-api` carry `ServerEvent::CodeUsed`; an older core reads
  it as `Unknown` (the existing serde fallback, a unit test).
- [x] Core, against a real `hoard-server` over its local socket (the bundled library),
  `tests/sharing.rs`:
  - watching gives the listener's state off; `set_sharing(true)` gives on with the
    addresses (fixed to `http://127.0.0.1:<port>` as the server tests do) and then a
    code ready (link, expiry); `set_sharing(false)` gives off and no code;
  - a device pairing with the code's link over TCP brings `on_device_added` with its
    name and then a new, different code, within a second of the use;
  - a code whose time passes is replaced by a new one (scripted with a short expiry:
    `MemoryHttpClient`, or the server's code backdated as its tests do);
  - with the port taken by another socket, `set_sharing(true)` gives off with the
    failure `PortInUse`; a later success clears the failure;
  - `new_code()` withdraws the shown code (it then reads `not_found` when looked at)
    and shows a new one;
  - when the last listener stops watching, the shown code is withdrawn and the event
    stream stopped.
- [x] `HoardCore::sharing()` without a bundled library is `SharingError::NotBundled`.

## Out of scope

- Inviting another person, the list of devices, revoking one: M3.
- A notice of a code running out: the core uses the code's `expires_at` (owner,
  2026-12-09).
- Sharing a library other than the bundled one, and sharing from Android.
- A Kotlin test of the sharing view-model: nothing on Android shares in M2; the exports
  compile into the bindings.
- The app's copy for each failure: the strings catalog, with the GNOME slice.

## Plan

Patterns: `hoard_server::events` (`ItemsChange` and `hidden` for an event only some
streams may see), `AppState::write_and_publish` (publish once the write commits),
`crates/hoard-server/tests/events.rs` for stream tests; `hoard_core::libraries` and
`hoard_core::listener` for the view-model, its records and its notifier; 
`hoard_core::events::EventStream` for the stream.

1. **Server: `code_used`.**
   - `hoard-api`: `ServerEvent::CodeUsed { code: i64, used_by: String }` (the code's
     id, the new device's name), tagged `code_used`. `openapi.json` regenerated
     (`cargo xtask openapi`).
   - `hoard_server::events`: a published event carries its audience. Today `hidden`;
     add `for_user: Option<i64>`, the only user whose streams may get it, kept in the
     ring with the event so a resumed stream is filtered the same way. A stream sends
     such an event only when its principal's user is `for_user`. `Events::code_used(
     maker: i64, code: i64, used_by: String)`.
   - `api::codes::use_code` writes with `state.write_and_publish`, its write returning
     the maker's id, the code's id and the device's name, and publishes `code_used`
     after the commit. A refused use publishes nothing.
   - Tests as the acceptance check lists, beside the existing event-stream tests.
   - server.md "Events": the table gains `code_used` and "Who gets what" says it goes
     only to the maker's streams. auth.md "Pairing": the maker learns of a use from
     the event stream, and asks for a code's state for its expiry or after a reset.

2. **Core: `hoard_core::sharing`**, exported, following `hoard_core::libraries`:
   - Records: `SharingState { on: bool, changing: bool, addresses: Vec<String>,
     failure: Option<SharingFailure>, code: CodeView }`; `enum SharingFailure {
     PortInUse, Failed { detail: String } }`; `enum CodeView { None, Making, Ready {
     link: String, expires_at: i64 }, Failed { detail: String } }`. `SharingError {
     NotBundled, Failed { detail } }`.
   - Foreign trait `SharingListener: Send + Sync { fn on_change(&self, state:
     SharingState) -> Result<(), ListenerError>; fn on_device_added(&self, device_name:
     String) -> Result<(), ListenerError>; }`, held in `Listeners`, called by one
     notifier task on a core thread as `vm-libraries` does.
   - `HoardCore::sharing(&self) -> Result<Arc<SharingModel>, SharingError>`: the
     bundled library's (one per `HoardCore`), else `NotBundled`.
   - `SharingModel`: `state()`, `watch(listener) -> u64`, `unwatch(id)`,
     `async set_sharing(on: bool) -> Result<SharingState, SharingError>`,
     `async new_code() -> Result<SharingState, SharingError>`.
   - While at least one listener watches, a task on the core's runtime: reads
     `GET /api/sharing`; holds an `EventStream` on the bundled client; while sharing is
     on keeps one code (`POST /api/me/codes`), renewed at its `expires_at` (a timer)
     and when `code_used` names it (then `on_device_added(used_by)` first); after a
     `reset` or a reconnect, asks `GET /api/codes/{id}` and renews if the code is used
     or expired. A code that cannot be made is `CodeView::Failed` and is tried again
     by `new_code()`. When the last listener stops watching, the task withdraws the
     shown code (`DELETE /api/codes/{id}`, a failure ignored) and stops the stream.
   - `set_sharing`: `PUT /api/sharing`; `port_in_use` is `SharingFailure::PortInUse`,
     the switch staying off; any other failure is `Failed`; turning off drops the code
     (the server cannot make one then).
   - Tests as the acceptance checks list (`tests/sharing.rs`, through `tests/support`).

3. **Documents**: core.md's Bindings lists `sharing()` and `SharingModel`; interaction.md
   needs no change; gnome-screens.md's table row for `vm-sharing` stays true; server.md
   and auth.md as in step 1. Decision 0038 is written already (this plan's commit).

## Decisions made here

By the owner, 2026-12-09, through the question tool:

- The maker learns that a code was used from a new server event, `code_used`, over the
  recommended polling of `GET /api/codes/{id}` every 2 seconds (and over every 5):
  decision record [0038](../decisions/0038-a-used-code-is-announced-on-the-event-stream.md); server.md,
  auth.md.
- It goes only to the event streams of the user who made the code (recommended).
- The server announces only a use; the core renews a code from its `expires_at`
  (recommended).

## State

Approved by the owner, 2026-12-09.

finish-slice, 2026-12-09:

1. Acceptance checks shown: `cargo xtask check` passed, Android included
   (`check: passed`). Server `tests/events.rs`: `a_used_code_is_told_to_its_makers_streams_only`
   (another user's stream, an admin's, gets nothing), `a_resume_from_before_a_use_gets_it_only_if_it_is_the_makers`,
   `a_refused_use_tells_nobody` (404, 400 and 410 publish nothing); hub unit test
   `a_used_code_is_published_for_its_maker_and_kept_so_in_the_ring`. `hoard-api`:
   `server_event_wire_forms` carries `code_used`; `what_a_newer_server_sends_reads_as_unknown...`
   is the fallback. Core `tests/sharing.rs`: 7 passed, one per check. The per-user filter
   (`api/events.rs`, `next`) is read: one test against the stream's user, on replayed and
   live events alike.
2. Check command: passed.
3. Scope: every changed file is in the plan. Departures, kept: `set_sharing` and
   `new_code` answer `Ok` with a refusal in the state; `HoardCore.core` is an `Arc<Core>`
   and `Core::spawn_detached` is added for the watching task; `Listeners::len`,
   `is_empty` and `notify_all`; `poll_fn` instead of `select!` (tokio's macros are not in
   the Android build); `on_device_added` also after a reset finds the code used;
   `Harness::local_only` in the test support; `accounts::codes::use_code` returns the
   maker with the code.
4. Documents: server.md, auth.md and core.md compared with the code; they match.
5. Review (large model), 2026-12-09: four defects, sent back (Next step). Filed as an
   issue once closed: a listener dropped for an error leaves the task running; two
   watching tasks can overlap after unwatch-then-watch; overlapping `set_sharing` calls;
   `used_by: None` reaches the listener as `""`; a revoked device of the maker may get a
   `code_used` before its stream is rechecked (same user); tests of an unwatch during a
   renewal or resync.

## Next step

Fix these review defects in `crates/hoard-core/src/sharing/`, each with a test in
`tests/sharing.rs` that fails before the fix, then rerun `cargo xtask check`:

1. A code made by `new_code()` after `CodeView::Failed` is never renewed at expiry: the
   task's expiry timer is worked out at the top of its loop and `new_code()` does not
   wake it. Wake the task whenever a code becomes `Ready`.
2. The last listener unwatching while the task is renewing (after a use, at expiry) or
   in the first resync leaves a live, unwithdrawn code on the server and `Ready` in
   `state()`: the task loops back to `reconcile()` and makes a code before it sees the
   stop. Likewise `new_code()` with no listener watching. A code exists only while a
   listener watches: once the last one leaves, no code is made, and any made in flight
   is withdrawn; `new_code()` with nobody watching makes none.
3. The failure outlives the dialog: gnome-screens.md shows it "until the switch is
   tried again or the dialog is closed". Clear `failure` when the last listener leaves.
   `records.rs` documents `failure` as a failed turn-on, but a failed turn-off sets it
   too: document it as the last change of the switch that failed.
4. A use just before expiry, or between `new_code()` taking the shown code and
   withdrawing it, is never named: the renewal replaces the shown id, then `handle`
   drops the `code_used` because it no longer names the shown code. Name the device
   for a `code_used` of any code this watch made, not only the shown one.

Also correct two wrong comments: `tests/support/mod.rs` (the dangling "A closed
listener on port 0 has no port to name yet."; the `Harness` doc is wrong for
`local_only`), and the over-wide doc line near line 29 of
`crates/hoard-server/src/api/events.rs` (regenerate `openapi.json`).
