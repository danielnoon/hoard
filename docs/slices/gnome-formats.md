# Slice: gnome-formats

- Track: formats-clients, milestone M2
- Design areas: [gnome-screens.md](../design/gnome-screens.md) (The tile's menu, The two
  menus, Details, States, Progress, When a batch has finished),
  [gnome.md](../design/gnome.md#images), [core.md](../design/core.md) (the grid's items),
  [server.md](../design/server.md) (the grid's answer)
- Issues taken: #244
- Model: medium; the hardest decision left is how the viewer's and the tile's menus gain
  an entry that is there for some items only, for which the state section is the pattern

## Goal

The GNOME app offers and describes the original of an item the library converted, says why
a file was refused, how far a conversion is and how many files a folder's walk skipped, and
has no page or icon left for a file that is not media.

## Acceptance checks

- [ ] `GET /api/items` (and a search) gives each item `has_original`: true for one whose
      first page has an original, false for one added in the set. A server test converts a
      file and reads both.
- [ ] The core's `GridItem` carries `has_original`; `crates/hoard-api/openapi.json` is
      regenerated.
- [ ] The tile's menu has Open Original in Another App… right under Open in Another App…
      when the tile's item has an original, and not otherwise (unit test on the menu model).
- [ ] The viewer's item menu has it in the same place for the same items, and an item
      without an original shows no such entry, greyed or not.
- [ ] The original and the file Hoard shows are fetched to different paths even when both
      have the same name, and fetching or cancelling one leaves the other alone (unit tests
      in `originals.rs`).
- [ ] The details' File section has Original, "JPEG XL, 3.1 MB", after Size and Length, for
      an item with an original, the size alone when its type has no name, and no such row
      otherwise (unit test on `file_rows`).
- [ ] A refused row reads "Couldn't be added: Hoard takes pictures, video and sound" or
      "Couldn't be added: the library couldn't read or convert it", with no Try Again.
- [ ] A row being converted reads "Converting, 40 %" from the conversion's progress, and
      "Processing" while there is none.
- [ ] The foot's dimmed line and the closing toast say how many files were skipped, in the
      words of gnome-screens.md's Progress and When a batch has finished; a folder with
      nothing to add gets its toast, with no Show.
- [ ] The notification of a batch's end says how many files were skipped, in the words of
      When a batch has finished (unit test on `notification`).
- [ ] A client reads a grid item from a server that does not send `has_original`, as false
      (unit test in `hoard-api`).
- [ ] A launch that fails shows "Couldn't open the file"; closing the chooser shows nothing
      (#244). By reading the code: the launch cannot be driven in a test.
- [ ] `Page::OtherKind`, `type_icon` and the string `viewer_file_kind_and_size` are gone,
      and nothing in `crates/hoard-gnome/src/grid` or `viewer` names
      `text-x-generic-symbolic`.

## Out of scope

- Anything Android shows of this: `android-formats`. Its Kotlin tests that build a
  `GridItem` get the new field here, since they would not compile without it.
- Playing animations: `gnome-animations`.
- `ItemKind::Other` in the core stays: it is what a kind from a newer library becomes.
- Copying the original: Copy copies what Hoard shows, by design.
- A list of which files were skipped.

## Plan

1. **Server and API.** `hoard_api::GridItem` gains `has_original: bool` ("Whether the first
   page keeps the file as it was added beside its conversion"). `items/grid.rs`: the
   prepared `first` query also selects `EXISTS (SELECT 1 FROM versions AS original WHERE
   original.page_id = pages.id AND original.is_original = 1)`; false for an item with no
   page. Test first, in `crates/hoard-server/tests/convert.rs`, on a file that suite already
   converts and one already in the set. `cargo xtask openapi`. Say it in server.md where the
   grid's answer is described.
2. **Core.** `grid::GridItem` gains `has_original: bool`, from `from_api`. Fix every place
   that builds one: the tests in `grid/data`, `grid/departed`, `hoard-gnome`'s `layout.rs`
   and `tile_menu.rs`, and Android's `TilesTest.kt` and `ViewOptionsTest.kt`. core.md's list
   of the grid item's fields says it.
3. **Fetching.** In `originals.rs` a `Which { Shown, Original }` joins the item's id in the
   key of `running`, and in `get` and `cancel`. `Shown` keeps its path; `Original` is
   `<item id>/original/<file name>`. `get` takes what both `ViewerFile` and `ViewerOriginal`
   have: the request, the file name, the media type and the size.
4. **The action.** `item_actions.rs`: `Verb::OpenOriginalWith`. The private `original()`
   (which fetches the shown file; rename it) takes a `Which`; an item read by its id that
   turns out to have no original ends as a file that could not be had. A failed launch
   adds the toast `could_not_open_file`, "Couldn't open the file".
5. **The menus.** `tile_menu::item(offered, has_original)`, with the action
   `tile.open-original`; `Target::Item` or the tile read in `open_menu` supplies the flag.
   In the viewer, `viewer.open-original` with `hidden-when` `action-disabled`, as
   `state_section` does, enabled in `update_item_actions` when the item has an original.
6. **Details.** `file_rows` adds Original after Length (`details_original`, "Original"),
   its value `details_pair(type name, size)`.
7. **The upload list.** `progress.rs`: `reason` gives `NotMedia` `add_reason_not_media`
   ("Hoard takes pictures, video and sound") and `NotConvertible`
   `add_reason_not_convertible` ("the library couldn't read or convert it");
   `Processing { conversion: Some }` reads `row_converting` ("Converting, {percent} %",
   whole percent rounded down, held to 0 to 100, "Processing" when the total is 0).
   `indicator`'s detail and `toast` take `passed_over` into account; `toast` also says
   whether the toast has Show, and `application.rs` adds a plain toast when it has none.
   Cases of `toast`: added and skipped; already in the library and skipped ("Already in the
   library, 5 files skipped"); skipped and nothing else, with no Show; failed and skipped with nothing added ("5
   files skipped: …", as when nothing failed); cancelled with nothing added, none.
   Change the existing tables of cases in the tests.
8. **What is not media.** Remove `Page::OtherKind`, `type_icon` and
   `viewer_file_kind_and_size`. An item of `ItemKind::Other` shows the Can't Show This Image
   page, with its Open in Another App… button, and its tile without a thumbnail the icon
   `image-missing-symbolic`; `viewer_kind_file` stays, as the word for it and for a file
   with no name in the toast. Bring States in gnome-screens.md in line.
9. **Strings** go in `strings/catalog.toml`, in the catalog's own way (sentence case, with
   `label` and `dialog` where the shared entry has them); then `cargo xtask strings`.
   `details_original` and `open_original_in_another_app` are worded for both apps.
10. **Design files.** gnome-screens.md: remove each "Built by `gnome-formats`" and say what
    was built, in The tile's menu's "Built" and Progress; gnome.md's Images: the original's
    path.

## Decisions made here

- Files skipped by a folder's walk are said in the foot while adding and in the closing
  toast (owner, 2026-12-24, over a line that stays until the list is opened):
  gnome-screens.md, Progress and When a batch has finished.
- The desktop notification says skipped files too, the case of nothing but skipped files
  included (owner, 2026-12-24, after the review, over a toast in the window whether or not
  it is active): gnome-screens.md, When a batch has finished.
- #244 is taken (owner, 2026-12-24): gnome-screens.md, The tile's menu.

## State

Approved by the owner, 2026-12-24. Steps 1 to 10 are built. Passed on 2026-12-24:
`hoard-gnome` tests, the grid tests of `hoard-core` and `hoard-server`, the new server test
in `convert.rs`, clippy for the four crates. Not run: Android's tests (CI), and the app
itself was not driven.

## Next step

The review's round of fixes, for the implementer:

1. `hoard_api::GridItem.has_original` gets `#[serde(default)]` and the sentence
   `Version.original` has ("False from a server that answered before it was added"), with a
   test that parses a grid item without it. Regenerate `openapi.json`.
2. `progress::notification` says skipped files, as gnome-screens.md's When a batch has
   finished now words it, for each case: added; added and failed; failed alone; already in
   the library; skipped alone (no button: change its return type as that needs, and
   `application.rs` with it); cancelled with nothing added, none.
3. gnome-screens.md and `toast` disagree on two held, one failed and five skipped: the
   library held something, so by the document there is no "5 files skipped: ..." toast.
   Make it "5 files skipped: ..." there too, and word the document for it: that toast shows
   whenever nothing was added, the batch was not cancelled and the "Already in the library"
   toast does not apply.
4. `originals::extension_of` gets the media types of the convertible formats
   (server.md's Formats, and the names `probe.rs` gives them), with a test.
5. Rename the test `an_item_of_another_kind_shows_the_generic_file_icon` to what it now
   asserts; the note of `viewer_kind_file` in the catalog names its two uses (the header's
   title, and the toast of a slow fetch) and no other.
6. Tests: `item_actions::source` picks the original's request for `Which::Original` and
   gives none without one; the enabling rule of `viewer.open-original` as a plain function
   if that is a small change, else say so.
