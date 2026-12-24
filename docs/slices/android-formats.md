# Slice: android-formats

- Track: formats-clients, milestone M2
- Design areas: [android-screens.md](../design/android-screens.md) (Open in another app,
  Details, The viewer's states, Tiles, Icons)
- Issues taken: #339
- Model: medium; the hardest decision left is waiting for a request with the token without
  a race against cancel, for which `PlaybackFiles.fileFor` is the pattern

## Goal

On the phone, a converted item's original can be opened in another app and its format and
size read in the details, and nothing is left of the page and icon for a file that is not
media.

## Acceptance checks

- [ ] The viewer's menu has Open original in another app under Open in another app for an
      item with an original, and does not have it for any other (unit test on the rule).
- [ ] It fetches the original's own request, name, size and type, and offers it with them;
      the shown file and the original of one item are kept apart in the cache even under
      the same name and size (unit tests).
- [ ] What is given to Android holds the file's `content:` address, its type and the read
      grant, and neither the token nor the library's address (by reading `offer`; the
      request never reaches `OpenOutcome.Offer`).
- [ ] The details' File section has Original after Size and Length: "JPEG XL, 3.1 MB", or
      the size alone when the type has no name; no row without an original (unit tests).
- [ ] `ItemKind.OTHER` shows Can't show this image with Open in another app, and
      `broken_image` on its tile (unit tests). `ViewerPage.OtherKind`, `KindIcon.File`,
      `draft.xml` and the string `viewer_kind_and_size` are gone (search).
- [ ] #339: Open in another app, for either file, pressed while the core has no address in
      use waits under its dialog for the request with the token, up to 10 seconds, then
      fetches it; no request without the token is sent. With none in that time it says No
      answer. Cancel ends the wait (unit tests, with the bound passed in).
- [ ] CI passes on the head.

## Out of scope

- The Android build configuration, signing and keep rules (track `android-release`).
- An original in a tile's menu: Android's tiles have no menu in M2.
- `ItemKind.OTHER` itself and its name in the details (`details_kind_other`): the API still
  has the kind, so a `when` over it needs an answer.
- Originals of pages after the first: the core gives the first page's only.

## Plan

1. **`OpenElsewhere.kt`.** `enum class Which { Shown, Original }`. `place`, `cached` and
   `fetch` take it: `Shown` stays `open/<item id>/<file name>`, `Original` is
   `open/<item id>/original/<file name>` (as GNOME's `originals.rs`). `OpenInAnotherApp.open`
   takes `which` and, in place of `request: HttpRequest`, `request: suspend () ->
   HttpRequest?`, called inside the job after the cache was looked at and the dialog is up;
   null ends in `Failed(NoAnswer)`.
2. **`ViewerViewModel.kt`.** `openInAnotherApp(which: Which = Which.Shown)`. The views are
   also kept in a `MutableStateFlow<ViewerView?>` set wherever `view` is, and the request
   supplier waits on it for the same item's file of that `which` with an authorization
   header, under `withTimeoutOrNull` of a constructor parameter (default 10 seconds).
   A flow of the model's and not of one `ViewerLogic`, because `followGrids` replaces that.
3. **`ViewerScreen.kt`.** The second `DropdownMenuItem`, with
   `R.string.open_original_in_another_app`, pausing the player as the first does. Its
   presence comes from a small function in `ViewerLogic.kt` that a host test calls.
4. **`Details.kt`, `DetailsPanel.kt`.** `DetailsLabel.Original` (`R.string.details_original`)
   in `fileRows` after Length, before Pages; type and size joined as the Kind row joins its
   two (`details_kind_and_type`), or a string of its own if that one's note does not fit.
5. **Removals.** `ViewerPage.OtherKind` (an `OTHER` item with a file is
   `CannotDecode(typeName)`), its page and `KindSquare`'s icon (`broken_image`);
   `KindIcon.File` becomes `KindIcon.Missing`, `broken_image`; `draft.xml`;
   `viewer_kind_and_size` in `strings/catalog.toml`, then `cargo xtask strings`.
6. **Tests** in `OpenElsewhereTest`, `ViewerViewModelTest`, `ViewerLogicTest`, `DetailsTest`
   and `TilesTest`, as the checks say. A test waits for a state, never for a fixed time.
7. **Design.** android-screens.md: Open in another app as built (cache places, the wait),
   the Original row in Details, the tile icon. Run the touched Android test classes only.

## Decisions made here

- The owner took #339 into this slice (2026-12-24).

## State

Approved by the owner, 2026-12-24. Built, 2026-12-24: all seven plan steps.

- The five touched test classes pass, 94 tests (`testHttpTestingUnitTest`). With the token
  filter and the original's own directory removed for one run, five of the new tests failed.
- `cargo fmt --all --check` and `cargo clippy -p hoard-gnome -- -D warnings` (the generated
  strings) pass.
- An `OTHER` item's viewer page has `broken_image` too, not only its tile.
- Not seen on a phone: the menu entry, the Original row, the wait, the chooser.

Reviewed once, 2026-12-24 (Opus); what is to be fixed is under Next step. Dropped: GNOME's
same layout with a shown file named `original`, since GNOME empties its cache on quitting.

## Next step

Fix what the review found, in one round.

1. **`OpenInAnotherApp.open`**: the outcome is sent before the job is over, so a press right
   after it can be dropped. In the `finally`, for this fetch's own job, forget the job and
   clear the dialog, and send the outcome after that (a cancelled fetch still sends none).
2. **`ViewerViewModel.show`** sets `viewNow` before `view`, so that who sees `view` finds the
   flow as new.
3. **`authorizedRequest`** knows the file by its path (`filePath`) as well as its item. When
   the same item is shown trashed or gone, or its file of that `which` is another one, it
   ends at once in `Failed(Refused)`, "the library answered, but not with the file". It
   keeps waiting while the item is not yet read or, as after `followGrids`, another item is
   shown for a moment. No token in the bound stays `NoAnswer`. Tests for trashed and for
   another file.
4. **`OpenElsewhere.fetch`**: a shown file kept under the name `original` stands where the
   original's directory goes; when that is a file, it is deleted before the directory is
   made. A test.
5. **Tests that prove less than they say.** `DetailsTest`'s fake `size` depends on the bytes,
   and the Original row expects its own size, not the file's.
   `cancel_ends_the_wait_and_nothing_is_asked_once_an_address_comes` gets a sentinel (for
   instance a second fetch whose request and outcome are the only ones), as tooling.md's
   "Tests and time" asks.
6. **Design.** android.md, about l. 484-494: the original's place, whose `.part` files are
   cleared, the wait for the token and how it ends. android-screens.md: the title bar's
   Menu row names Open original in another app; the wait's bullet has item 3's ending.
