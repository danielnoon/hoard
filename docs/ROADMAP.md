# Roadmap

The order of work. This is the only place "what's next" lives.

- Only the current milestone is broken into slices and tracks. Later milestones stay
  coarse until the one before them finishes, so a change of direction has little to
  invalidate.
- A slice's box is ticked in the commit that closes it, on its track's branch.
- A track is **active** or **parked** when a `track/<slug>` branch exists for it; that
  is read from git, never written here.
- Ideas and follow-ups that are not yet slices are GitHub issues. Each hygiene pass
  gives every open one to a slice ("Takes issue #N" on its line), to a **backlog
  track** (`backlog-<slug>`: a track whose slices each close a group of issues), or to
  the owner to close or park
  ([decision 0053](decisions/0053-every-open-issue-gets-an-outcome.md)).
- A slice's line gives the size proposed for its implementer (the Models section of
  [`AGENTS.md`](../AGENTS.md)), which the owner confirms with the slice's plan, and the
  slices it stands on.

## Done

- **M0: Foundations** (2026-12-06 to 2026-12-08): the repository, the check command and
  CI; the model-sizing norm; spikes for the Flatpak in the background, the Android
  bindings, the grid at 100k items and AVIF throughput; the Android skeleton; the
  strings catalog. Their findings are in the design files and the decision records.
- **M1: Server and core** (2026-12-08 to 2026-12-10): the server, from storage, jobs and
  auth to items, tags, collections, fields, search and sorting, sharing and pairing,
  uploads, ingest, thumbnails, media and the Trash's purge, with its event stream; the
  core's HTTP trait on both platforms, API client, events, uploads and the view-models
  M2's screens use; the developer client; the interaction model and both apps' approved
  designs. Hygiene pass on 2026-12-10.
- <a id="m2-basic-clients"></a>**M2: Basic clients** (2026-12-09 to 2026-12-25): the GNOME
  app, with its bundled server, sharing, grid, places, search, viewer and playback, adding,
  editing in the details, the Inbox and the Trash one item at a time, and the development
  copy; the Android app, with pairing over every address, places, search, the viewer and
  background playback; the formats the library takes and converts; the signed Flatpak
  remote, the signed APK and the version from the release tag, `v0.1.0` the first. Hygiene
  pass on 2026-12-25.

## M3: GNOME complete, Windows basic

The current milestone, in two parts run side by side. They meet in the server and the
core, which both change. It was cut on 2026-12-25 as far as it can be: a screen's build
slices are cut when its design is approved
([decision 0016](decisions/0016-app-design-before-app-code.md)), and most of Windows' when
its spikes have reported.

### Tracks

The slices below run in tracks
([decision 0032](decisions/0032-slices-run-in-tracks.md)): one session works a track's
slices in the order given and opens one pull request. A track starts when the tracks
under "Starts after" have merged. Tracks that are free to start may run in parallel, each
in its own session; how many run at once is the owner's call.

- Parallel tracks meet in `Cargo.lock`, `dependencies.md`, the OpenAPI document, the
  decision index, the strings catalog with its generated files, and each app's manifest,
  keys and icon lists. The track that merges second merges `main` in, generates those files
  again, and renumbers its migrations and decision records.
- Two tracks of one app meet in its window and navigation, and two design tracks in the same
  design files, so they are best run one after the other even where the table lets both
  start.
- Every slice adds the strings its screen shows to the catalog, its keys to Keyboard
  Shortcuts (GNOME) and the icons it first draws.

