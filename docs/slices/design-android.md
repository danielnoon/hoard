# Slice: design-android

- Track: design-android, milestone M1
- Design areas: [interaction.md](../design/interaction.md),
  [android.md](../design/android.md), [mockups/](../design/mockups/README.md),
  [auth.md](../design/auth.md), [core.md](../design/core.md),
  [search-and-viewing.md](../design/search-and-viewing.md); a new
  `docs/design/android-screens.md`
- Model: extra large. A design slice has no implementer: the track's session does the
  work, on Fable 5.2. The hardest decision is how one Compose layout carries the
  navigation bar, the grid, full-screen search, the viewer and its details from a
  phone held upright to a tablet or a desktop window, with stable Material 3
  components, since Android 17 no longer lets an app refuse to be resized.

## Goal

Every screen and flow of the basic Android app (M2: pair, browse, search, view) is
written down at the level a slice builds from (the component of each part, the layout
from a phone held upright to a wide window, touch and back, every state, the icons and
the starting copy) with a rendered mockup of each, and the owner has approved it.

## Acceptance checks

- [ ] `docs/design/android-screens.md` exists and the table in `docs/design/README.md`
  points to it.
- [ ] It covers each part of the M2 app: pairing (start, scanner, link, checking,
  confirmation, every failure, the camera and local-network prompts); opening the app,
  paired and not, reachable and not; the top level with its navigation and search bar;
  browsing a grid, folder tiles, view options, the scroll handle, reloading, New Items;
  search with scope, suggestions, recent searches, mistakes and results; the viewer for
  images, video and sound, with background sound; details; the account sheet,
  switching library and pairing with another; Settings and About.
- [ ] For each part it names: the Compose or Material 3 component of every piece, or
  says the piece is custom and what it is made of; the layout at each window width it
  distinguishes, with the widths between them, and with the phone turned on its side;
  touch gestures, the back gesture and where focus and the keyboard go; every state
  (loading, empty, error); the icon names; and the starting copy.
