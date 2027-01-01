# Slice: vm-tag-lists

- Track: core-tags, milestone M3
- Design areas: [core.md, Tags](../design/core.md#tags), [interaction.md, Tags (M3)](../design/interaction.md#tags-m3)
- Issues taken: none
- Model: medium; hardest decision left: none in the design, the task's loop follows `shell::session`

## Goal

An app can hold a tag's children, the top level or a search of tags as a list the core
reads whole and keeps current, and knows whether its user may manage tags and arrange
collections.

## Acceptance checks

Each test is against a real `hoard-server`, in `crates/hoard-core/tests/tag_lists.rs`,
unless it says otherwise.

- [x] A list of the top level, and one of a tag's children, become `Ready` with every row
  in the library's order: name, aliases, `item_count` (a tag beneath counted),
  `has_children`, an empty `path` and no `matched_alias`.
- [x] A list of more than 500 tags is read whole, in pages of one snapshot (the requests
  show `offset=500` with an `until`), and the listener is told `Ready` only once it is.
- [x] A search finds tags anywhere in the tree by name and by alias, each with its path,
  and `matched_alias` only where the alias matched and the name did not. Blank text, and
  text over 128 characters, are `Ready` with no rows.
- [x] A tag made, renamed, moved and deleted by another client reaches a list with no call
  to `reload`, and the state stays `Ready` meanwhile.
- [x] Notices that come while a read is out cost one read more, not one each.
- [x] Tagging an item reads nothing again; `reload` then brings the new count.
- [x] A first read that gets no answer is `Failed { NoAnswer }` with no rows; `reload` takes
  it to `Reading`, then `Ready`. A later read that fails leaves the rows as they were and
  says `Failed`.
- [x] A list whose parent is deleted becomes `Failed { Gone }` with no rows.
- [x] A list reads again when the event stream connects again, so that what changed
  meanwhile is in it.
- [x] Dropping the list stops it: its share of the stream is let go.
- [x] `tag_list` and `tag_search` with no library are `ShellError::NoLibrary`.
- [x] `Abilities` has `manage_tags` and `arrange_collections`: unit test over
  `Abilities::of`, and the admin's and viewer's in `tests/shell.rs`.
- [x] `hoard-dev tags --text` prints the tags a text finds. It was built by `manage-tags`:
  nothing to build; shown by its `--help` and the client test that covers `text`.

## Out of scope

- The commands on a tag: `vm-tag-commands`.
- The time of a top level of 10,000 tags at 1,000,000 items: issue #452.
- Waiting for typing to pause: the app's, which drops the list for the text replaced.
- Trying a failed read again by a timer: the app offers Try Again (`reload`), and a
  connection reads again.
- The page, its tree and its place in Back: `gnome-tag-manager`.

## Plan

1. **Abilities** (`crates/hoard-core/src/shell/records.rs`): `manage_tags`
   (`Capability::ManageTags`) and `arrange_collections`
   (`Capability::ArrangeCollections`), at the end of the record, in `none()` and `of()`.
   Every literal of the record gains both, false or as its neighbours are: in
   `hoard-gnome` (`item_states.rs`, `sidebar.rs`, `window.rs`, `viewer/details.rs`,
   `viewer/shown.rs`, `grid/view.rs`), `tests/shell.rs`, and the Android tests
   `PlaybackTest.kt`, `AboutTest.kt`, `SettingsTest.kt` (`manageTags`,
   `arrangeCollections`).
2. **The list**, a new module `crates/hoard-core/src/shell/tag_lists.rs`:

   ```rust
   #[derive(uniffi::Record)] pub struct TagRow {
       pub id: i64, pub name: String, pub aliases: Vec<String>, pub item_count: u64,
       pub has_children: bool, pub path: Vec<PathStep>, pub matched_alias: Option<String>,
   }
   #[derive(uniffi::Enum)] pub enum TagListState {
       Reading, Ready, Failed { reason: GridFailure },
   }
   #[uniffi::export(foreign)] pub trait TagListListener: Send + Sync {
       /// The state or the rows changed.
       fn on_change(&self, state: TagListState) -> Result<(), ListenerError>;
   }
   #[derive(uniffi::Object)] pub struct TagList { /* its task, its shared data */ }
   #[uniffi::export] impl TagList {
       pub fn state(&self) -> TagListState;
       pub fn rows(&self) -> Vec<TagRow>;
       pub fn reload(&self);
   }
   #[uniffi::export] impl ShellModel {
       pub fn tag_list(&self, parent: Option<i64>, listener: Arc<dyn TagListListener>)
           -> Result<Arc<TagList>, ShellError>;
       pub fn tag_search(&self, text: String, listener: Arc<dyn TagListListener>)
           -> Result<Arc<TagList>, ShellError>;
   }
   ```

   Re-exported from `shell`. `PathStep` and `GridFailure` are `crate::grid`'s.
3. **Its task** follows `shell::session` in `shell/mod.rs`: subscribed through
   `shared.streams.subscribe`, it takes every update that is ready before it reads, so a
   burst costs one read in flight and one after it. It wants a read at the start, at
   `Connection::Connected`, `ServerEvent::Reset`, `TagsChanged` and `MeChanged` (the
   counts are of the items this device sees), and at `reload`. `ItemsChanged` asks
   nothing. When the stream ends for good, `reload` still works. Without tokio's
   `select!`, which the Android build leaves out: `poll_fn`, as `step` has it. `reload`
   wakes the task by a `Notify` or a `watch`, and is not lost while a read is out. One
   task reads and tells the listener, so calls come one at a time, with no lock held.
4. **A read**: `client.tags` with `limit` 500 and the `until` of the first page, page
   after page until `total` or an empty page, as `top_level_collections`; a tag that a
   shift of positions shows twice is kept once. The list keeps its library and client for
   its life, as a grid does.
5. **State**: `Reading` until rows are first read, and again when a list that never had
   rows is read after a failure. A read over rows there are leaves the state until it
   answers. A failure keeps the rows, but `Gone` empties them. A search of text over 128
   characters, trimmed and counted as the server counts it, is an empty list with nothing
   sent; every 400 is a failure, as a library too old to search tags answers. The listener is told
   when the state or the rows differ from what it was last told, and is dropped when it
   returns an error.
6. **Tests**: `tests/tag_lists.rs`, on `support::{Harness, Counting}` and its gate, as
   `tests/collections.rs` uses them. Write them first. No fixed waits: wait on the
   listener's calls. For "nothing was read" use a request answered afterwards, as
   `Desktop::settled` does.
7. **Documents**: in core.md's Tags, the status line and **The lists** as built, and
   "`Abilities` are eight booleans" under Bindings; `LoadFailure` in core.md's Library
   settings becomes `GridFailure`, since no such type was made.

## Decisions made here

- The tag manager's place in Back is the app's, which keeps the history; the core adds
  nothing for it. core.md, interaction.md. (Owner, 2027-01-01.)

## State

Built, 2027-01-01 (fe0ddf14). Step 1 of `finish-slice`: every check shown by
`cargo test -p hoard-core --test tag_lists` (11 passed), `--test shell` and
`capabilities_make_the_abilities`; no client test sent `text` before, the search test now
does. Step 2: CI runs on fe0ddf14. Step 3: done; the one file the plan does not list is a
test's literal of `Abilities` in `hoard-gnome`'s `place_row.rs`. Step 4: done, with
decision 0214. Step 5: the review has run (Opus, on fe0ddf14); findings 1 to 4
are open, below. Its fifth (a read that fails the same way over rows there are is not told
again) is dropped: GNOME offers Try Again only where no rows are shown, and there
`Reading` is told between.

## Next step

Fix, in `shell/tag_lists.rs`, `tests/tag_lists.rs` and core.md's Tags:

1. **Defect.** `Reader::read` takes every 400 of a search for a text too long. A library of
   v0.2.0 has the same API version, knows no `text` and answers 400 too, so a search there
   says that nothing matches; and a text of 65 KB fails before the server sees it. Do as
   step 5 of the plan now says. Test both: too long is `Ready` with no rows and no
   request, and a 400 is `Failed { Refused { status: 400 } }`.
2. **Missing test.** A switch of this device's sensitive items (`change_this_device`)
   reads the list again: the count of a tag on a sensitive item changes with no `reload`.
3. **Test that can fail by timing.** `a_failed_read_is_said_and_keeps_the_rows` compares
   every state told after waiting on the list's own state, which is set before the
   listener is called. Wait on what was told.
4. **Missing test.** `Connected` alone: the restarted server of
   `a_list_is_read_again_when_the_stream_connects_again` sends a `reset` too. A list whose
   first read fails while the stream is not open yet (`GatedClient::hold_opens`) is read,
   with no `reload`, once it opens.
