# Slice: delete-one-item

- Track: `delete-one-item`, milestone M2
- Design areas: [server.md](../design/server.md#trash) (Trash, Jobs, Events, Errors, the
  module table), [auth.md](../design/auth.md) (the endpoint table),
  [core.md](../design/core.md) (the calls and the developer client),
  [decision 0082](../decisions/0082-one-trashed-item-can-be-deleted-for-good.md),
  [tooling.md](../design/tooling.md) ("Tests and time")
- Issues taken: none
- Model: large. It deletes files for good, in a race with commits, restores and the
  `purge` job; the hardest thing left to the implementer is keeping the order of gate,
  write, files and notice the same on both paths while they come to share code.

## Goal

An admin can delete for good one item that is in the Trash, with
`DELETE /api/items/{id}`, from the core and from the developer client.

## Acceptance checks

Server, each shown by a named test in `crates/hoard-server` against a scratch library:

- [x] A trashed item is deleted: 204 with no body; the item then reads 404; the file and
      both thumbnails of a blob nothing else refers to are gone when the answer arrives,
      and a blob another item refers to keeps its row, file and thumbnails.
- [x] An item not in the Trash is 409 `not_trashed`, and the item, its rows and files stay.
- [x] An ID that is no item is 404 `not_found`; so is a trashed sensitive item for an
      admin who does not see sensitive items, and it stays; an admin who sees them
      deletes it.
- [x] An editor is 403 `forbidden` and a request with no token 401, and nothing is deleted.
- [x] One `items_changed` is published, with the item, places `["trash"]` and the asking
      device; hidden for a sensitive item. A processing item in the Trash is deleted and
      named the same way.
- [x] A blob a commit adopts again while the delete waits at the gate keeps its file.
- [x] An item restored while the delete waits at the gate is kept, and the answer is
      `not_trashed`.
- [x] A delete that waits behind a `purge` job which takes the same item answers
      `not_found`; the item is named in one notice only.
- [x] A request dropped while it waits at the gate still finishes: the item and its files
      go and the notice is published; and the task counts in `AppState::in_flight`.
