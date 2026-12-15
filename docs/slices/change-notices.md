# Slice: change-notices

- Track: backlog-events, milestone M2
- Design areas: [server.md](../design/server.md) (Events, Tags, Collections, Fields),
  [core.md](../design/core.md) (Bindings: `shell()`, the grids, `query_editor`, the
  viewer; Listeners), [interaction.md](../design/interaction.md) ("A library that
  changes", "The shell"), [auth.md](../design/auth.md) (roles, the sensitive switches)
- Issues taken: #68, #75, #80, #99, #104
- Model: medium. The plan settles the events, who gets them and how each consumer
  reacts; what is left to the implementer follows the existing publishers
  (`write_and_publish`) and the existing reactions (`react`, the shell's `todo`). The
  subtlest part, the query editor's cache staying valid only while its stream is
  connected, is specified below.

## Goal

The server announces changes to the tag tree, to collections themselves, to field
definitions and to a user's own account, and the shell, the grids, the viewer and the
query editor follow them; the shell also retries a failed read on its own, and the
query editor answers what it can when the fields list cannot be read.

## Acceptance checks

- [ ] **Four new events** in `hoard_api::ServerEvent`, each carrying `device`, the ID of
  the device that made the change (null for the server's own work), as `items_changed`
  does: `tags_changed`, `collections_changed`, `fields_changed`, `me_changed`.
  `crates/hoard-api/openapi.json` regenerated; a `hoard-api` test reads each back as
  written, and an older set still reads each as `unknown`.
- [ ] **Tags (#68).** `POST /api/tags`, `PATCH /api/tags/{id}` and `DELETE
  /api/tags/{id}` publish `tags_changed` once their write commits; a refused write
  (`name_taken`, `not_found`, `invalid_request`) publishes nothing. Tests in
  `crates/hoard-server/tests/tags.rs` read each from an open event stream, with the
  device, and the refused case through a sentinel.
- [ ] **Collections (#75).** `POST /api/collections`, `PATCH /api/collections/{id}` and
  `DELETE /api/collections/{id}` publish `collections_changed` the same way. Tests in
  `tests/collections.rs`.
- [ ] **Fields (#80).** `POST /api/fields`, `PATCH /api/fields/{id}` and `DELETE
  /api/fields/{id}` publish `fields_changed` the same way. Tests in `tests/fields.rs`.
- [ ] **A user's own account (#99).** `PATCH /api/users/{id}` publishes `me_changed`
  to that user's streams only; `PATCH /api/me/device` publishes it to the streams of the
  device's user only. Both still publish `accounts_changed` as now. Tests: the changed
  user's stream gets it, another user's stream does not (sentinel), on resuming too.
- [ ] **The shell follows them (#75, #99).** On `collections_changed` the shell reads
  the top-level collections again; on `me_changed` it reads `GET /api/me` again, so its
  role, abilities and the role kept for the library change without a reconnect.
  `tags_changed` and `fields_changed` leave it alone. Tests in
  `crates/hoard-core/tests/shell.rs`: another device's new collection, and an admin's
  change of this user's role, each reach the shell's state over a running server.
- [ ] **The shell retries a failed read (#99).** While its stream stays connected, a
  shell read that failed (the library's name, the user, the Inbox's count, the
  top-level collections) is tried again after the stream's `EventSettings` waits: the
  first wait, doubling to the longest, back to the first after a read succeeds. Only
  the failed parts are read again. Test on the paused core: a read failed by the
  scripted client succeeds on its retry, with the waits between attempts as set.
- [ ] **The grids follow them.** A grid treats a new notice as it treats an
  `items_changed` that touches it (from its own device: reload now, or
  may-have-changed while a viewer is open; from another: may-have-changed), when the
  table below says it touches it, and ignores it otherwise. A reload re-reads the
  grid's info and its fields, as any new generation does. Tests in
  `crates/hoard-core/tests/grid.rs`, one per row, each with a grid it touches and one it
  does not.

  | Notice | Touches |
  |---|---|
  | `tags_changed` | `Tags`, `Tag { .. }`, and any grid showing a search or a smart collection |
  | `collections_changed` | `Collections`, `Collection { .. }` |
  | `fields_changed` | Every grid (its sortable keys, a field sort, a query) |
  | `me_changed` | Every grid (the sensitive switches change what it holds) |

- [ ] **The viewer follows them.** The viewer reads its item again on `tags_changed`,
  `fields_changed`, `collections_changed` and `me_changed`, as it does on `reset`. Test
  in `tests/viewer.rs`: a tag deleted on another device leaves the viewed item's
  details without it.
- [ ] **The query editor answers what it can (#104).** When `GET /api/fields` fails,
  `QueryEditor::suggest` answers with the tag suggestions and the built-in keys,
  rather than failing. Test in `tests/query.rs`.
- [ ] **The query editor follows `fields_changed` (#104).** The editor keeps the fields
  list of the active library while the library's shared event stream is connected, and
  drops it on `fields_changed`, a `reset`, any connection state but `Connected`, or a
  switch of library. Tests: a second suggestion reads no fields; after another device
  defines a field, the next suggestion has its key; after the stream drops, the next
  suggestion reads the fields again.
- [ ] **Issues answered.** #68, #75, #80, #99 and #104 are closed by the slice's
  close-out commit.
- [ ] `docs/design/server.md` (Events: the table, who gets what, publishing; Tags,
  Collections, Fields where they say what is announced), `docs/design/core.md`
  (`shell()`, the grids, `query_editor`, the viewer) describe what is built; the "not
  announced yet" sentences for #68, #75, #80 and #99 are gone.
- [ ] `cargo test -p hoard-server --test tags --test collections --test fields --test
  events`, the account tests that change, `cargo test -p hoard-api`, `cargo test -p
  hoard-core`, and `cargo clippy` on `hoard-server` and `hoard-core` pass locally; CI
  passes on the slice's last code commit.

## Out of scope

- **IDs in the notices**: the owner chose one coarse notice per kind (below).
- **Notices for other users' accounts or devices** (a user list, a devices list): no
  screen of M2 shows them; the slice that first does adds them.
- **The shell and sharing on the shared stream** (#98): `core-streams`, next.
- **Sharing's state changed from another admin device** (the realtime audit's point I):
  not in this slice's issues; it goes to `core-streams` with sharing's stream, or an
  issue.
- **A collection's or tag's `item_count` refreshed in place, a failed refresh that drops
  a change** (the audit's points C, D): `grid-and-query`.

## Plan

1. **API, `crates/hoard-api/src/lib.rs`.** Add to `ServerEvent`:
   `TagsChanged { device: Option<i64> }`, `CollectionsChanged { device: Option<i64> }`,
   `FieldsChanged { device: Option<i64> }`, `MeChanged { device: Option<i64> }`, with
   doc comments in the style of `ItemsChanged`. Extend the read-back tests. Regenerate
   `openapi.json` with `cargo xtask openapi`.

2. **Hub, `crates/hoard-server/src/events.rs`.** `Events::tags_changed(device)`,
   `collections_changed(device)`, `fields_changed(device)` publish to every stream
   (`hidden: false`, `for_user: None`); `Events::me_changed(user, device)` publishes with
   `for_user: Some(user)`, so the existing per-stream filter in `api/events.rs` and the
   ring's resuming apply as they do to `code_used`. Hub unit tests for each, after the
   pattern of `code_used`'s.

3. **Publishers.** Each handler named in the acceptance checks moves from
   `state.database.write` to `state.write_and_publish(write, publish)`
   (`api/mod.rs`), whose `publish` calls the hub with the principal's device; a refused
   write returns before publishing, as `write_and_publish` already does for errors. In
   `api/tags.rs` (`make`, `change`, `remove`), `api/collections.rs` (`make`, `change`,
   `remove`), `api/fields.rs` (`define`, `change`, `remove`), `api/users.rs` (`change`:
   `me_changed` for the changed user, beside `accounts_changed`) and `api/account.rs`
   (`change_this_device`: `me_changed` for the principal's user). A `PATCH` that
   changes nothing may still publish; that is fine and needs no test.

4. **Shell, `crates/hoard-core/src/shell/mod.rs`.** In `session`'s match:
   `CollectionsChanged` sets a todo to read the top-level collections (through the
   existing `collection_changes` guard, so a read begun before `make_collection` is
   still dropped); `MeChanged` sets a todo to read `me` (role, abilities and
   `shared.note_role`, as `Inner::reload` does). Split `reload`'s parts so each can run
   alone. Retry: `reload` and each part report which reads failed; while the last
   connection state is `Connected`, the session waits the next backoff
   (`EventSettings`, which the shell takes from where its stream gets them) and runs the
   failed parts again, the wait doubling up to the longest and back to the first after
   a success; a new connection state, `reset` or notice that schedules the same read
   replaces the pending retry. Follow the session's present shape: drain ready updates,
   then act.

5. **Grids, `crates/hoard-core/src/grid/mod.rs` and `grid/data.rs`.** In
   `follow_events`, the four new notices go to a `Data` method beside `react` that takes
   the notice's kind and device and decides by the table above whether it touches this
   grid, then answers as `react` does for a touching notice whose items are not all
   loaded (`ReloadNow` from this device, `MayHaveChanged` otherwise, with `ReloadNow`
   held back while a viewer is open, exactly as now). "Shows a search" is a grid whose
   `place` is searched (the state `react` already reads as `All` while a search is
   shown); "a smart collection" is a `Collection` grid whose info says smart, or whose
   info is not read yet.

6. **Viewer, `crates/hoard-core/src/viewer/mod.rs`.** The four new notices set
   `data.reread = true`, as `Reset` does.

7. **Query editor, `crates/hoard-core/src/query/mod.rs`.**
   - Partial answer: a failed fields read (or its task's failure) leaves the custom keys
     out; the tag suggestions and the built-in keys are answered. A failed tag lookup
     still fails the call, as now.
   - Cache: `QueryEditor` gains a `Mutex<Option<FieldsCache>>`. A `FieldsCache` holds
     the library key (`events::shared::Key`), the `Arc<EventStream>` and `Subscription`
     from `Shared`'s `Streams::subscribe` (the grids' shared stream for that library and
     device, so no new connection), whether the last connection state read was
     `Connected`, and `Option<Vec<Field>>`. At each `suggest` that wants keys: if the
     active library's key differs, replace the cache; then take every update already
     waiting on the subscription without waiting for more (add a non-blocking
     `Subscription::try_next` if there is none): `FieldsChanged` or `Reset` clear the
     list, a connection state sets the flag and clears the list unless it is
     `Connected`. Use the list when it is there and the flag is set; otherwise read the
     fields, and keep the answer only when the flag is set. `suggest_tags` and `check`
     are unchanged.

8. **Tests.** Server tests follow `tests/events.rs` and the `items_changed` tests in
   `tests/items.rs`: open a stream through `tests/support`, make the change, read the
   event; an absence is shown with a sentinel (a later event the test causes, which
   must come first). Core tests follow `tests/shell.rs`, `tests/grid.rs`,
   `tests/viewer.rs` and `tests/query.rs`, against a running server through
   `tests/support`; the shell's retry test runs on `Core::paused()` with a scripted
   client, as `events/tests.rs` does. No fixed waits.

9. **Docs, in the same commits as the code.** As the acceptance checks say. Note in
   core.md that the shell's role and abilities follow `me_changed`, and that the query
   editor keeps the fields list while its library's stream is connected.

## Decisions made here

- One coarse notice per kind, carrying only the device: `tags_changed`,
  `collections_changed`, `fields_changed` (owner's choice, 2026-12-15, over notices
  listing IDs). Written into server.md, Events.
- `me_changed` covers the user's whole account (role, name, sensitive access, and their
  devices' `shows_sensitive`), to that user's streams only, and every grid reads it as
  may-have-changed (owner's choice, 2026-12-15, over the role only). Written into
  server.md, Events.
- The shell retries a failed read with the stream's backoff while connected (owner's
  choice, 2026-12-15, over waiting for a notice). Written into core.md, `shell()`.
- The query editor answers tags and built-in keys when the fields cannot be read, and
  keeps the fields list per library while its stream is connected (owner's choice,
  2026-12-15, over the partial answer alone). Written into core.md, `query_editor`.

## State

Approved by the owner, 2026-12-15.

Implemented, steps 1 to 9, in five commits on the track's branch. Local tests and clippy
of `hoard-api`, `hoard-server` and `hoard-core` pass; CI has not run. The orchestrator
checks the acceptance boxes, closes the issues and deletes this file.

finish-slice (orchestrator, 2026-12-15): step 1, every acceptance check has its named
test (CI's run is the evidence that they pass); step 3, every changed file is in the
plan; step 4, the design files edited in the slice read against the code. Pushed
f6a0ce2; CI passed every job on it (run 49648230660). Review on the large model
returned; its findings are the next step. Departures accepted: no
untouched grid for the fields and account rows (they touch every grid); the account
row's grid test shows only this device's reload. For "Not verified": a suggestion right
after a field change can use the old list until the notice arrives.

## Next step

The implementer fixes the review's findings below (review on the large model,
2026-12-15), each code fix with a test written first, runs the tests of what changed,
and reports. Line numbers are as of f6a0ce2.

1. **Defect: the query editor can keep a stale list when two suggestions overlap**
   (`query/mod.rs`, `keep_fields`). A slow answer read before a `fields_changed` can
   overwrite the fresh list a later suggestion stored after the notice. Give the cache a
   counter bumped by every clear (and by a replacement); a read keeps its answer only if
   the counter is what it was at the `catch_up` that allowed the read. Test the
   interleaving with a gated client (`http::testing::RequestGate` / `GatedClient`).
2. **Defect: the query editor keeps the old library's stream open after a switch.** The
   cache's `Arc<EventStream>` keeps a connection to library A, with A's token, until the
   next key suggestion or the editor's drop. Release the cache when the active library
   changes or is forgotten, by the mechanism the shell uses to follow a switch; test that
   a switch closes A's shared stream when nothing else holds it. Name the query editor
   among the shared stream's subscribers in core.md, Listeners.
3. **Defect: `me_changed` leaves the shell's Inbox count stale.** A sensitive switch
   changes the Inbox's filtered total. On `me_changed` the shell reads the Inbox's count
   again as well as `me`. Test in `tests/shell.rs`.
4. **Defect: a tag made through an item is not announced.** `PATCH /api/items/{id}/tags`
   (`api/items.rs`) and the commit (`ingest.rs`) create tags through `tags::change_item`
   (`tags.rs`, `None if may_create => create(..)`) and publish no `tags_changed`, though
   server.md and the event's doc say "a tag made". Have `change_item` report whether it
   made a tag, and publish `tags_changed` (with the device) after such a write commits,
   whether or not the item is still processing. Tests in `tests/tags.rs` or
   `tests/items.rs` and `tests/ingest.rs`.
5. **Defect: a pending search makes a tag notice mark the place under it as changed**
   (`grid/data.rs` near 716, `grid/mod.rs` near 608). With a search whose first read is
   still out, a `tags_changed` gives the place `may_have_changed` (or a reload from this
   device). Route the notice as `items_changed` is routed during a search
   (`note_during_search`): the search's part is noted for the search, and the place
   reacts as itself by the table. Unit test in `grid/data/tests.rs`.
6. **Tests:** a unit test of `Subscription::try_next` (the first update, `Lagged` giving
   `Reset` then the latest connection state, `Ended`, a closed stream).
7. **Tests of the shell's retry:** the wait goes back to the first after a successful
   round; a state other than `Connected` cancels the pending retry; a notice or `reset`
   during the wait replaces it.
8. **`tests/grid.rs`, the account row:** assert the Trash grid it builds too, and add the
   `me_changed` from another device (may-have-changed); if the harness cannot make a
   second device of the owner, use a second user and their device.
9. **`grid/data/tests.rs`:** a notice from this device reloads now, and is held back to
   may-have-changed while a viewer is open.
10. **`tests/events.rs`:** the `me_changed` from `PATCH /api/users/{id}` asserts its
    `device`; so does the tags test's notice made by the owner.
11. **`tests/query.rs` near 369:** correct the comment ("failures while the server is
    away do not count" is wrong, every attempt is counted) and make sure the test
    passes only through the connection-state branch, not through a `reset`.
12. **server.md, Events, publishing:** the stray space in "( `POST`, `PATCH` and `DELETE
    /api/collections/{id}`)".

Not done here, filed as an issue: a search using `in:` is not touched by
`collections_changed` in the approved table.
