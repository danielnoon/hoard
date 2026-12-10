# Slice: vm-item

- Track: view-models, milestone M1
- Design areas: [interaction.md](../design/interaction.md#the-viewer) (The viewer;
  Viewer and details; A library that changes), [core.md](../design/core.md) (Bindings,
  Listeners), [server.md](../design/server.md#items) (Items, Media, Events),
  [gnome-screens.md](../design/gnome-screens.md#details) and
  [android-screens.md](../design/android-screens.md#details) (what the details and the
  viewer's states show)
- Model: medium. The hardest decision left to the implementer is following the grid:
  a position whose tile is not loaded yet, and a step to the next item while the
  current one's read is out; this plan fixes the shape, and the patterns are the grid's
  generations and its `stopped` flag.

## Goal

The core gives each app a viewer of the current item of a grid, or of one item by its
id: what to show at once from the grid, then where its file loads from (address and
headers), its type's name, size and attachments, and its details (title, description,
tags and collections with their paths, fields with their values, the files), stepping
through the grid's items by position and telling when the item is gone.

## Acceptance checks

- [x] `cargo xtask check` passes, the Android step and the OpenAPI document included.
- [x] Server (`crates/hoard-server/tests/items.rs`): `GET /api/items/{id}` answers each
  tag with its `path` from the root and each collection with its `path` from the top
  level (ancestors, nearest last), and `added_by_name` and `changed_by_name` beside
  `added_by` and `changed_by` (null once the user is removed); the API version is
  unchanged.
- [x] Core, against a real `hoard-server` (`tests/viewer.rs`):
  - `GridModel::open(tile)` on the second item of All (three items) is at once a viewer
    whose current item has the tile's id, kind, title and thumbnails, `position` 1 of
    `count` 3, with `previous` and `next` both possible; it becomes `Ready` with the file
    (the request `file_request` builds for the first page's default version, its media
    type, the type's name such as `PNG`, size, width and height) and the details;
  - `next()`, `previous()` and `go(position)` move through the grid's items, across
    kinds, and the state says where it is and whether a previous or a next exists; the
    viewer reports the tile to scroll the grid to;
  - opened at a position whose tile is not loaded (250 items, before any `show` covers
    it), it asks the grid for it and becomes `Ready` with that item;
  - in a collection with children, positions count the items only, and the tile it
    reports is after the children;
  - the details give the title and description, each tag and collection with its id,
    name and path, each custom field with its name and its value typed by the field's
    type, the built-in fields that have a value (artist, source, rating, the date, added
    and changed with the user's name), and the files: kind, type name, size, dimensions,
    length, and how many pages, versions and attachments;
  - `HoardCore::viewer(item_id)` shows one item with no position and no previous or
    next;
  - an item changed by another device while shown has its details read again in place;
    an item trashed or deleted while shown is `Gone`, and `next()` still moves on;
  - a viewer whose server is stopped fails with `NoAnswer` and `can_retry`, and
    `retry()` after it is back makes it `Ready`.
- [x] Core, unit tests: the type's name from a media type, then from a file name's
  extension; the conversion of an `Item` with subtitles and a cover attachment into the
  viewer's file and attachments; each built-in and custom field into its typed value.

## Out of scope

- Playback, zoom, fullscreen and whether the details are open: the platform's and the
  app's ([interaction.md](../design/interaction.md#the-viewer)).
- Whether this device can decode a file: the platform's decoder, not the core.
- Editing anything in the details (M3), the paged viewer of a several-page item and a
  version switcher (M3), slideshows (M3).
- Paths of the tags and collections in a grid's folder tiles: the grid has its own path.
- A user's name anywhere but the item's answer (`GET /api/users` stays `administer`).
- A command in the developer client beyond what `hoard-dev item` already prints; a
  Kotlin test.

## Plan

Patterns: `hoard_core::grid` (records converted from `hoard-api`, `Inner` with its
`stopped` flag and notifier, `Streams` for the event stream, `tests/grid.rs` with
`tests/support`); `hoard-server`'s item read and its tests.

1. **The server's item** (`hoard-api` `Item`, `hoard-server` `items::find`), additive so
   the API version stays 1:
   - `tags: Vec<ItemTag>`, `ItemTag { id, name, path: Vec<TagRef> }`;
     `collections: Vec<ItemCollection>`, `ItemCollection { id, name, path:
     Vec<CollectionRef> }`: the same order as now, the path as `GET /api/tags/{id}` and
     `GET /api/collections/{id}` give it. `PATCH /api/items/{id}/tags` still answers
     `TagRef`s.
   - `added_by_name: Option<String>`, `changed_by_name: Option<String>`: the user's name,
     null once the user is removed.
   - Regenerate the OpenAPI document; server.md's Items section says it.
2. **Records: `hoard_core::viewer::records`**, the viewer's own:
   - `ViewerState { position: Option<u64> /* among the grid's items; None for one item
     */, count: Option<u64>, tile: Option<u64> /* the grid's tile to scroll to */,
     has_previous: bool, has_next: bool, item: Option<ViewerItem>, status: ViewerStatus,
     details: Option<Details> }`.
   - `ViewerItem { id: String, kind: ItemKind, title: Option<String>, thumbnail:
     Option<Thumbnails> /* the grid's, shown at once */, file: Option<ViewerFile>,
     subtitles: Vec<ViewerAttachment>, cover: Option<ViewerAttachment> }` (the grid's
     `ItemKind` and `Thumbnails` reused); `ViewerFile { request: HttpRequest, file_name:
     Option<String>, media_type: Option<String>, type_name: Option<String>, size: u64,
     width: Option<u32>, height: Option<u32>, duration_ms: Option<u64> }`;
     `ViewerAttachment { request: HttpRequest, file_name: Option<String>, media_type:
     Option<String> }`.
   - `ViewerStatus { Loading, Ready, Failed { reason: GridFailure, can_retry: bool },
     Gone }` (the grid's `GridFailure` reused).
   - `Details { title, description: Option<String>, tags: Vec<DetailsTag>, collections:
     Vec<DetailsCollection>, fields: Vec<DetailsField>, files: DetailsFiles }`;
     `DetailsTag { id: i64, name: String, path: Vec<PathStep> }`; `DetailsCollection`
     likewise; `DetailsField { key: String, name: Option<String> /* a custom field's;
     None for a built-in key */, value: DetailsValue }`; `DetailsValue { Text { value },
     Url { value }, Number { value: f64 }, Rating { value: u8 }, Date { ms: i64 },
     YesNo { value: bool }, Choice { name }, Moment { ms: i64, by: Option<String> } }`
     (`added` and `changed` are `Moment`s; `date`, the content's, is `Date`; a custom
     field's value is typed by `GET /api/fields`, read once per viewer and again when a
     key is not found); `DetailsFiles { kind: ItemKind, type_name: Option<String>, size,
     width, height, duration_ms, pages: u32, versions: u32 /* all pages' */, attachments:
     u32 }`.
   - The type's name: a table of the media types the probe knows (PNG, JPEG, GIF, WebP,
     AVIF, HEIC, MP4, WebM, Matroska, QuickTime, MP3, FLAC, Ogg, WAV, Opus, PDF, ...),
     else the file name's extension in capitals, else none.
   - `ViewerError { NoLibrary, Failed { detail } }`.
3. **The model: `hoard_core::viewer::ItemViewer`**, exported:
   - `GridModel::open(tile: u64) -> Arc<ItemViewer>` for a grid's item tile (a tile
     that is a child, or past the end, opens at the first item at or after it);
     `HoardCore::viewer(item: String) -> Result<Arc<ItemViewer>, ViewerError>` for one
     item.
   - `state()`, `watch(ViewerListener) -> u64`, `unwatch(id)`, the grid's notifier.
   - `next()`, `previous()`, `go(position)`, `retry()`.
   - Following the grid: the viewer holds the grid's inner state (not the
     `GridModel`), reads the tile at its position, and when it is `Waiting` asks the
     grid to show it (one tile, which also loads its page's neighbours) and waits for
     the grid's next change. The current item comes from the tile at once; then `GET
     /api/items/{id}` gives the file, attachments and details. Each step counts, and an
     answer for an earlier step is dropped. The grid's `show` is left to the app: the
     viewer's own asks do not replace what the app shows.
   - What may have changed: the viewer subscribes through `Streams`; an
     `items_changed` naming the current item reads it again (the details change in
     place); a 404, or an item now in the Trash when the grid is not the Trash, is
     `Gone`. Other notices are the grid's.
   - Dropping the viewer stops its reads, as the grid's `stopped` does.
4. **Docs.** core.md: the viewer in Bindings; server.md: the item's answer.

## Decisions made here

- The item's answer names its tags' and collections' paths and the users who added and
  last changed it, so a details pane needs one request (owner, 2026-12-10): server.md,
  Items.

## State

Approved by the owner, 2026-12-10. Built and checked: the server's item (tag and
collection paths, user names, OpenAPI regenerated), the viewer view-model
(`hoard_core::viewer`, with the grid's `viewing` tile, `GridModel::open`,
`HoardCore::viewer`), their tests (`items.rs`, `tests/viewer.rs`, unit tests), core.md and
server.md. `cargo xtask check` passes.

Finishing (orchestrator, 2026-12-10): steps 1 and 2: `cargo xtask check` passed on its
first run; `tests/viewer.rs` (8), `hoard-server` `tests/items.rs`
`an_item_names_its_tags_and_collections_with_their_paths_and_its_users`, the
`viewer::tests` unit tests and `tests/grid.rs` (23) passed, each acceptance check
ticked from them. Step 3: every changed file is the plan's; the grid's `viewing` tile,
version channel and `Inner::reload`, `ViewerError::NotAnItem`, `Harness::add_item_of`
and the two tests the item's new shape touched are what the slice needed. Step 4:
core.md and server.md describe the viewer and the item. Step 5, the review on Opus, ran
once (2026-12-10): nine findings are sent to the implementer under Next step; filed as an
issue: a thumbnail stays the grid tile's after the item is read again. Dropped: the
unused `ViewerError::Failed` is the plan's own variant, and `NotAnItem` is documented.

## Next step

The review's nine fixes are built and `cargo xtask check` is being run. The orchestrator
checks them, then closes the slice.