- [x] A blob whose file cannot be removed: 204, the item gone, the notice published.
- [x] The existing tests of `purge` and of refusing an item (`tests/purge.rs`,
      `purge`'s unit tests, `tests/probe.rs`) pass with their assertions unchanged.

The rest:

- [x] `crates/hoard-api/openapi.json` has the operation `delete_item` and the code
      `not_trashed`, and is what `cargo xtask openapi` writes.
- [x] `ApiClient::delete_item` sends a `DELETE` with no body; against a real server it
      is refused `(409, NotTrashed)` before the item is trashed and deletes it after,
      over the socket and over TCP (`crates/hoard-core/tests/api_client.rs`).
- [x] `hoard-dev item-delete <id>` parses, and calls it.
- [ ] CI's full check passes on the pull request's head commit.

## Out of scope

- Anything in the GNOME or Android app, and the core's viewer, grid and shell:
  `vm-item-states` and the slices after it.
- Deleting several chosen items at once: M3, with the selection.
- Hashing an upload before the commit pins the store, so that a delete never waits
  behind it: issue #264. Until then a delete asked for during a huge upload's commit
  waits for its hashing, and can outlast the core's 30-second limit; it still finishes.
- A job's detached batch outliving the database's close: issue #265. This slice's task
  is counted in `in_flight`, as a commit's is.
- Reading an item's state before asking for the gate, to refuse without waiting. The
  write decides; a refusal may wait as a delete does.

## Plan

Write each test first. Every test waits on `BlobStore::waiting()`, the hub, or an answer,
never on a time.

1. **`hoard-api`** (`src/lib.rs`): `ErrorCode::NotTrashed` ("The item is not in the
   Trash, and only an item there can be deleted for good."), beside `NotConvertible`, and
   in the test list that names every code. `API_VERSION` stays: an addition.
   `api/error.rs`: 409, with its line in `each_new_code_has_its_status`.
2. **`items::Error::NotTrashed`** in `hoard-server/src/items/mod.rs`, displayed "the item
   is not in the Trash", mapped to that code.
3. **`purge.rs`, the shared code.** One function holds the order both paths keep: gate,
   write, files and thumbnails, gate dropped, notices.

   ```rust
   /// Answers what was deleted, and the first failure to remove a file, each logged.
   pub(crate) async fn delete_for_good<E, W>(
       database: &Database, blobs: &BlobStore, thumbnails: &Thumbnails, events: &Events,
       device: Option<i64>, write: W,
   ) -> Result<(Batch, Option<String>), E>
   where
       W: FnOnce(&Transaction) -> Result<Batch, E> + Send + 'static,
       E: From<db::Error> + Send + 'static;

   /// Deletes `item`, which must be in the Trash, as a batch of one.
   pub fn one(tx: &Transaction, item: ItemId, actor: Actor) -> Result<Batch, items::Error>;
   ```

   `one_batch` becomes a call of `delete_for_good` with `batch`, keeping its retry on a
   failed file and its counts. `one` reads `items::state(tx, item, actor)`: `None` is
   `NotFound`, no `trashed_at` is `NotTrashed`; otherwise `delete_items(tx, &[item])`,
   the item put in `Batch::items`, or in `Batch::processing` when it is processing.
   `remove_files` takes `&BlobStore` and `&Thumbnails` in place of the job's `&Context`,
   since a request has none; `probe.rs`'s `refuse` passes its context's. Unit tests of
   `one` go beside those of `batch`.
4. **`api/trash.rs`, `delete`**: `#[utoipa::path(delete, path = "/items/{id}",
   operation_id = "delete_item", tag = "items", security(("device" = ["empty_trash"])),
   ...)]` with 204, 409 `not_trashed` and the default response. It follows
   `api::items::commit`: take `state.in_flight.enter()`, spawn a task that holds the guard
   and runs `delete_for_good` with `one`, await it, and treat a panic and a cancelled task
   as `commit` does. The failure to remove a file is already logged and changes nothing in
   the answer. Actor and device come from the `Principal`. Register it in `api/mod.rs`: in
   the `routes!` of `items::get, items::change` (one path, one `routes!`). Name
   `InFlight`'s new user in its comment.
5. **`crates/hoard-server/tests/purge.rs`**: the HTTP tests above. The gate tests follow
   `a_blob_a_commit_adopts_again_is_not_removed_under_it`: hold `blobs.pin()`, send the
   request in a task, wait for `waiting().removals`, act, drop the pin. The gate serves
   in the order asked (tokio's `RwLock` is fair), so the `purge` job waiting first runs
   first. For a file that cannot be removed, put a directory in the blob file's place:
   that fails for any user, root in a container included.
6. **`cargo xtask openapi`** writes the document. It is a generator, allowed locally.
7. **`hoard-core`** (`src/api/calls.rs`): `pub async fn delete_item(&self, id: ItemId) ->
   Result<(), ClientError>` with `call_empty(Delete, ...)` as `delete_collection` has it;
   `"delete_item"` in the list of operations called; a unit test in `src/api/tests.rs`;
   the end-to-end calls in `tests/api_client.rs`, before the Trash is emptied.
8. **`hoard-dev`** (`src/main.rs`): `ItemDelete { id }`, "Deletes for good an item that is
   in the Trash.", printed with `done(...)` as `TagDelete` is; a parse test.
9. **Design files**, to what is built. `server.md`: the Trash section (drop the slice's
   name as if to come; name `purge::one` and `delete_for_good`; that the work runs in a
   task counted in flight, so a dropped request still finishes; that a refused item's ID
   is `not_found`); "What the code around the store must hold to" (who removes blobs);
   Events ("No `items_changed` names a processing item but `purge`'s" now has two
   publishers, and this publisher is added); the module table's `purge` row. `core.md`:
   `delete_item` and `hoard-dev item-delete` beside `empty_trash`. `auth.md` already has
   the row; check it.

Run, each narrowed and under `timeout`: `cargo test -p hoard-server --lib purge`,
`--test purge`, `--test probe`, `--lib api::`; `cargo test -p hoard-api`;
`cargo test -p hoard-core --lib api::` and `--test api_client`;
`cargo test -p hoard-dev item_delete`; `cargo clippy -p <crate> --all-targets` for the four;
`cargo fmt --all`. Nothing workspace-wide.

## Decisions made here

- Issue #264 stays out of this slice (owner, 2026-12-23): it changes how a commit stores
  files, not how an item is deleted. Decision 0082 settled the rest of the design.

## State

Approved by the owner, 2026-12-23. Built in d629a254 and cefd8493; draft pull request
danielnoon/hoard#313.

- Acceptance checks: rerun by the orchestrator on cefd8493, all pass; `item-delete` also
  run against a scratch server (409, then deleted with its files, then 404).
- Scope and documentation: compared with the plan, both match.
- CI on the pushed head: waiting.
- Independent review: run on 9ea42de6..cefd8493; no defect. Its wording and test points
  are the fix round below, which is not reviewed again. `origin/main` is merged in.

## Next step

The fix round, for the implementer. No behaviour changes.

Wording that this slice made stale:

1. `hoard-server/src/lib.rs`, the drain comment ("commits, upload writes,
   write-and-publish"): name deleting an item too.
2. `server.md`, the `serve` row of the command line: the stop also waits for a delete in
   progress. The re-check under a pin ("a purge that deleted the item") and the comment
   beside it in `api/media.rs`: a purge or the delete of one item. The line on `reconcile`
   and `purge` keeping blobs named by `uploads.blob_id`: the delete of one item too.
3. Rewrap the overlong lines the slice left in `server.md` and in `InFlight`'s comment.

Tests, all in `crates/hoard-server/tests/purge.rs`:

4. A blob still named by an adopted upload's `uploads.blob_id` keeps its file and row when
   its trashed item is deleted over HTTP.
5. Two deletes of one item waiting behind one pin: one 204, one 404, one notice.
6. A stopping server waits for a delete parked at the gate: hold a pin, send the delete,
   tell the server to stop, wait for `in_flight.draining()`, drop the pin, wait for the
   server to finish; the library reopened has neither the item nor the file. Keep it
   within the normal drain deadline, with no fixed wait.
7. `an_item_a_purge_took_first_is_not_found_and_named_once`: wait for the job's ending
   event with `until_done`, not `settled`, whose poll `tooling.md` keeps for where nothing
   announces the end.
8. `notices`: a hub that ended (`None`) fails the test at once instead of looping.

Then the orchestrator pushes, reads CI and closes the slice.
