# Slice: vm-shell

- Track: shell-and-query, milestone M1
- Design areas: [interaction.md](../design/interaction.md#the-shell) (The shell; A grid,
  for what is kept between uses), [gnome-screens.md](../design/gnome-screens.md#making-a-collection),
  [core.md](../design/core.md) (Platform seams, Bindings, Listeners),
  [server.md](../design/server.md#events), [auth.md](../design/auth.md#users-and-roles)
- Model: medium. The hardest decision left to the implementer is how the watching task
  coalesces a burst of `items_changed` notices into few Inbox-count fetches and drops
  the old library's work cleanly on a switch; this plan fixes the shape, and the
  pattern is `hoard_core::sharing`'s watching task.

## Goal

The core gives each app one shell view-model that follows the active library (its name,
the user's name and role, what the role can do, the Inbox's count, the top-level
collections and the connection's state), makes a regular collection, and keeps the
place and scroll position last shown per library in a per-device store.

## Acceptance checks

- [x] `cargo xtask check` passes, the Android step included (the new exports compile
  into the Kotlin bindings).
- [x] Core, against a real `hoard-server` (`tests/shell.rs`, through `tests/support`,
  the bundled library over the local socket unless said otherwise):
  - watching gives, within a few seconds, a state with the library's name from the
    server's information, the user's name, the role `Admin`, every ability true, the
    Inbox's count, the top-level collections in their manual order (id, name, regular
    or smart; a nested one is not listed) and the connection `Connected`;
  - a paired library whose user is a viewer (an invite with the role `viewer`, paired
    over TCP) gives the role `Viewer` and every ability false;
  - an item made in the Inbox, or triaged out of it, through the server, changes the
    Inbox's count within a second, without a reload by the app;
  - `make_collection("Hands", None)` answers the new collection, and the state lists
    it at the end of the top-level collections before or with the answer;
    `make_collection("Inner", Some(id))` answers it and the top-level list does not
    change; a name a sibling has is `NameTaken`; an empty or all-space name, one over
    128 characters, one with a control character and one with `/` are `InvalidName`
    with the matching `NameProblem`, sent to no server; a parent that is no collection
    is `ParentGone`; a viewer is `NotAllowed`;
  - each name the core refuses as `InvalidName` is also refused by the server when
    sent straight to it with `ApiClient::make_collection` (so the two rules agree);
  - `switch` to another library gives a state naming that library and its data; the
    first library's event stream is closed (the server sees no stream from it);
    forgetting the active library moves the shell to the next one, or to no library
    (`library: None`, everything empty, connection `NoLibrary`);
  - a revoked device's shell ends with the connection `Ended { reason: DeviceRevoked }`;
  - stopping the server gives `Retrying`, and starting it again on the same socket
    gives `Connected` and the data read again;
  - the last listener to unwatch closes the event stream.
- [x] Core, the per-device store (unit tests on a scratch directory):
  `keep_last_shown(place, position)` then a new `HoardCore` on the same directory gives
  the same `last_shown()` for that library, for each kind of `Place`; another library's
  is its own; `forget` removes the forgotten library's entry; a `kept.json` that does
  not parse, or of another version, is moved aside to `kept.json.damaged` and the core
  starts with nothing kept; a write goes to a temporary file renamed over the old one.

## Out of scope

- Announcing a collection's own changes (made, renamed, moved, deleted) by another
  device: issue #75. Until then the shell reads the top-level collections again at each
  (re)connection and `reset`, and after its own `make_collection`.
- Announcing a role change: the shell reads `GET /api/me` again at each (re)connection
  and `reset`; a role changed meanwhile shows then (file an issue if a screen needs it
  sooner).
- Retrying a failed fetch on a timer: a fetch that fails keeps what was known and is
  tried again at the next (re)connection or `reset`, and the Inbox count at the next
  notice (file an issue with what was seen if this proves too slow).
- One event stream per library shared by every view-model: the shell and
  `SharingModel` each hold their own for the bundled library (issue to file at close).
- The order per place and recent searches in the per-device store: `vm-library`.
- That the bundled server has stopped: the GNOME app's to know
  ([interaction.md](../design/interaction.md#the-shell)).
- A Kotlin test of the shell: nothing in M1 draws it; the exports compile into the
  bindings, and `LibrariesTest` already shows a listener from Kotlin.
- A command in the developer client: `hoard-dev` drives the API client, not the
  view-models, and this slice adds no endpoint.
- The app's copy for each refusal and connection state: the strings catalog, with the
  M2 slices.

## Plan

Patterns: `hoard_core::sharing` (a model whose first listener starts a task holding an
`EventStream`, the last one stops it; its notifier and `Listeners`; `poll_fn` in place
of `tokio::select!`, which the Android build lacks), `hoard_core::libraries` (records
converted from `hoard-api`, `store.rs` for the file), `tests/sharing.rs` and
`tests/libraries.rs` with `tests/support` for tests against a real server.

1. **The per-device store: `hoard_core::kept`** (crate-private module, not exported).
   - `kept.json` in the store directory, beside `libraries.json`:
     `{"version": 1, "libraries": {"<library id>": {"last_shown": {"place": …,
     "position": n}}}}`. Per-library entries are a struct with `#[serde(default)]`
     fields, so `vm-library` adds the order per place and recent searches to it
     without a new version.
   - Load at `HoardCore::new`; a missing file is nothing; one that does not parse or
     has another version is moved aside to `kept.json.damaged`. Save whole, to
     `kept.json.tmp` renamed over the old one. Factor the load-or-move-aside and the
     atomic save out of `libraries/store.rs` into one private helper both files use
     (behaviour of `libraries.json` unchanged; its tests still pass).
   - `HoardCore::forget` removes the forgotten library's entry, after the library
     itself is forgotten; a failure to save it is not an error of `forget` (logged
     nowhere: the entry is harmless and is overwritten if the library is paired again).
2. **Records: `hoard_core::shell::records`**, `uniffi` records and enums of the shell's
   own, converted from `hoard-api` in Rust:
   - `ShellState { library: Option<String> /* the library's id, as LibrariesState
     names it */, name: String /* the server's library_name, the entry's name until
     read */, user_name: String, role: Option<LibraryRole> /* None until read */,
     abilities: Abilities, inbox_count: Option<u64> /* None until read */,
     collections: Option<Vec<ShellCollection>> /* None until read */, connection:
     ShellConnection }`.
   - `Abilities { add: bool /* edit_items */, make_collection: bool
     /* create_tags_and_collections */, see_trash: bool /* triage */, administer: bool
     /* administer */ }`, all false until `me` is read. `LibraryRole` is reused from
     `libraries`.
   - `ShellCollection { id: i64, name: String, kind: ShellCollectionKind }`,
     `ShellCollectionKind { Regular, Smart, Other }`.
   - `ShellConnection { NoLibrary, Connecting, Connected, Retrying { next_attempt_in_ms:
     u64 }, Ended { reason: ConnectionEnd } }`; `ConnectionEnd { DeviceRevoked /* a 401 */,
     Refused { status: u16, detail: String } /* any other 4xx */ }`. Converted from
     `events::Connection`. This settles core.md's "`on_end` carrying an error to Kotlin":
     an end reaches Kotlin as a state, not as an error.
   - `Place { All, Inbox, Trash, Collections, Tags, Collection { id: i64 }, Tag { id: i64 } }`
     (`Collections` and `Tags` are the top levels) and `LastShown { place: Place,
     position: u64 /* the first tile shown, as the app counts its grid */ }`. `Place`
     is the one `vm-library` will take.
   - `MakeCollectionError { NoLibrary, InvalidName { problem: NameProblem }, NameTaken,
     ParentGone, NotAllowed, NoAnswer { detail: String }, Failed { detail: String } }`,
     `NameProblem { Empty, TooLong, ControlCharacter, Slash }`; `ShellError { NoLibrary,
     Failed { detail: String } }` for `keep_last_shown`. Both with `Display` and
     `std::error::Error`, `uniffi::Error`, and `From<TaskFailed>` as `Failed`.
3. **The model: `hoard_core::shell::ShellModel`**, exported:
   - `HoardCore::shell(&self) -> Arc<ShellModel>`: one per `HoardCore`, the same each
     time, made in `HoardCore::new`. It follows the active library: the libraries
     module gives it a crate-private way to read the active entry and its `ApiClient`
     (as `HoardCore::active_client` does) and to be told when the active library changes
     (a Rust `LibrariesListener` registered with the libraries' `Listeners`, or a
     `tokio::sync::watch` of the active id; the implementer's choice, the other model
     must not be told twice for one change).
   - Foreign trait `ShellListener: Send + Sync { fn on_change(&self, state: ShellState)
     -> Result<(), ListenerError>; }`, kept in `Listeners`, called by one notifier task
     as `SharingModel` does.
   - `state()`, `watch(listener) -> u64`, `unwatch(id)` as `SharingModel`'s: the first
     listener starts the watching task, the last one stops it and its stream.
   - The watching task, for the active library at the time: starts an `EventStream`
     on its client and subscribes. At each `Connected` and each `reset` it reads, as
     one reload, `server_info` (the name), `me` (user name, role, abilities), the
     Inbox's count (`grid(GridPlace::Inbox, limit 1)`'s `total`) and every page of the
     top-level collections (`collections` with no parent, limit 500, `until` sent back
     after the first page). On `items_changed` whose `places` hold `inbox` or a place it
     does not know, it reads the Inbox's count again; a burst of notices costs at most
     one fetch in flight and one after it. A failed fetch keeps what was known. When
     the active library changes (switch, forget, pair), the task's stream is dropped,
     the state is reset to the new library (`name` and `user_name` from its entry, the
     rest unknown, connection `Connecting`, or `NoLibrary` with none) and a new task
     starts if a listener watches. Results of the old library's fetches that arrive
     after the switch are dropped (a generation count, as `SharingModel` has).
   - `async make_collection(name: String, parent: Option<i64>) ->
     Result<ShellCollection, MakeCollectionError>`: checks the name first as the server
     does (`NewCollection`'s rules: trimmed; not empty; at most 128 characters; no
     control character; no `/`), then `POST /api/collections` with the trimmed name.
     `name_taken` is `NameTaken`; `invalid_request` (the name passed the check, so the
     parent) is `ParentGone`; `forbidden` is `NotAllowed`; `Connect`, `Timeout` and
     `ConnectionLost` are `NoAnswer`. A top-level one made is added to the end of
     `collections` and announced at once, then confirmed by the next reload.
   - `last_shown() -> Option<LastShown>` for the active library, and
     `keep_last_shown(place: Place, position: u64) -> Result<(), ShellError>`, which
     saves at once. The app calls it when it wants the place kept (GNOME as it closes,
     Android in `onStop`), not on every scroll.
4. **Tests** as the acceptance checks list: `tests/shell.rs` against the real server
   (the revoke through `DELETE /api/devices/{id}` as `tests/libraries.rs` does; the
   viewer through an invite, paired over TCP as `tests/sharing.rs` pairs; the server
   stopped and started again through `Harness`, adding a restart to `tests/support`
   if it has none), unit tests in `kept` for the file.
5. **Documents**: core.md's Platform seams says `kept.json` and its rules; Bindings
   lists `shell()` and `ShellModel` with its state, as it lists `SharingModel`;
   Listeners replaces the `EventListener` sketch "for `vm-shell`" with what the shell
   exports, and "Not settled by the spike" drops `on_end` (settled: an end is a
   `ShellConnection` state). interaction.md and gnome-screens.md need no change.

## Decisions made here

By the owner, 2026-12-09, through the question tool:

- One shell view-model for the core's life that follows the active library, over one
  per library (recommended); core.md, Bindings.
- `vm-shell` keeps the place and scroll position last shown, per library, in the
  per-device store it builds, over building the store with nothing in it
  (recommended); core.md, Platform seams.

The orchestrator's, in this plan for the owner's approval: the four abilities and the
mapping from capabilities; the core checking a collection's name before sending it;
`ShellConnection` with `NoLibrary` and a typed end.

## State

Approved by the owner, 2026-12-09. Built: steps 1 to 5 (the store, the records, the
model, `tests/shell.rs`, core.md). `cargo xtask check` passes, the Android step included.

Orchestrator's check (finish-slice):

1. Acceptance checks: shown by the orchestrator's own `cargo xtask check` run, every
   step passed (strings, openapi, fmt, clippy, test, deny, android; slices skipped off
   main): `tests/shell.rs` 10 passed, `kept::tests` 5 passed. For "Not verified": the
   Inbox notices in the test are published by `Harness::add_item_announced`, standing
   in for the upload that will make items (`ingest-commit`); a stream's closing is
   counted at the core's client (`Counting`), not observed at the server; a device
   revoked while its stream is open is not tested; no Kotlin test of the shell.
2. Check command: passed (above).
3. Scope: every changed file is the plan's; `tests/support` gains `pause`/`resume`,
   `Counting` and `add_item_announced` for the tests.
4. Documents: core.md compared; two edits to make with the review's fixes (a doubled
   phrase in Listeners; a library with no token shows `Ended { DeviceRevoked }`).
5. Review (Opus, one pass): four findings, all defects, checked against the code by
   the orchestrator, being fixed (below). None is filed or dropped.

## Next step

The implementer fixes the review's four defects in `crates/hoard-core/src/shell/mod.rs`,
each with a test where one can show it, then runs `cargo xtask check`:

1. **A library with no token shows `Connecting` for ever.** `start_over` sets `Ended {
   DeviceRevoked }` when the active entry has no client, but `follow`'s
   `else if active.is_some()` branch overwrites any connection but `NoLibrary` with
   `Connecting` at the next wake (any `watch` or `unwatch`), and no session ever runs to
   correct it. The same branch turns a real `Ended` from the stream into `Connecting` on
   the last `unwatch`. Fix: when no session will run because there is no client, leave
   `Ended { DeviceRevoked }`; an `Ended` connection stays `Ended` until the library
   changes; on the last `unwatch` keep the other connection states as they are (only a
   watch that will open a stream sets `Connecting`). Test: a paired library whose token
   was removed from the secret store gives `Ended { DeviceRevoked }` to a listener that
   watches after the core is made, and still after a second watch.
2. **A reload in flight overwrites the list `make_collection` set.** `reload` reads the
   collections last and sets them unconditionally; when `make_collection`'s POST
   finishes while that read is in flight, the older snapshot lands after and drops the
   new collection until the next (re)connection (collections are not announced, #75).
   Fix: count the collection changes this model made (a counter in `Data`); a read of
   the collections, `reload`'s or `make_collection`'s, notes the counter before it
   starts and its result is dropped if the counter moved meanwhile.
3. **`make_collection` waits for the whole re-read before answering**, which core.md
   says comes after the answer. Fix: answer once the collection is made and in the
   state; run the re-read of the top-level collections detached on the core's runtime
   (guarded as in 2 and 4).
4. **`make_collection`'s update can land in another library's state.** It reads the
   generation and the active client under separate locks, and a switch A→B→A before the
   follower runs leaves the generation unchanged. Fix: take the library's key (id and
   device id) from the same `active()` read that gives the client, keep the key the
   state is for in `Data`, and apply `make_collection`'s updates (the append and the
   re-read) only while the state is for that same key.

Then core.md, Bindings: say that a library with no token kept shows `Ended {
DeviceRevoked }`, and that `make_collection` answers before the re-read; and in
Listeners, fix the doubled phrase "The shell's listener of the shell is". Commit, update
this State, and report.