| Track | Slices, in order | Starts after |
|---|---|---|
| `design-gnome-selection` | `design-gnome-selection`, `design-gnome-selection-edits` | nothing |
| `design-gnome-organising` | `design-gnome-collections`, `design-gnome-tags`, `design-gnome-search-building` | `design-gnome-selection` |
| `design-gnome-items` | `design-gnome-pages`, `design-gnome-image-edits`, `design-gnome-slideshows` | `design-gnome-selection` |
| `design-gnome-library` | `design-gnome-library-settings`, `design-gnome-fields`, `design-gnome-libraries`, `design-gnome-moving-in` | nothing |
| `server-selection` | `grid-answers`, `change-items`, `delete-items`, `edit-items` | `design-gnome-selection`, `backlog-server` |
| `core-selection` | `vm-selection`, `vm-selection-commands`, `vm-selection-edits` | `server-selection`, `backlog-core` |
| `gnome-selection` | `gnome-selection-mode`, `gnome-selection-actions`, `gnome-sensitive`, `gnome-selection-details` | `core-selection`, `backlog-gnome` |
| `server-collections` | `file-items`, `arrange-collections` | `design-gnome-organising`, `server-selection` |
| `core-collections` | `vm-filing`, `vm-collections`, `vm-select-collections` | `server-collections`, `core-selection` |
| `gnome-collections` | `gnome-collections-page`, `gnome-filing`, `gnome-collections-drag`, `gnome-select-collections` | `core-collections`, `gnome-selection` |
| `server-tags` | `manage-tags`, `merge-tags` | `design-gnome-organising`, `server-selection` |
| `core-tags` | `vm-tag-lists`, `vm-tag-commands` | `server-tags`, `core-selection` |
| `gnome-tags` | `gnome-tag-manager`, `gnome-tag-actions`, `gnome-tags-drag` | `core-tags`, `gnome-collections` |
| `search-saving` | `trash-scope`, `vm-suggest-values`, `vm-saved-searches` | `design-gnome-organising`, `server-selection`, `core-collections` |
| `gnome-search-saving` | `gnome-suggest-values`, `gnome-saved-searches`, `gnome-trash-search` | `search-saving`, `gnome-collections` |
| `gnome-publishing` | `gnome-icon`, `gnome-metainfo` | nothing |
| `server-on-windows` | `server-on-windows`, `core-on-windows` | nothing |
| `server-export` | `export`, `import`, `wtag-import` | `backlog-server` |
| `spike-windows-package` | `spike-windows-package` | `server-on-windows` |
| `spike-windows-playback` | `spike-windows-playback` | nothing |
| `spike-windows-core` | `spike-windows-bindings`, `spike-windows-grid` | `server-on-windows`, and the release its line names |
| `backlog-server` | `server-jobs-and-store`, `server-tests`, `probe-gaps`, `convert-gaps`, `names-and-queries` | `server-on-windows` |
| `backlog-core` | `core-streams`, `core-grid-and-viewer`, `core-tests`, `core-small-points` | `server-on-windows` |
| `backlog-gnome` | `gnome-viewer-points`, `gnome-grid-points`, `gnome-uploads-points` | `backlog-core` |
| `backlog-android` | `android-connection`, `android-viewer-points`, `android-frame-points`, `android-tests` | `backlog-core` |
| `backlog-tooling` | `release-guards` | nothing |
| `windows-vm` | `windows-vm` | nothing |
| `backlog-catalog` | `catalog-wording` | `backlog-gnome`, `backlog-android` |

### GNOME complete

Selection and bulk operations, collections and smart collections, the tag manager,
suggested values and saved searches, multi-file items, slideshows, rotate and crop, custom fields, users and
devices, invites and pairing with other libraries, add by URL, export and import, wtag
import, polish. The server sides of reshaping items, rotate and crop and add by URL are
built here too; each is cut with the screen that needs it.

Each design slice below (extra large) writes its part of
[interaction.md](design/interaction.md), [gnome-screens.md](design/gnome-screens.md) and
the mockups, with what it asks of the server and the core, and the owner approves it.
Approving it cuts the slices that build it.

- [x] `design-gnome-selection`: selecting many items and acting on them, who owns a
  selection, how a large one is named to the server, undo, and marking items sensitive.
  It answers issue #316, which `gnome-sensitive` builds and closes.
- [x] `design-gnome-selection-edits` (after `design-gnome-selection`): adding and removing
  tags and setting field values over a selection, in the details pane of a selection, and
  whether such an edit has an undo
  ([decision 0125](decisions/0125-edits-over-a-selection-are-designed-in-a-slice-of-their-own.md)).