- [ ] The points left to this slice are each answered in the document: wide windows
  ([interaction.md](../design/interaction.md#open)); the Android app's tile-size steps
  ([decision 0031](../decisions/0031-gnome-design-changes-three-points.md)); and, from
  issue #14, where the local-network prompt sits in the pairing flow and what the app
  says when a local address times out.
- [ ] Every Material 3, Compose and Android platform fact the document rests on was
  read at a primary source during this slice and is listed in it with the date.
- [ ] Each screen and state the document describes has a mockup in
  `docs/design/mockups/android/`, rendered, with a legend line for every callout; the
  gallery `index.html` is regenerated; `docs/design/mockups/options/` does not exist.
  The document cites each mockup.
- [ ] `docs/design/interaction.md` says nothing the new document contradicts. A change
  to what it says went through the `pivot` skill and has a decision record; settling
  one of its open points did not need one.
- [ ] `docs/design/README.md`'s open-questions table and `interaction.md`'s Open list
  no longer carry what this slice answered.
- [ ] What the design asks of the core beyond
  [interaction.md](../design/interaction.md#what-each-screen-needs-from-the-core) is
  listed in the document against the view-model slice it falls to, and the roadmap line
  of each such slice that has not started says so.
- [ ] The owner has said they approve the document; their words and the date are under
  "Decisions made here".
- [ ] `git diff --stat origin/main` lists nothing under `crates/`, `android/`,
  `xtask/` or `strings/`: no app code.
- [ ] `cargo xtask check --for-main` passes.
- [ ] The roadmap's `design-android` box is ticked.

## Out of scope

- Any app, view-model or core code, and any screen drawn by Compose
  ([decision 0016](../decisions/0016-app-design-before-app-code.md)).
- Strings entering `strings/catalog.toml`. The document gives starting copy; each
  string enters the catalog with the slice that builds its screen
  ([strings.md](../design/strings.md)).
- M4's areas in detail: adding and the upload list, selection, editing in details,
  triage, the Trash, collections management, the tag manager, slideshows, library
  settings, Add a Device, showing sensitive items. The M2 design leaves room for them
  as [interaction.md](../design/interaction.md#every-area-of-v1) lays them out; their
  detail is M4's design slices'.
- The rule for "is this address local" and the network cases the spike did not observe
  (issue #14): the Android pairing slice of M2. This slice designs what a person sees
  around the prompt and a timeout.
- Keystore token storage (issue #73), R8 rules (#12), a 16 KB run (#13), which ABIs
  ship and release signing ([android.md](../design/android.md#open)).
- Cutting M2's Android work into slices. The roadmap does that when M1 finishes; the
  document is ordered by screen so the cut is easy.
- New dependencies. The document names the library each screen uses from
  [dependencies.md](../design/dependencies.md#android). One the design turns out to
  need beyond that table is put to the owner in its round, and enters the table with
  the slice that first uses it.
- The app icon's artwork (issue #46 holds the GNOME one; the Android one joins it if
  the owner wants it tracked).
- Changing the GNOME design. If an answer here should hold for both apps, that is a
  pivot of `interaction.md`, asked as one.

## Plan

Each round ends in questions to the owner through the question tool, recommended option
first, with mockups of what is being decided (alternatives in
`docs/design/mockups/options/`, deleted once answered). Answers are written into this
file as they come and into the document when it is drafted.

1. **Facts.** Research subagents on the medium model re-read, at primary sources (the
   Android developer documentation, the Compose Material 3 and adaptive release notes
   and API reference, the Media3, Coil, Telephoto, CameraX and Navigation 3
   documentation, AOSP where behaviour is not documented), what the detail needs:
   window size classes and the adaptive scaffolds, the navigation bar and rail, the
   search bar, bottom sheets, pull to refresh, predictive back, edge to edge and
   insets, shared elements, the camera, notification and local-network permission
   flows, links in the app's own scheme, the media session and its notification,
   picture-in-picture, dynamic colour, Material Symbols, and what Android 17 requires
   of a resizable window. Findings go into the document, dated, each marked as read or
   as observed.
2. **Round 1, the window.** The widths the layout distinguishes and what changes at
   each (navigation bar or rail, columns, where details go, the phone on its side);
   tile-size steps; light, dark and dynamic colour, and whether the viewer is always
   dark as on the desktop.
3. **Round 2, getting in.** The start screen, the scanner, the link, checking,
   confirmation, each failure, the two permission prompts and their refusals; a pairing
   link opened while a library is already paired; opening the app when the library
   cannot be reached.
4. **Round 3, the grid and search.** The top level's bars; inside a place; folder
   tiles; view options; the scroll handle; pull to reload; New Items and the banner;
   the states; the search screen, scope chips, suggestions, recent searches, the
   mistake and the results.
5. **Round 4, the viewer and details.** Bars and how they hide; the gestures and
   which wins when two could apply; zoom; video and sound controls, turning the phone,
   sound in the background with its notification; the details sheet and its wide form;
   the states.
6. **Round 5, you and your libraries.** The account sheet, switching, Pair with
   Another Library, Settings (the device's name, forgetting a library), About; what a
   role does not see.
7. **The document.** Write `docs/design/android-screens.md` in the form of
   [gnome-screens.md](../design/gnome-screens.md); redraw the ten existing Android
   mockups the design changed and draw the new ones; regenerate the gallery and publish
   it to the owner's review page; take their comments.
8. **Sweep.** `docs/design/README.md` (the index row, the open-questions row),
   `interaction.md` (its pointers to `design-android`, its Open list), `android.md`
   (a pointer to the new file), the roadmap's M2 line, and any pivot's decision record.
9. **Independent review** by a subagent on Fable, given the diff and this file; apply
   its findings.
10. **Approval** by the owner, in their words; then `finish-slice`.

## Decisions made here

All from the owner, through the question tool.

- **Plan and model size** (2026-12-09): "Approve (Recommended)". Five rounds;
  extra large; this session runs on Fable.
- **Where the design lives** (2026-12-09): "New android-screens.md (Recommended)". A
  new `docs/design/android-screens.md`; `android.md` keeps the engineering and points
  to it.
- **Wide windows** (2026-12-09): "Rules for all, mockups where it changes
  (Recommended)". Every screen has a written rule for each width and for a phone on
  its side; mockups are drawn for the screens whose layout changes when wide; the
  phone held upright is drawn in full.

- **Round 1, the window** (2026-12-09; pictures `options/r1-android-*.png`):
  - Navigation when wide: "Rail from 600 dp, always (Recommended)". A navigation rail
    whenever the window is 600 dp wide or more, the phone on its side included, which
    overrides what `NavigationSuiteScaffold` would choose for a short window; the bar
    under 600 dp.
  - Details when wide: "Beside the picture from 840 dp (Recommended)". A pane at the
    end, 360 dp wide, staying open from item to item; the bottom sheet under 840 dp.
  - Tile sizes: "Four, chosen in view options (Recommended)". Small, medium, large,
    extra large: at most 90, 120, 180, 240 dp, which is 5, 4, 3 or 2 across on a phone
    held upright. A new install starts at medium. No pinch.
  - Colour: "The system's dynamic colours (Recommended)". Follows the system's light
    or dark; the viewer is always dark, as in the GNOME app.
  - Capitals: "Sentence case, as Material asks (Recommended)". Where both apps show
    the same words with different capitals the catalog needs an Android form; how it
    holds one is left to the first M2 slice that meets it and goes into `strings.md`
    as open.

- **Round 2, getting in** (2026-12-09; pictures `options/r2-android-*.png`):
  - The local-network prompt: "Straight after the scan (Recommended)". Android's own
    prompt comes up while the code is checked, with no screen of Hoard's before it; a
    refusal gets Hoard's page, whose Allow asks again and reads Open settings once
    Android no longer shows its prompt.
  - A phone removed from the library's devices from elsewhere: "Say so, offer Pair
    again and Forget (Recommended)". A page in the library's place. It asks the core
    to tell a library that refuses this device from one that does not answer.
  - The rest: "As drawn (Recommended)". Start; scanner; camera refused (Allow camera,
    then Open settings); a screen with one field for a pasted link; one confirmation
    for a code from one's own device and for an invite (a new user with the name and
    role its maker chose); the trouble pages (code used, expired or not Hoard's; no
    answer; app or library too old; an invite's name taken; no answer on opening).

- **Round 3, the grid and search** (2026-12-09; pictures `options/r3-android-*.png`):
  - View options: "A sheet from the bottom (Recommended)". A modal bottom sheet with
    the orders, the direction and the four tile sizes; it stays open across choices; at
    most 640 dp wide in a wide window.
  - The bars on scroll: "Slide away, return on scrolling up (Recommended)". The search
    bar at the top level and the title bar inside a place; the navigation bar or rail
    stays.
  - Search in a wide window: "A panel under the bar (Recommended)". Docked from 600 dp
    wide and 480 dp high; the full screen below either.
  - The rest: "As drawn (Recommended)". The Inbox's count as a badge; view options in
    the search bar on All and the Inbox; folder tiles three across on a phone; the
    scroll handle's label (the month, or a first letter); New items; the last ten
    searches with Clear; a mistake's reason in place of the suggestions; results
    without the navigation bar.

- **Round 4, the viewer and details** (2026-12-09; pictures `options/r4-android-*.png`):
  - The bars: "The whole screen (Recommended)". A tap hides the title bar, the controls
    and Android's status and gesture bars together.
  - A video when Hoard leaves the screen: "Its sound keeps playing" (not the
    recommended option, which was to pause). The video carries on as sound, with the
    media controls a sound has, until its viewer moves on or closes.
    `interaction.md` said this only of a sound; its Android section gains the sentence
    in the sweep. It settles a point the model left unsaid, so it is not a pivot.
  - Turning a video: "A turn button as well" (not the recommended option, which was to
    follow the phone only). The controls gain a button that turns the video onto its
    side and back without turning the phone.
  - The rest: "As drawn (Recommended)". Bars stay on a picture until tapped and a
    video's hide after three seconds of playing; zoom to four times full size and a
    double tap to full size; the details sheet opens half way without dimming and pulls
    up; the menu with Subtitles, Speed, Audio track, Repeat and Open in another app; no
    volume slider; Android's media controls for a sound; with a mouse, previous and next
    buttons at the sides, and the arrow keys, Space and Escape.

- **Round 5, you and your libraries** (2026-12-09; picture
  `options/r5-android-account.png`):
  - The account list in a wide window: the owner asked "with compose's sheet and popup
    component apis, would it be possible to just maintain the inner component and
    render it in the appropriate container? I kinda like the popup bc it mirrors the
    search dropdown". It is: one composable, in a `ModalBottomSheet` under 600 dp and in
    a popup under the avatar from 600 dp. So: a card under the avatar from 600 dp.
  - View options in a wide window, asked again because it sits beside the avatar: "A
    card under its button too (Recommended)". From 600 dp view options hangs under its
    button with the sheet's contents. This replaces round 3's "at most 640 dp wide in a
    wide window"; under 600 dp both stay sheets.
  - Settings: "A group for each library (Recommended)".
  - The rest: "As drawn (Recommended)". The sheet's contents and switching; the dialogs
    for the name and for forgetting; About with both versions, Website, Report a
    problem, Copy details and the licences; Pair with another library as the first
    pairing screen with a close button; a role changes nothing else in M2.

- **The review and the approval** (2026-12-09):
  - The independent review on Fable found no acceptance check failing and fourteen
    defects; all were applied (commit "Apply the review of design-android"). What it
    added to the calls made without a question: a device with no camera has no Scan
    button; the scanner fills the window at every width; search inside a collection or
    tag puts the search bar in the top bar's place; the Inbox has scope chips; leaving
    the viewer for a tag, a collection or another app pauses what plays; an animated
    image loops with no controls; a code of an unknown kind reads "Update Hoard to
    pair".
  - Navigation library: "Navigation 3 (Recommended)". 1.2.2, over Navigation Compose
    2.10.2 (in maintenance mode) and over no library. In `dependencies.md`.
  - The word in the copy: "\"device\" everywhere (Recommended)". The document and the
    mockups say "device" where the copy said "phone".
  - The document, the mockups, decision 0043 as one record for three choices, and the
    calls made without asking: "Approve (Recommended)".

## State

Approved by the owner, 2026-12-09.

Step 1 is done (2026-12-09). The facts are in two notes in the sessions' shared notes
folder (`~/.config/Claude/side-session-notes/local_fd40f66f-…/`),
`design-android-research-components.md` and `design-android-research-platform.md`,
each fact with its source and each ending in a list of what could not be confirmed.
They go into the document's "Findings this rests on" in step 7. What bears on the
rounds:

- Material 3 1.5.0, Compose 1.13.1, adaptive 1.3.0, Navigation 3 1.2.2, Media3 1.11.1,
  CameraX 1.7.0, Coil 3.7.0, Telephoto 0.19.0.
- `NavigationSuiteScaffold` is stable and gives a phone on its side a bar, not a rail,
  unless its type is overridden. `ModalBottomSheet`, `BottomSheetScaffold`, tooltips
  and the adaptive pane scaffolds are still experimental. The state-based `SearchBar`
  and `ExpandedFullScreenSearchBar` are stable. Compose has no fast scroller.
- Material's writing guidance is sentence case everywhere.
- The local-network permission is in the Nearby devices group; a blocked TCP
  connection times out, as the spike saw. After two refusals of any runtime permission
  the dialog is not shown again, and Android's guidance is not to push people to the
  system settings.
- A media session's notification needs no notification permission.

Steps 2 to 8 are done (2026-12-09): the five rounds, the fifteen final mockups in
`docs/design/mockups/android/`, `docs/design/android-screens.md`, and the sweep. The
option pictures are deleted. The branch was rebased onto main after `organising`
merged; the document's view options follow its sort form (decision 0042).

**Decision record 0043** holds the three points where the detail departs from what the
model wrote or from what was recommended: sentence case, a video's sound out of sight,
the turn button. Each was the owner's choice in a round; the record itself, and its
being one record for three, is named to the owner at approval.

**Calls made in the writing, without a question,** to be named to the owner at
approval:

- Pair with a link is a screen of its own, not a dialog.
- Pairing in a wide window is a 480 dp column; Settings and About a 600 dp column.
- The details pane is a plain `Row`, not Material's experimental pane scaffolds.
- The lost-connection banner, the New items pill, the status pages and the scroll
  handle are custom, since Material has none.
- A place's counts ("3 collections, 214 items") are not shown on the phone in M2.
- The local-network permission is asked for before the first request when the address
  is local, and checked again whenever a local address times out.
- Columns: ⌈(W + 3) / (S + 3)⌉ with a 3 dp gap; folder tiles 160 dp at most.
- A window under 480 dp high opens the details sheet at full height.
- Results keep the rail in a wide window.
- Open in another app fetches the original into the app's cache, then Android's
  chooser.
- A pairing link arriving while a library is shown pushes the confirmation over it.
- Keyboard and mouse in wide windows: focus, Escape as back, the viewer's keys and its
  previous and next buttons, Ctrl and the wheel to zoom.
- The sort list holds every field (decision 0042), with "Ascending" and "Descending"
  for kinds that have no better words.
- No picture-in-picture, no video zoom, no volume slider.
- The scroll handle's label is made from the sort value of loaded positions, so
  nothing new is asked of the server for it.

## Next step

`finish-slice`: tick the roadmap box, delete this file, the close-out commit; then
`cargo xtask check --for-main` and the track's pull request.
