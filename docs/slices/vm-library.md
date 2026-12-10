# Slice: vm-library

- Track: view-models, milestone M1
- Design areas: [interaction.md](../design/interaction.md#a-grid) (A grid; Grids; A
  library that changes; Waiting, nothing, and trouble),
  [core.md](../design/core.md) (What lives in the core, Platform seams, Bindings,
  Listeners), [server.md](../design/server.md#grids) (Grids, Tags, Collections, Media,
  Events), [search-and-viewing.md](../design/search-and-viewing.md#browsing)
- Model: medium. The hardest decision left to the implementer is the loader: which
  ranges to ask for after each `show`, and dropping an answer made for an older
  generation (an order changed or a reload began meanwhile). This plan fixes its shape;
  the patterns are `hoard_core::shell` (a model with a notifier task and an event
  subscription) and `hoard_core::upload_queue` (a worker fed by calls).

## Goal

The core gives each app a grid view-model for any place (All, the Inbox, the Trash, a
collection, a tag, the top level of collections or of tags) that loads the place's
children and items by position with the ones on screen first, in an order kept per
place on the device, and says when the result may have changed, through one event
stream per library that every grid of it shares.

## Acceptance checks

- [x] `cargo xtask check` passes, the Android step included (the new exports compile
  into the Kotlin bindings).
- [x] Core, against a real `hoard-server` (`tests/grid.rs`, through `tests/support`):
  - a grid of All in a library of three items is `Ready` with `item_count` 3 and
    `children_count` 0, and after `show(0, 3)` its `tiles(0, 3)` are the three items
    newest added first, each with its id, kind, title (else file name), page count,
    duration where it has one, a small (256) and a large (512) thumbnail request whose
    URL is `thumbnail_request`'s, and its `sort_value` (the added date as an integer);
  - in a place of 250 items, `show(200, 20)` asks the server first for the range
    holding position 200 (seen in the requests a `Counting` client records), and
    `tiles` gives `Waiting` for a position not loaded yet;
  - a regular collection holding two collections and two items gives
    `children_count` 2, its tiles the two children (id, name, kind, item count) then
    the two items in the collection's own order, its `name`, and for a nested one its
    `path` from the top level; a tag with a child tag likewise; the top level of tags
    and of collections give children only, `item_count` 0;
  - `sortable` lists every built-in key with its `SortKind`, and a custom field with
    its key, name and kind; `own_order` is true only in a regular collection and
    `trashed_order` only in the Trash;
  - `set_order(Field { key: "title", descending: false })` reorders the tiles, and a
    grid of the same place made by a new `HoardCore` on the same store directory starts
    in that order; another place keeps its own; `Collection` outside a regular
    collection and `Trashed` outside the Trash are `GridError::OrderNotOffered`;
    `Random { seed }` gives the same order in two grids;
  - a smart collection starts in its saved sort and has no children; once a tag its
    query names is deleted, a reload fails the grid with `SavedQueryWrong`;
  - an item added by another device makes `may_have_changed` true within a second and
    leaves `item_count` as it was; `reload()` clears it and the count includes the
    item;
  - an item added through this grid's own library and device reloads the grid at once:
    `item_count` rises and `may_have_changed` stays false;
  - another device changing the title of an item already loaded updates that tile in
    place (`tiles_version` rises), without `may_have_changed`;
  - a grid of a collection that is deleted fails, on reload, with `Gone` and
    `can_retry` false; a grid whose server is stopped fails its first read with
    `NoAnswer` and `can_retry` true, and `reload()` after the server is back makes it
    `Ready`;
  - All of an empty library is `Empty { kind: Library }`, an empty Inbox
    `Empty { kind: Place }`;
  - two grids of one library open one `GET /api/events` between them, and the stream
    is closed once both grids are dropped.
- [x] Core, unit tests: the reaction to each `items_changed` (which places it can
  touch; this device's; all named items loaded; otherwise) and to `reset`; the pages a
  `show` asks for and their order; dropping the page farthest from what is shown past
  the cache's bound; the order kept per place in `kept.json`, and a `kept.json` written
  before this slice (no `orders`) still loads.

## Out of scope

- Search, its scope, the query's state, the last good result, the smart collection's
  combined query and recent searches: `vm-search`, the next slice.
- Moving the shell and sharing onto the shared stream: issue #98.
- A collection's own changes, the tag tree's and field definitions' are not announced
  (issues #75, #68, #80): the grid shows them at its next reload, and reads the fields
  for `sortable` when it is made and at each reload.
- Retrying a range that failed on a timer: it is asked for again at the next `show`
  that covers it.
- The scroll position kept between uses: the shell's `keep_last_shown`.
- The viewer: `vm-item`. Selection: M3.
- Fetching a thumbnail of the bundled library over its local socket: the request is the
  one `thumbnail_request` builds; how the GNOME app's image loader sends it is
  `gnome-grid`'s.
- A faster way to a position than an offset (issues #19, #85).
- A command in the developer client (no endpoint is added) and a Kotlin test (nothing in
  M1 draws a grid; the exports compile into the bindings).
- The app's words for each state, failure and sort key: the strings catalog, with the
  M2 slices.

## Plan

Patterns: `hoard_core::shell` (records converted from `hoard-api`, `Inner` with a
`Mutex` of the view and a version, a notifier task and `Listeners`, `poll_fn` in place
of `tokio::select!`, which the Android build lacks), `hoard_core::kept` (the per-device
file), `tests/shell.rs` with `tests/support` (a real server, `Counting`).

1. **The shared stream: `hoard_core::events::shared`** (crate-private).
   - `Streams`: a `Mutex<HashMap<(String, i64), Weak<EventStream>>>` keyed by the
     library's id and the device's id, kept in `libraries::Shared` (or wherever the
     core's shared state lives) and made with the core.
   - `Streams::subscribe(&self, core: &Core, key, client: ApiClient) -> (Arc<EventStream>,
     Subscription)`: the live stream for the key, or a new `EventStream::start`; the
     caller keeps the `Arc` for as long as it subscribes. Dropping the last `Arc` drops
     the stream, which closes it, as today. Dead `Weak`s are pruned at each call.
   - Only grids use it; the shell and sharing keep their own (issue #98).
2. **Records: `hoard_core::grid::records`**, `uniffi` types of the grid's own,
   converted from `hoard-api` in Rust; a kind or role this build does not know is
   `Other`:
   - The place is the shell's `Place`, reused.
   - `GridOrder { Field { key: String, descending: bool }, Random { seed: u32 },
     Collection, Trashed { descending: bool } }`, to and from `hoard_api::Sort`.
   - `SortField { key: String /* as the library spells it */, name: Option<String> /* a
     custom field's name; None for a built-in key, named by the app */, kind: SortKind }`;
     `SortKind { Text, Number, Date, Url, Choice, YesNo, User, Kind, Size, Duration,
     Other }`. The built-in keys' kinds: `title`, `description`, `artist`, `type` Text;
     `source` Url; `rating`, `width`, `height`, `pages` Number; `date`, `added`,
     `changed` Date; `added_by`, `changed_by` User; `kind` Kind; `size` Size;
     `duration` Duration. Every key of `hoard_api::BUILT_IN_KEYS` is listed, in that
     order, then the custom fields of `GET /api/fields` in the server's order.
   - `GridState { place: Place, name: Option<String> /* a collection's or tag's, None
     elsewhere and until read */, path: Vec<PathStep> /* ancestors from the top level,
     nearest last */, collection_kind: Option<ShellCollectionKind> /* a collection's */,
     children_count: Option<u64>, item_count: Option<u64> /* each None until known;
     Some(0) at once where the place has none */, status: GridStatus, order:
     Option<GridOrder> /* in force: the server's answer, else what was asked */,
     default_order: Option<GridOrder>, sortable: Vec<SortField>, own_order: bool,
     trashed_order: bool, may_have_changed: bool, tiles_version: u64 }`;
     `PathStep { id: i64, name: String }`.
   - `GridStatus { Loading, Ready, Empty { kind: EmptyKind }, Failed { reason:
     GridFailure, can_retry: bool } }`; `EmptyKind { Library /* All has nothing */,
     Place }`; `GridFailure { NoAnswer, Gone /* 404: the place is no more */,
     NotAllowed /* 403 */, DeviceRevoked /* 401 */, SavedQueryWrong /* a smart
     collection's invalid_query */, Refused { status: u16, detail: String }, Failed {
     detail: String } }`. `can_retry` is true for `NoAnswer` and `Failed`. `Failed`
     status is only for the read that learns the counts; a later range that fails
     leaves its tiles `Waiting`.
   - `Tile { Waiting, Child { child: GridChild }, Item { item: GridItem } }`;
     `GridChild { id: i64, name: String, kind: ChildKind /* Regular, Smart, Tag, Other
     */, item_count: Option<u64> }`; `GridItem { id: String, kind: ItemKind /* Image,
     Animation, Video, Audio, Other */, title: Option<String> /* the title, else the
     file name */, duration_ms: Option<u64>, page_count: u32, thumbnail:
     Option<Thumbnails> /* None for an item with no page */, sort_value:
     Option<SortValue> }`; `Thumbnails { small: HttpRequest /* 256 */, large:
     HttpRequest /* 512 */ }`, built with `ApiClient::thumbnail_request` (the
     `HttpRequest` record already crosses the bindings); `SortValue { Text { value:
     String }, Integer { value: i64 }, Number { value: f64 }, Yes { value: bool } }`
     from `FieldValue`.
   - `GridError { NoLibrary, OrderNotOffered, Failed { detail: String } }`, with
     `Display`, `std::error::Error`, `uniffi::Error` and `From<TaskFailed>`.
3. **The model: `hoard_core::grid::GridModel`**, exported:
   - `HoardCore::grid(&self, place: Place, utc_offset_minutes: i32) ->
     Result<Arc<GridModel>, GridError>`: for the active library (`NoLibrary` with none,
     or with no token kept), keeping that library's client and key for its life; it
     does not follow a switch (the app makes new grids). `utc_offset_minutes` is sent
     with a smart collection's items. The grid starts reading at once.
   - Foreign trait `GridListener: Send + Sync { fn on_change(&self, state: GridState)
     -> Result<(), ListenerError>; }`; `state()`, `watch(listener) -> u64`,
     `unwatch(id)` as the shell's, with its notifier task.
   - **Tiles are one space: the children first, then the items.** `show(first: u64,
     count: u64)` says which tiles are on screen; `tiles(first: u64, count: u64) ->
     Vec<Tile>` reads them from the cache, shorter than `count` past the end.
     `tiles_version` rises whenever a loaded tile changes; the app reads the tiles it
     shows again then.
   - `set_order(order) -> Result<(), GridError>`: `OrderNotOffered` for `Collection`
     outside a regular collection, `Trashed` outside the Trash, or a field key not in
     `sortable` (compared ignoring ASCII case); otherwise keeps it for the place, clears
     the tiles and reads again in it. A refusal by the server is the grid's `Failed`.
   - `reload()`: a new generation; reads the place, the fields and the shown ranges
     again with no snapshot; clears `may_have_changed`.
   - Dropping the `GridModel` stops its task and drops its share of the stream. The
     task holds the model's inner state, never the `GridModel` itself, so dropping the
     last reference from the app ends it.
4. **Reading a place.** At each generation (made, reload, order changed):
   - Collection: `collection(id)` for name, path, kind and, smart, its default order;
     Tag: `tag(id)` for name and path. Both concurrently with the fields
     (`GET /api/fields`) and the first ranges.
   - Children, where the place has them (a regular collection, a tag, the two top
     levels): `collections`/`tags` with `parent`, by pages of 100. Items, where it has
     them: `grid(GridPlace)`, `tag_items`, `collection_items` (with `utc_offset`), by
     pages of 100, the order sent as `Sort`'s text, or none for the place's default.
   - Each list's first read (whichever page `show` asked for first) learns its count and
     its snapshot (`until`), sent with every later page of that generation. Until the
     children's count is known, `show` reads the children's first page and the items'
     first page, and maps the tiles once it is known.
   - `show` asks for the pages covering the tiles on screen, then one page either side;
     a newer `show` replaces what is still queued; at most two reads are in flight. A
     page already loaded or in flight for this generation is not asked for again.
   - Every answer carries its generation and is dropped if the generation has moved
     on. On a reload the old tiles stay shown until the new first read answers; then
     the old pages outside the shown range are dropped and those inside stay until
     their new page replaces them, so what is on screen keeps its place.
   - The cache holds at most 40 pages of items; past that the page farthest from the
     last `show` is dropped (its tiles are `Waiting` again).
5. **What may have changed.** Each grid subscribes through `Streams` when it is made:
   - `items_changed` touches All, a collection, a tag and the two top levels when its
     `places` hold `all` or a place this build does not know; the Inbox for `inbox`;
     the Trash for `trash`. One that does not touch the place is ignored.
   - One made by this device (its `device` is the grid's device id) reloads at once,
     keeping what is on screen in place.
   - Another's, or the server's own (`device` null), whose items are all loaded in this
     generation: the pages holding them are read again with the same snapshot, so they
     change in place.
   - Any other that touches the place, and `reset`, set `may_have_changed`.
   - Write the decision as a pure function, unit-tested.
6. **Kept: the order per place.** `kept::Library` gains `#[serde(default)] orders:
   BTreeMap<String, String>`: the place as `all`, `inbox`, `trash`, `collections`,
   `tags`, `collection:<id>`, `tag:<id>`, and the order as `Sort`'s text. Written at
   `set_order`; read when a grid is made. No new version.
7. **Docs.** core.md: `grid()` and the `GridModel` in Bindings (the shape of
   `GridState`, `Tile`, the loader's rules, what may have changed), the orders in
   `kept.json` under Platform seams, the module in What lives in the core.

## Decisions made here

- `vm-search` is split from `vm-library` as the track's second slice (owner,
  2026-12-10): `docs/ROADMAP.md`, `interaction.md`'s cut of the view-model slices,
  `android-screens.md`.
- The grids of a library share one event stream; the shell and sharing keep theirs
  until issue #98 (owner, 2026-12-10): `core.md`, Listeners.
- A grid's state is small with a tiles counter, and the app reads the tiles it shows
  (owner, 2026-12-10): `core.md`, Listeners.
- A search's order lasts for that search and is not kept (owner, 2026-12-10):
  `interaction.md`, Grids. For `vm-search`.
- A search in a smart collection combines the saved query with the typed one; the Trash
  offers no search until it has a key (owner, 2026-12-10): `interaction.md`, Search. For
  `vm-search`.

## State

Approved by the owner, 2026-12-10. Built and checked: the shared stream
(`events::shared`), the grid module (`grid/records.rs`, `grid/data.rs` with the pure
loader rules and their unit tests, `grid/mod.rs` with the model), `HoardCore::grid`, the
kept orders, `tests/grid.rs` (twelve tests) and core.md. `cargo xtask check` passed,
Android included.

Finishing (orchestrator, 2026-12-10): step 3 (scope) done: every changed file is the
plan's, `grid/data.rs` being its loader split out for unit tests and `Counting.urls` the
test support the second acceptance check needs. Step 4 (docs) done: core.md matches the
code. Steps 1 and 2 done: `cargo xtask check` passed on its second run (the first failed only
in `sharing.rs` `the_switch_and_the_code_follow_each_other`, issue #97, untouched here);
`tests/grid.rs` twelve passed, and the unit tests of `grid::data`, `grid::records`,
`kept` and `events::shared` passed, each acceptance check ticked from them. Step 5, the
review on Opus, ran once (2026-12-10). Its findings, sorted:

- Fixed now (defects, sent to the implementer, listed under Next step): 1 an empty or
  short later page; 2 a refresh lost to a children answer; 3 a refresh that moves
  tiles; 4 `Collection` accepted before a collection's kind is read; 5 own-device
  notices restarting the generation without end; 6 reads outliving the model; 7
  eviction of pages still wanted; 8 a unit test for `reset`.
- Filed as issues at close: a kept order the place no longer accepts fails it at every
  open (fall back to the default); `kept.json` keeps the orders of deleted places;
  `set_order` reads the place and fields again.
- Dropped: a custom field refused by `set_order` until the fields are read is the rule
  "offered is what `sortable` lists", as for every other order.


## Next step

The implementer fixes these review findings, test-first, each with a unit test in
`grid/data/tests.rs` (or `tests/grid.rs` where only a server shows it), then runs
`cargo xtask check` and brings core.md to the code:

1. **A later page past a shrunken count, or short.** In `Data::answered`
   (`grid/mod.rs`), an answer whose `total` differs from the list's learned total
   (outside the first read) sets `may_have_changed`; an empty later page is put in
   `failed` whatever its total, so it is asked again only at the next `show`. Nothing
   asks for one page in a loop.
2. **A refresh lost to a children answer.** `self.refresh.remove(&page)` runs only for
   an items answer: check `kind == ListKind::Items` first.
3. **A refresh that moves tiles.** interaction.md, "A library that changes": what is on
   screen moves only when the user reloads. A refreshed page is applied in place only
   when its answer's `total` equals the list's and its item ids are the stored page's,
   in the same order; otherwise nothing of it is stored and `may_have_changed` is set.
   So a title or thumbnail changes in place, and an item that left or moved gives the
   pill.
4. **`Collection` before the kind is known.** `set_order(Collection)` is offered only
   when `own_order` is true (a regular collection whose kind has been read); before
   that it is `OrderNotOffered`, as a custom field is before the fields are read.
5. **Own-device notices during a reload.** A `ReloadNow` while the current
   generation's lists have not learned their counts starts no new generation: it marks
   one more reload, begun once the first read answers (or fails). A burst of notices
   costs one reload in flight and one after it, as the shell does with the Inbox's
   count. Reads of an old generation still in flight count toward the two-in-flight
   limit until they answer, or the limit is documented as per generation; choose the
   first if it is a small change.
6. **Reads outliving the model.** Dropping the `GridModel` sets a stopped flag on
   `Inner` (or the jobs hold a `Weak<Inner>`); an answer arriving after it stores
   nothing and starts no read, so core.md's "Dropping the model stops its tasks" is
   true. Test: drop a grid with a read in flight; no further request is made after it
   answers (a `Counting` client in `tests/grid.rs`, or a unit test of the flag).
7. **Eviction of pages still wanted.** `evict` never drops a page that `plan` would
   ask for at the last `show` (the shown pages and their neighbours); the bound of 40
   applies to the others. A `show` wider than the bound then holds what it shows. Make
   core.md say where eviction measures from.
8. **`reset`** is decided by the pure `react` (or a function beside it) and
   unit-tested.