- [x] `design-gnome-collections` (after `design-gnome-selection`): filling, arranging,
  renaming and deleting collections, by drag and without, and filing an item from its
  details.
- [x] `design-gnome-tags` (after `design-gnome-collections`): the tag manager, and whether
  two tags can be merged. Takes issue #67.
- [x] `design-gnome-search-building` (after `design-gnome-tags`): suggested values,
  saving a search as a collection and changing it, searching inside a smart
  collection, and searching the Trash. Takes issues #84 and #101. The chips builder
  its name comes from is not scheduled
  ([decision 0154](decisions/0154-the-chips-builder-is-not-scheduled.md), issue #400).
- [ ] `design-gnome-pages` (after `design-gnome-selection`): items of several files: adding
  as one, combining, splitting, attaching, versions, and the paged viewer.
- [ ] `design-gnome-image-edits` (after `design-gnome-pages`): rotate and crop.
- [ ] `design-gnome-slideshows` (after `design-gnome-selection`): playing a place, a search
  or a selection, and what a collection remembers of it.
- [ ] `design-gnome-library-settings`: the library's name, users, roles, invites, devices,
  who may see sensitive items, and failed jobs. Takes issue #41.
- [ ] `design-gnome-fields` (after `design-gnome-library-settings`): defining custom fields,
  and hiding built-in ones. Takes issue #49.
- [ ] `design-gnome-libraries` (after `design-gnome-library-settings`): pairing the desktop
  with other libraries, switching between them, and where their tokens are kept. Takes
  issue #72.
- [ ] `design-gnome-moving-in` (after `design-gnome-library-settings`): adding by URL and
  its limits, and the screens of export, import and the wtag import.

Built from `design-gnome-selection`
([interaction.md](design/interaction.md#a-selection),
[gnome-screens.md](design/gnome-screens.md#selecting)):

- [ ] `grid-answers` (medium): a grid's items say whether they are sensitive, the Trash's
  range says whether it holds what its admin does not see, and every grid and search
  answers a range's IDs alone ([server.md](design/server.md#many-items-at-once)). The
  library's owner is granted sensitive items from the start
  ([auth.md](design/auth.md#sensitive-items)).
- [ ] `change-items` (large; after `grid-answers`): `PATCH /api/items`, one write over a
  selection named by its items or as everything in a result, with the limit on IDs and
  the answer beyond it, the notice for many items, and a smart collection whose query
  changed, measured at 100,000 items against a budget it sets. Large for one write over
  many rows, and for the sensitive filter, which decides what a caller may change.
- [ ] `delete-items` (medium; after `change-items`): `POST /api/trash/delete`, the `purge`
  job deleting a selection of the Trash.
- [ ] `vm-selection` (large; after `change-items`): the selection in the core's grid
  ([core.md](design/core.md#a-selection)): held as items, ranges over tiles that are not
  loaded, and what a reload, a new order and this device's own commands do to it; with
  it what the grid now answers (`GridItem::sensitive`, `GridState::unseen`,
  `ViewerItem::sensitive`) and how a grid and a viewer meet a notice of many. Large
  for the state it shares with the grid's reads and its departed items.
- [ ] `vm-selection-commands` (large; after `vm-selection` and `delete-items`): the
  commands over a selection and their undo, in order with one item's commands; marking
  one item sensitive, which can take it out of a run; the device's switch; the Trash's
  grid reloading when a `purge` job ends; their commands in the developer client. Large
  for the ordering and the departures.
- [ ] `gnome-selection-mode` (large; after `vm-selection-commands`): the grid's selection
  model over the core's, every way into the mode and out of it, the header, the tiles'
  marks, the keys and the rubber band. Large because it first confirms what
  [gnome-screens.md](design/gnome-screens.md#not-confirmed) lists of `GtkGridView`, and
  comes back to the owner where the design does not hold.
- [ ] `gnome-selection-actions` (medium; after `gnome-selection-mode`): the action bar,
  the menu of a selected tile, the toasts with Undo and Ctrl+Z, failures, and a selection
  in the Trash with its question and its progress.
- [ ] `gnome-sensitive` (medium; after `gnome-selection-actions`): marking one item and a
  selection sensitive, the question for someone who will not see them again, the badge on
  a tile and in the viewer, Show Sensitive Items in Preferences, and the Trash that holds
  what its admin does not see. Takes issue #316.

Built from `design-gnome-selection-edits`
([interaction.md](design/interaction.md#edits-over-a-selection),
[gnome-screens.md](design/gnome-screens.md#the-details-of-a-selection)), each the last
slice of its track above:

- [ ] `edit-items` (large; after `delete-items`): the tag and field changes of `PATCH
  /api/items` with what each answers, `restore`, and `POST /api/items/summary`
  ([server.md](design/server.md#many-items-at-once)), each measured at 100,000 items.
  Large for the values a field's change must answer and put back exactly.
- [ ] `vm-selection-edits` (large; after `vm-selection-commands` and `edit-items`): the
  selection's summary in the grid's state, read again as the selection and the library
  change, and the edits over a selection with their undo
  ([core.md](design/core.md#a-selection)). Large for a read that must not answer for a
  selection that has changed since.
- [ ] `gnome-selection-details` (medium; after `gnome-sensitive` and
  `vm-selection-edits`): the details of a selection, as the pane beside the grid and as
  the sheet, on the rows of one item's form, with its toasts and Undo.

Built from `design-gnome-collections`
([interaction.md](design/interaction.md#collections),
[gnome-screens.md](design/gnome-screens.md#collections)):

- [ ] `file-items` (large; after `edit-items`): the changes `file`, `unfile` and
  `refile` of `PATCH /api/items`, and what `PATCH /api/collections/{id}/items` now
  answers ([server.md](design/server.md#arranging-and-filing-many)), each measured at
  100,000 items. Large for positions that an undo must put back exactly, and a move
  between two collections in one write.
- [ ] `arrange-collections` (medium; after `file-items`): `PATCH /api/collections`
  with its `restore`, `POST /api/collections/delete`, and a collection's
  `collection_count`.
- [ ] `vm-filing` (large; after `file-items` and `vm-selection-edits`): filing a
  selection and one item with its undo, the viewer's `file` and `unfile`, and an
  order changed by hand in a grid, shown at once
  ([core.md](design/core.md#collections)); their commands in the developer client.
  Large for tiles that move before the library answers and go back when it refuses.
- [ ] `vm-collections` (medium; after `arrange-collections`): a collection's commands
  (`collection`, `rename_collection`, `move_collections` with its undo,
  `delete_collections`) and the children's order changed by hand; their commands in
  the developer client.
- [ ] `vm-select-collections` (large; after `vm-collections` and `vm-filing`): the
  selection that holds collections in the core's grid. Large for the state it shares
  with the selection of items.
- [ ] `gnome-collections-page` (large; after `vm-collections` and
  `gnome-selection-actions`): the Collections page and the way to it, a collection's
  menu in its three places, Rename, Delete and Move To with the chooser. Large because
  it first confirms what [gnome-screens.md](design/gnome-screens.md#not-confirmed)
  lists of `AdwSidebar`, the heading above all, and comes back to the owner where the
  design does not hold.
- [ ] `gnome-filing` (medium; after `gnome-collections-page`, `vm-filing` and
  `gnome-selection-details`): Add to Collection… and Remove From Collection in the
  action bar and the tile's menu, the Collections section of the details' editing
  form, and their toasts with Undo.
- [ ] `gnome-collections-drag` (large; after `gnome-filing`): dragging items, every
  target of theirs, resting to open, the Trash's row, files from outside
  onto a collection, and reordering by drop and by key. Large because it first
  confirms the drag source beside the rubber band, the drop between tiles and the
  nested targets, and comes back to the owner where the design does not hold.
- [ ] `gnome-select-collections` (medium; after `gnome-collections-drag` and
  `vm-select-collections`): selecting folder tiles, their action bar, and
  dragging collections, one or several, onto their targets and between tiles: a
  drag from a folder tile selects it, so it stands on this selection.

Built from `design-gnome-tags`
([interaction.md](design/interaction.md#tags),
[gnome-screens.md](design/gnome-screens.md#tags)):

- [ ] `manage-tags` (medium; after `change-items`): `GET /api/tags?text=`, `PATCH
  /api/tags` with its `restore`, `POST /api/tags/delete`, what a `Tag` now answers
  (`own_item_count`, `in_use`, `child_count`) and `taken_by` in `name_taken`
  ([server.md](design/server.md#managing-tags)); the text range measured over 10,000
  tags.
- [ ] `merge-tags` (large; after `manage-tags`): `POST /api/tags/merge`, measured for
  a tag 100,000 items carry. Large for one write that moves pairs, names and children
  and keeps the one namespace of names whole. Issue #67 closed with the design;
  this builds it.
- [ ] `vm-tag-lists` (medium; after `manage-tags`): the lists of tags read whole
  and the search of tags ([core.md](design/core.md#tags)), the tag manager in the
  shell's history, and the abilities `manage_tags` and `arrange_collections`; `hoard-dev
  tags --text`.
- [ ] `vm-tag-commands` (medium; after `vm-tag-lists` and `merge-tags`): a tag's
  commands with their errors and the undo of a move; their commands in the developer
  client.
- [ ] `gnome-tag-manager` (large; after `vm-tag-lists` and `gnome-collections-page`): the
  tag manager's page and the ways to it, its tree, search and selection of rows, and
  Show Items. Large because it first confirms what
  [gnome-screens.md](design/gnome-screens.md#not-confirmed) lists of a tree list with
  several rows selected, and comes back to the owner where the design does not hold.
- [ ] `gnome-tag-actions` (medium; after `gnome-tag-manager` and `vm-tag-commands`): a tag's menu in its
  three places, New Tag, Edit Tag with its offer to merge, Move To… and Merge Into…
  with the chooser of tags, Delete…, and their toasts and questions.
- [ ] `gnome-tags-drag` (medium; after `gnome-tag-actions` and
  `gnome-collections-drag`): dragging a tag's row and its folder tile onto a tag, the
  path bar and the strip for the top level, and resting to open.

Built from `design-gnome-search-building`
([interaction.md](design/interaction.md#search),
[gnome-screens.md](design/gnome-screens.md#suggested-values)):

- [ ] `trash-scope` (medium; after `delete-items`): the Trash as a search's scope and
  in a selection, `POST /api/trash/delete` over such a search, and `GET
  /api/users/names`
  ([server.md](design/server.md#search)); measured for a Trash of 100,000 items.
- [ ] `vm-suggest-values` (medium; after `trash-scope`): values in the query editor's
  suggestions ([core.md](design/core.md#search-m3)), and the printer's quoting of a
  value with a comma or `..`; `hoard-dev suggest`. Issue #101 closed with the design;
  this builds it.
- [ ] `vm-saved-searches` (medium; after `vm-suggest-values`, `vm-collections` and
  `vm-filing`): in the grid, the query as it would be saved, saving a search as
  either kind of collection, changing a saved one, and a search in the Trash; their
  commands in the developer client.
- [ ] `gnome-suggest-values` (medium; after `vm-suggest-values`): values in the
  suggestions popover.
- [ ] `gnome-saved-searches` (medium; after `vm-saved-searches` and
  `gnome-collections-page`): Save as Collection… and its dialog, Edit Search… and the
  editing state of the line above the results.
- [ ] `gnome-trash-search` (medium; after `vm-saved-searches` and
  `gnome-selection-actions`): the search entry in the Trash, its results and their
  actions.

What needs no such design:

- [ ] `gnome-icon` (extra large; a design slice): the app's icon, in the shapes the Flatpak,
  Android and the Store need, approved by the owner. It changes Android's icon files,
  which `backlog-android` leaves alone. Takes issue #46.
- [ ] `gnome-metainfo` (medium; after `gnome-icon`): the Flatpak's AppStream metainfo, so
  that a software centre shows the app properly. Takes issue #126.
- [ ] `export` (medium): the server writes a library out as
  [server.md](design/server.md#export) describes, from its command line.
- [ ] `import` (large; after `export`): a server takes in an export, users and device
  enrolments included when they were exported. Large for the enrolments, which are a
  security check.
- [ ] `wtag-import` (medium; after `import`): the tool that brings a wtag library in, as
  [server.md](design/server.md#wtag-import) describes. Takes issue #42: it is built if
  two heavy kinds of job do compete, and closed if not.

### Windows basic

A Windows client, for friends the owner gives Hoard to
([decision 0084](decisions/0084-hoard-gets-a-windows-client.md)); its design is
[windows.md](design/windows.md), written on 2026-12-23 with nothing built. This part
ends with a basic Windows app submitted to the Microsoft Store: its own library with
the tray icon and sharing, browsing, search, viewing and playing, adding, editing
details, the Inbox and the Trash one item at a time, and pairing with another library.
That is what the GNOME app of M2 does, and pairing.

Its first slices are cut; what they find decides how the rest is
([decision 0084](decisions/0084-hoard-gets-a-windows-client.md)). `design-windows`, its
screens' design, was approved on 2026-12-24.

- [x] `server-on-windows` (large): the server builds, runs and passes its
  tests on Windows: the named pipe and [who may open it](design/windows.md#the-local-pipe),
  stopping, file permissions, ffmpeg's place. It brings the `windows` job to CI and the
  Windows target to cargo-deny. It needs no C#. Takes issue #33.
- [x] `core-on-windows` (large; after `server-on-windows`): `hoard-core` reaches a server
  over the pipe and checks whose it is before it sends anything, and passes its tests on
  Windows.
- [ ] `spike-windows-package` (large; after `server-on-windows`): an MSIX holding the
  server and ffmpeg behind a throwaway window, its version, its firewall rules, its start at
  sign-in and its link scheme, and a trial submission to the Store. The owner opens the
  developer account first. It needs no bindings.
- [ ] `spike-windows-playback` (medium): one file of every video and audio format in the
  set through FFmpegInteropX and a stream of the spike's own, with LibVLCSharp tried if
  it fails. It needs no bindings and no Hoard server.
- [ ] `spike-windows-bindings` (large; after `core-on-windows`, and after a release of
  `uniffi-bindgen-cs` supports the pinned UniFFI,
  [decision 0088](decisions/0088-uniffi-upgrades-wait-for-both-generators.md)): C#
  bindings generated on CI's Windows runner and driven from a console program against
  the server. Its first question is how the core is made from C#
  ([windows.md](design/windows.md#building-the-core-in)).
- [ ] `spike-windows-grid` (large; after `spike-windows-bindings`): 100,000 tiles in
  `ItemsView` with pictures decoded in Rust, measured on the owner's Windows machine, with
  what [opening many connections at once](design/windows.md#grid) costs over the pipe.
- [x] `windows-vm` (medium): `cargo xtask windows-vm` and the script that provisions
  [the Windows virtual machine](design/tooling.md#the-windows-virtual-machine), tried
  against a machine the owner installs at the slice's start, to the steps the slice
  writes; a crate's tests run in it from a worktree with unpushed work
  ([decision 0107](decisions/0107-a-windows-virtual-machine-for-iterating.md)).

A spike's programs are thrown away; the CI job, the cargo-deny target and what each
spike writes into [windows.md](design/windows.md) are kept.

Then the Rust the app needs beside the core (proposed as a crate, `hoard-windows`: the
HTTP client, the server's supervision, picture decoding, the secret store), and the
app's screens, built to the approved design. Those are cut into slices and tracks when
the spikes are in.

### Backlog

Each slice closes the group of issues on its line, which the hygiene pass of 2026-12-25
made by the code they touch; it takes no others unless the owner adds them with its
plan. Its plan settles the design questions those issues raise with the owner first.

- [x] `server-jobs-and-store` (large): a job whose last write keeps failing ends, a long
  adopt does not stall commits, and no purge batch outlives the database. Takes issues
  #197, #264 and #265.
- [x] `server-tests` (medium): job tests on the manual clock, a seam for ffprobe, and the
  idle-connection test that fails now and then. Takes issues #219, #273 and #304.
- [x] `probe-gaps` (medium): the metadata and media types the probe does not read yet, a
  HEIF's own turn, and a bound on the text an item holds. Takes issues #331, #332, #333,
  #334 and #335.
- [ ] `convert-gaps` (medium): the formats and cases the conversion does not handle yet,
  its cancelling and its load. Takes issues #274, #276 and #277.
- [ ] `names-and-queries` (medium): saved queries follow renames, and tag suggestions
  ignore accents. Its plan looks at #282 (`core-small-points`), which may share the name
  rules it changes. Takes issues #212 and #215.
- [ ] `core-streams` (large): the event stream after a 4xx, its state at a choice with no
  address, its settings, idle connections, and storage calls off the runtime's threads.
  Takes issues #199, #232, #245, #293 and #337.
- [ ] `core-grid-and-viewer` (large; after `core-streams`): grids and the viewer stay right
  when tiles' counts change, items leave, edits fail and a person steps fast. Takes issues
  #192, #238, #241, #315, #319 and #321.
- [ ] `core-tests` (medium; after `core-grid-and-viewer`): the core's missing tests, and
  its tests held to the rules of [tooling.md](design/tooling.md#tests-and-time). Takes
  issues #200, #202, #203, #281, #294 and #363.
- [ ] `core-small-points` (medium; after `core-tests`): the developer client's fill offset,
  one length everywhere, and names checked as the server checks them. Takes issues #207,
  #248 and #282.
- [ ] `gnome-viewer-points` (medium): why a file could not be loaded, a sound's cover, keys,
  dates and Reduced Motion. Takes issues #240, #243, #253, #254, #295, #336 and #350.
- [ ] `gnome-grid-points` (medium; after `gnome-viewer-points`): the grid's drift and
  dimming, the search entry's focus, and names in toasts. Takes issues #222, #310, #328 and
  #329.
- [ ] `gnome-uploads-points` (medium; after `gnome-grid-points`): the upload list, the
  question at quitting, and the start limit while a database is copied. Takes issues #267,
  #330, #349 and #357.
- [ ] `android-connection` (medium): pairing, networks and connections that change or drop
  under the app. Takes issues #187, #235, #256, #305, #338, #340, #341 and #342.
- [ ] `android-viewer-points` (medium; after `android-connection`): the viewer's motion,
  legibility, details and playback. Takes issues #236, #237, #242, #246, #247, #255 and
  #364.
- [ ] `android-frame-points` (medium; after `android-viewer-points`): the library's frame,
  the scanner, tooltips, the picture cache and what diagnostics print. Takes issues #213,
  #216, #261, #291, #352 and #365.
- [ ] `android-tests` (medium; after `android-frame-points`): host tests of the view models,
  and the viewer test that fails now and then. Takes issues #287 and #355.
- [x] `release-guards` (large): signing and publishing refuse a tag whose build does not
  carry its version, and the owner sees Dependabot run. Large for who can reach the signing
  keys, which is a security check. Takes issues #361 and #366.
- [ ] `catalog-wording` (medium): digits grouped in counts, one
  apostrophe, and how an order by length is worded. Takes issues #208, #214 and #221.

## M4: Android and Windows parity

Begins with design slices, as M3 does. Everything the GNOME app does, on Android and
on Windows, then polish. The two run side by side.

## Later

Standalone server packaging for an always-on machine; web client with passkeys; macOS
and iOS clients; public share links; casting; media analysis; offline pinning; the
Windows app on ARM64.
