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
([decision 0016](decisions/0016-app-design-before-app-code.md)), and the Windows app's
screens when its spikes have reported.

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
| `design-gnome-items` | `design-gnome-pages`, `design-gnome-files`, `design-gnome-image-edits` | `design-gnome-selection` |
| `design-gnome-slideshows` | `design-gnome-slideshow-playing`, `design-gnome-saved-slideshows`, `design-gnome-slideshow-layouts` | `design-gnome-items` |
| `design-gnome-library` | `design-gnome-library-settings`, `design-gnome-fields`, `design-gnome-libraries`, `design-gnome-moving-in` | nothing |
| `server-selection` | `grid-answers`, `change-items`, `delete-items`, `edit-items` | `design-gnome-selection`, `backlog-server` |
| `core-selection` | `vm-selection`, `vm-selection-commands`, `vm-selection-edits` | `server-selection`, `backlog-core` |
| `gnome-selection` | `gnome-selection-mode`, `gnome-selection-actions`, `gnome-sensitive`, `gnome-selection-details` | `core-selection`, `backlog-gnome` |
| `gnome-selection-fields` | `summary-some-tags`, `gnome-selection-tags`, `gnome-selection-fields` | `gnome-selection` |
| `server-collections` | `file-items`, `arrange-collections` | `design-gnome-organising`, `server-selection` |
| `core-collections` | `vm-filing`, `vm-item-order`, `vm-collections`, `vm-select-collections` | `server-collections`, `core-selection` |
| `gnome-collections` | `gnome-collections-page`, `gnome-filing`, `gnome-collections-drag`, `gnome-select-collections` | `core-collections`, `gnome-selection` |
| `server-tags` | `manage-tags`, `merge-tags` | `design-gnome-organising`, `server-selection` |
| `core-tags` | `vm-tag-lists`, `vm-tag-commands` | `server-tags`, `core-selection` |
| `gnome-tags` | `gnome-tag-manager`, `gnome-tag-actions`, `gnome-tags-drag` | `core-tags`, `gnome-collections` |
| `search-saving` | `trash-scope`, `vm-suggest-values`, `vm-saved-searches` | `design-gnome-organising`, `server-selection`, `core-collections` |
| `gnome-search-saving` | `gnome-suggest-values`, `gnome-saved-searches`, `gnome-trash-search` | `search-saving`, `gnome-collections` |
| `server-pages` | `page-thumbnails`, `item-of-good-files`, `add-pages` | `design-gnome-items`, `server-selection` |
| `server-reshaping` | `reshape-pages`, `combine-items` | `server-pages` |
| `core-pages` | `vm-pages`, `vm-upload-pages`, `vm-reshape` | `server-reshaping`, `core-selection` |
| `gnome-pages` | `gnome-paged-viewer`, `gnome-pages-grid`, `gnome-add-as-one`, `gnome-combine` | `core-pages`, `gnome-selection` |
| `server-attachments` | `attach-files`, `remove-attachments`, `subtitle-tracks`, `page-attachments` | `server-reshaping` |
| `server-versions` | `add-version`, `default-and-trash-version` | `server-attachments` |
| `core-files` | `vm-attachments`, `vm-versions`, `vm-upload-files` | `server-versions`, `core-pages` |
| `gnome-files` | `gnome-attachments`, `gnome-subtitles`, `gnome-versions`, `gnome-add-version` | `core-files`, `gnome-pages` |
| `server-edits` | `edit-geometry`, `edit-picture`, `unedit-picture` | `server-versions` |
| `core-edits` | `vm-edit` | `server-edits`, `core-files` |
| `gnome-edits` | `gnome-editor-frame`, `gnome-editor-tools`, `gnome-editor-save` | `core-edits`, `gnome-files` |
| `core-slideshows` | `vm-slideshow`, `vm-soundtrack` | `design-gnome-slideshows`, `core-pages`, `core-selection` |
| `gnome-slideshows` | `gnome-slideshow-page`, `gnome-slideshow-start`, `gnome-slideshow-options`, `gnome-soundtrack` | `core-slideshows`, `gnome-pages`, `gnome-collections` |
| `server-slideshows` | `save-slideshows`, `slideshow-sources` | `design-gnome-slideshows`, `server-tags`, `server-collections` |
| `core-saved-slideshows` | `vm-saved-slideshows`, `vm-save-slideshow` | `server-slideshows`, `core-slideshows`, `core-collections`, `core-tags` |
| `gnome-saved-slideshows` | `gnome-slideshows-list`, `gnome-saved-slideshow-page`, `gnome-save-slideshow` | `core-saved-slideshows`, `gnome-slideshows` |
| `core-slideshow-layouts` | `slideshow-views`, `vm-slideshow-views`, `vm-layout-edit` | `core-saved-slideshows` |
| `gnome-slideshow-layouts` | `gnome-layout-playing`, `gnome-layout-edit`, `gnome-layout-saved` | `core-slideshow-layouts`, `gnome-saved-slideshows` |
| `server-library-settings` | `library-people`, `library-problems` | `design-gnome-library`, `backlog-server` |
| `core-library-settings` | `vm-settings-people`, `vm-settings-problems`, `vm-device-code` | `server-library-settings`, `core-selection` |
| `gnome-library-settings` | `gnome-settings-dialog`, `gnome-settings-devices`, `gnome-settings-people`, `gnome-settings-problems` | `core-library-settings`, `gnome-selection` |
| `custom-fields` | `manage-fields`, `vm-fields`, `gnome-fields` | `gnome-library-settings` |
| `gnome-libraries` | `vm-libraries-desktop`, `gnome-token-store`, `gnome-libraries-window`, `gnome-pairing` | `gnome-library-settings` |
| `add-address` | `fetch-address`, `vm-fetches`, `gnome-add-address` | `gnome-libraries` |
| `gnome-export-import` | `vm-moving`, `gnome-export-import` | `server-export`, `gnome-libraries` |
| `gnome-publishing` | `gnome-icon`, `gnome-metainfo` | nothing |
| `server-on-windows` | `server-on-windows`, `core-on-windows` | nothing |
| `server-export` | `export`, `import`, `wtag-import` | `backlog-server` |
| `spike-windows-package` | `spike-windows-package` | `server-on-windows` |
| `spike-windows-playback` | `spike-windows-playback` | nothing |
| `spike-windows-bindings` | `spike-windows-bindings` | `server-on-windows` |
| `spike-windows-grid` | `spike-windows-grid` | `spike-windows-bindings`, `windows-pictures` |
| `windows-library` | `windows-supervisor`, `windows-token-store` | `server-on-windows` |
| `windows-pictures` | `windows-pictures` | `server-on-windows` |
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
- [x] `design-gnome-pages` (after `design-gnome-selection`): items of several pages: adding
  files as one item, the paged viewer, the grid of an item's pages, ordering, combining
  and splitting.
- [x] `design-gnome-files` (after `design-gnome-pages`): attaching files to an item, a
  page's versions and their switcher, and a version added to an item that is ready. Split
  from `design-gnome-pages` on 2026-12-28.
- [x] `design-gnome-image-edits` (after `design-gnome-files`): rotate and crop.
- [x] `design-gnome-slideshow-playing` (after `design-gnome-image-edits`): playing a place,
  a search or a selection at once, unsaved: where it is started, whether it is a mode of
  the viewer or a page of its own, its controls and keys, its settings (interval, order,
  transition, whether an item's sound plays), how videos, sounds, animations and items
  of several pages are timed, and the soundtrack. A slideshow is a thing of its own
  ([decision 0186](decisions/0186-a-slideshow-is-a-thing-of-its-own.md)); the owner
  asked for Play Slideshow in the content header, in the action bar while selecting and
  in the viewer, and for the soundtrack in M3 (2026-12-29).
- [x] `design-gnome-saved-slideshows` (after `design-gnome-slideshow-playing`): saving a
  slideshow on purpose, the flat list of slideshows in the sidebar, what a saved one
  holds, changing, renaming and deleting it, whether it is the library's or each
  person's own and who may do what, and what it asks of the server and the core.
- [x] `design-gnome-slideshow-layouts` (after `design-gnome-saved-slideshows`): a layout of
  several views: tiled views and overlay layers, freely combined in one
  slideshow, each view with a source of its own; how a layout is made and changed, how
  free it is, and what plays sound. Built after slideshows of one view, and may move to
  a later milestone.
- [x] `design-gnome-library-settings`: the library's name, users, roles, invites, devices,
  who may see sensitive items, and failed jobs. Designs issue #41, which `library-problems` closes.
- [x] `design-gnome-fields` (after `design-gnome-library-settings`): defining custom fields,
  and hiding built-in ones. Takes issue #49.
- [x] `design-gnome-libraries` (after `design-gnome-library-settings`): pairing the desktop
  with other libraries, switching between them, and where their tokens are kept. Takes
  issue #72.
- [x] `design-gnome-moving-in` (after `design-gnome-library-settings`): adding by URL and
  its limits, and the screens of export, import and the wtag import.

Built from `design-gnome-selection`
([interaction.md](design/interaction.md#a-selection),
[gnome-screens.md](design/gnome-screens.md#selecting)):

- [x] `grid-answers` (medium): a grid's items say whether they are sensitive, the Trash's
  range says whether it holds what its admin does not see, and every grid and search
  answers a range's IDs alone ([server.md](design/server.md#many-items-at-once)). The
  library's owner is granted sensitive items from the start
  ([auth.md](design/auth.md#sensitive-items)).
- [x] `change-items` (large; after `grid-answers`): `PATCH /api/items`, one write over a
  selection named by its items or as everything in a result, with the limit on IDs and
  the answer beyond it, the notice for many items, and a smart collection whose query
  changed, measured at 100,000 items against a budget it sets. Large for one write over
  many rows, and for the sensitive filter, which decides what a caller may change.
- [x] `delete-items` (medium; after `change-items`): `POST /api/trash/delete`, the `purge`
  job deleting a selection of the Trash.
- [x] `vm-selection` (large; after `change-items`): the selection in the core's grid
  ([core.md](design/core.md#a-selection)): held as items, ranges over tiles that are not
  loaded, and what a reload, a new order and this device's own commands do to it; with
  it what the grid now answers (`GridItem::sensitive`, `GridState::unseen`,
  `ViewerItem::sensitive`) and how a grid and a viewer meet a notice of many. Large
  for the state it shares with the grid's reads and its departed items.
- [x] `vm-selection-commands` (large; after `vm-selection` and `delete-items`): the
  commands over a selection and their undo, in order with one item's commands; marking
  one item sensitive, which can take it out of a run; the device's switch; the Trash's
  grid reloading when a `purge` job ends; their commands in the developer client. Large
  for the ordering and the departures.
- [x] `gnome-selection-mode` (large; after `vm-selection-commands`): the grid's selection
  model over the core's, every way into the mode and out of it, the header, the tiles'
  marks, the keys and the rubber band. Large because it first confirms what
  [gnome-screens.md](design/gnome-screens.md#not-confirmed) lists of `GtkGridView`, and
  comes back to the owner where the design does not hold.
- [x] `gnome-selection-actions` (medium; after `gnome-selection-mode`): the action bar,
  the menu of a selected tile, the toasts with Undo and Ctrl+Z, failures, and a selection
  in the Trash with its question and its progress.
- [x] `gnome-sensitive` (medium; after `gnome-selection-actions`): marking one item and a
  selection sensitive, for someone who sees sensitive items, the badge on a tile and in
  the viewer, Show Sensitive Items in Preferences, and the Trash that holds
  what its admin does not see. Takes issue #316.

Built from `design-gnome-selection-edits`
([interaction.md](design/interaction.md#edits-over-a-selection),
[gnome-screens.md](design/gnome-screens.md#the-details-of-a-selection)), each the last
slice of its track above, but the last three, which are the track
`gnome-selection-fields`:

- [x] `edit-items` (large; after `delete-items`): the tag and field changes of `PATCH
  /api/items` with what each answers, `restore`, and `POST /api/items/summary`
  ([server.md](design/server.md#many-items-at-once)), each measured at 100,000 items.
  Large for the values a field's change must answer and put back exactly.
- [x] `vm-selection-edits` (large; after `vm-selection-commands` and `edit-items`): the
  selection's summary in the grid's state, read again as the selection and the library
  change, and the edits over a selection with their undo
  ([core.md](design/core.md#a-selection)). Large for a read that must not answer for a
  selection that has changed since.
- [x] `gnome-selection-details` (medium; after `gnome-sensitive` and
  `vm-selection-edits`): the details of a selection, as the pane beside the grid and as
  the sheet, with its tags, added to and removed from every selected item, and their
  toasts and Undo. Measures issue #442.
- [ ] `summary-some-tags` (medium; after `gnome-selection-details`): `POST
  /api/items/summary` and the core's summary name the tags only some of the items carry,
  each with how many, up to a limit ([server.md](design/server.md#many-items-at-once)),
  measured at 100,000 items, and during an import as issue #442 was.
- [ ] `gnome-selection-tags` (medium; after `summary-some-tags`): the details of a
  selection show those tags as rows under the chips, each given to the rest or taken off
  in one press ([decision
  0217](decisions/0217-the-details-of-a-selection-name-the-tags-only-some-items-carry.md)).
- [ ] `gnome-selection-fields` (medium; after `gnome-selection-tags`): the fields in the
  details of a selection, on the rows of one item's form: Mixed, the Save button of a
  typed row, and their toasts and Undo.

Built from `design-gnome-collections`
([interaction.md](design/interaction.md#collections),
[gnome-screens.md](design/gnome-screens.md#collections)):

- [x] `file-items` (large; after `edit-items`): the changes `file`, `unfile` and
  `refile` of `PATCH /api/items`, and what `PATCH /api/collections/{id}/items` now
  answers ([server.md](design/server.md#arranging-and-filing-many)), each measured at
  100,000 items. Large for positions that an undo must put back exactly, and a move
  between two collections in one write.
- [x] `arrange-collections` (medium; after `file-items`): `PATCH /api/collections`
  with its `restore`, `POST /api/collections/delete`, and a collection's
  `collection_count`.
- [x] `vm-filing` (medium; after `file-items` and `vm-selection-edits`): filing a
  selection and one item with its undo, and the viewer's `file` and `unfile`
  ([core.md](design/core.md#collections)); their commands in the developer client.
- [x] `vm-item-order` (large; after `vm-filing`): the order of a regular collection's
  items changed by hand in its grid (`place_items`, `step_items`), shown at once, with
  a drop's undo ([core.md](design/core.md#collections)). Large for tiles that move
  before the library answers and go back when it refuses.
- [x] `vm-collections` (medium; after `arrange-collections` and `vm-item-order`): a collection's commands
  (`collection`, `rename_collection`, `move_collections` with its undo,
  `delete_collections`) and the children's order changed by hand. The developer
  client has their commands already.
- [x] `vm-select-collections` (large; after `vm-collections` and `vm-filing`): the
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
- [ ] `gnome-collections-drag` (large; after `gnome-filing` and `vm-item-order`): dragging items, every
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

- [x] `manage-tags` (medium; after `change-items`): `GET /api/tags?text=`, `PATCH
  /api/tags` with its `restore`, `POST /api/tags/delete`, what a `Tag` now answers
  (`own_item_count`, `in_use`, `child_count`) and `taken_by` in `name_taken`
  ([server.md](design/server.md#managing-tags)); the text range measured over 10,000
  tags.
- [x] `merge-tags` (large; after `manage-tags`): `POST /api/tags/merge`, measured for
  a tag 100,000 items carry. Large for one write that moves pairs, names and children
  and keeps the one namespace of names whole. Issue #67 closed with the design;
  this builds it.
- [x] `vm-tag-lists` (medium; after `manage-tags`): the lists of tags read whole
  and the search of tags ([core.md](design/core.md#tags)), and the abilities
  `manage_tags` and `arrange_collections`; `hoard-dev tags --text`.
- [x] `vm-tag-commands` (medium; after `vm-tag-lists` and `merge-tags`): a tag's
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

Built from `design-gnome-pages`
([interaction.md](design/interaction.md#an-item-of-several-pages),
[gnome-screens.md](design/gnome-screens.md#pages) and its
[An item's pages](design/gnome-screens.md#an-items-pages)), approved on 2026-12-28:

- [x] `page-thumbnails` (medium): the server makes and serves a thumbnail for every
  page of an item, not the first alone, and holds an item to `hoard_api::ITEM_PAGES`
  pages, answering `too_many_pages` beyond it
  ([server.md](design/server.md#pages)). It makes them, in the background, for the
  items a library already holds.
- [x] `item-of-good-files` (large; after `page-thumbnails`): a new item of several
  files is made of the files that are fine; a refused file is refused by itself, with
  its notice and the page's own state to read
  ([decision 0169](decisions/0169-a-new-item-is-made-of-the-files-that-are-fine.md)).
  Large because it changes what the built commit refuses together, in the ingest
  jobs' state.
- [x] `add-pages` (large; after `item-of-good-files`): `POST /api/items/{id}/pages`,
  pages added to an item that is ready, pending until each is read, converted and
  thumbnailed, then joining at the item's end
  ([decision 0168](decisions/0168-a-page-joins-its-item-once-it-is-ready.md)). Large
  for a ready item that changes under its readers, and for the two capabilities it
  checks.
- [ ] `reshape-pages` (large; after `add-pages`): `PUT /api/items/{id}/pages/order`,
  `POST /api/items/{id}/pages/split` as separate items, as one item and to the Trash,
  and `rejoin`, which undoes a split exactly. Large for an order written against the
  pages a caller last saw, and for an undo that must put back what it took.
- [ ] `combine-items` (large; after `reshape-pages`): `POST /api/items/combine` and
  `uncombine`: the first item gains the others' pages, tags and collections, the others
  move to the Trash, and the answer holds what was added so that it can be taken out.
  Large for one write over many items with the sensitive filter and an exact undo.
- [ ] `vm-pages` (medium; after `combine-items`): the viewer's pages in the core
  ([core.md](design/core.md#an-items-pages)): `ViewerItem`'s pages and the page shown,
  `turn` and `show_page`, turning on into the next item, and the state of an item's
  pages for their grid, kept current by the library's notices; their commands in the
  developer client.
- [ ] `vm-upload-pages` (medium; after `vm-pages`): the upload list adds files as one
  item, in the order of their names with numbers as numbers, and adds pages to an item
  that exists; a file added as a page says which item and page it became.
- [ ] `vm-reshape` (large; after `vm-upload-pages`): ordering, splitting and combining
  as commands of the shell with their undo, in order with the selection's commands.
  Large for the ordering with other commands and for what departs from a grid.
- [ ] `gnome-paged-viewer` (medium; after `vm-reshape`): the page count, turning by
  keys, wheel and side buttons, the details' Page row and what follows the page
  shown. The page count opens nothing until the next slice.
- [ ] `gnome-pages-grid` (large; after `gnome-paged-viewer`): the grid of an item's
  pages over the viewer: its tiles, reordering by drag, keys and menu, selecting
  pages, its action bar, splitting, moving a page to the Trash, the toasts with Undo, the
  narrow window; with it the page count, All Pages and Ctrl+G opening it. Large because it first confirms what
  [gnome-screens.md](design/gnome-screens.md#not-confirmed) lists of dragging within a
  `GtkGridView`, and comes back to the owner where the design does not hold.
- [ ] `gnome-add-as-one` (medium; after `gnome-pages-grid`): Add as One Item in Add
  With Options with its list of files in order, Add Pages in the pages grid's header
  and the item menu, a drop and a paste on the pages grid, and "Added as a page" in
  the upload progress.
- [ ] `gnome-combine` (medium; after `gnome-add-as-one`): Combine Into One Item in
  More Actions and a selected tile's menu, Ctrl+J, its toast with Undo and its
  failures.

Built from `design-gnome-files`
([interaction.md](design/interaction.md#attachments) and its
[A page's versions](design/interaction.md#a-pages-versions),
[gnome-screens.md](design/gnome-screens.md#versions) and its
[Attachments](design/gnome-screens.md#attachments)), approved on 2026-12-28:

- [ ] `attach-files` (medium): `POST /api/items/{id}/attachments` and `PATCH` of one
  ([server.md](design/server.md#attachments-and-versions)): the kind guessed and
  changed, an attachment that names its page, one cover a page with the thumbnails
  made from it, an embedded cover saved for every page that is a sound, and the limit
  on an item's attachments.
- [ ] `remove-attachments` (medium; after `attach-files`): removing an attachment,
  putting it back, and the daily `reconcile` job deleting one removed 30 days ago
  ([decision 0173](decisions/0173-a-removed-attachment-is-kept-thirty-days.md)).
- [ ] `subtitle-tracks` (medium; after `remove-attachments`): the library reads
  SubRip, WebVTT and ASS, marks an attachment playable with its language, and serves
  it as WebVTT. Whatever reads the formats is asked of the owner as a dependency.
- [ ] `page-attachments` (medium; after `subtitle-tracks`): a page's subtitles and
  cover go with it through a split, a rejoin, a combine and its undo, and no undo
  deletes what was attached or added since.
- [ ] `add-version` (large; after `page-attachments`): `POST
  /api/items/{id}/pages/{page}/versions`, a version pending until it is read,
  converted and thumbnailed, joining as an alternate or as the default, refused by
  itself with `version_refused`, `wrong_kind` included. Large for a ready item that
  changes under its readers.
- [ ] `default-and-trash-version` (medium; after `add-version`): setting a page's
  default with what follows it in the item's kind and a grid's answer, a version
  moved to the Trash as an item, and its `rejoin`.
- [ ] `vm-attachments` (medium; after `default-and-trash-version`): the item's and
  the shown page's attachments, subtitles and cover in the viewer's state, and the
  commands that rename, change the kind, remove and put back
  ([core.md](design/core.md#attachments-and-versions)); their commands in the
  developer client.
- [ ] `vm-versions` (medium; after `vm-attachments`): a page's versions, the one
  shown and `show_version`, the default's change and a version to the Trash, each
  with its undo.
- [ ] `vm-upload-files` (medium; after `vm-versions`): the upload list attaches files
  and adds a version, with a version's wait until it joins and its refusals, the
  batch's counts of both, and `ItemViewer::open_at` for Show on their rows.
- [ ] `gnome-attachments` (medium; after `vm-upload-files`): Attachments in the
  details, in the pane and the sheet: rows, the row's menu, Add Attachment, the drop
  on the details, the two groups of an item of several pages, Remove with its toast
  and Undo, "Attached to" in the upload progress and the batch's toast.
- [ ] `gnome-subtitles` (large; after `gnome-attachments`): attached subtitles in the
  player's Subtitles menu. Large because it first finds how the player takes a
  track from a second address while it plays
  ([gnome-screens.md](design/gnome-screens.md#not-confirmed)), and comes back to the
  owner where it cannot.
- [ ] `gnome-versions` (medium; after `gnome-subtitles`): the version control and
  its menu, Versions in the details, showing a version, Use as Default and Move to
  Trash with their toasts and Undo.
- [ ] `gnome-add-version` (medium; after `gnome-versions`): Add Version's dialog,
  the item menu's entry, and "Added as a version" in the upload progress.

Built from `design-gnome-image-edits`
([interaction.md](design/interaction.md#editing-a-picture),
[gnome-screens.md](design/gnome-screens.md#editing-a-picture)), approved on
2026-12-28:

- [ ] `edit-geometry` (large; after `default-and-trash-version`): the arithmetic of
  an edit in `hoard-api`, which the server checks by and the core gives the apps
  ([core.md](design/core.md#editing-a-picture)): the size after turns, the frame
  fitted to a turned picture and a ratio, a frame dragged by a handle, an edit
  turned and flipped, whether an edit is inside its picture. Large because the
  server and every app must agree to the pixel, with no pattern to follow.
- [ ] `edit-picture` (medium; after `edit-geometry`): `POST
  /api/items/{id}/pages/{page}/versions/edit`
  ([server.md](design/server.md#editing-a-picture)): a pending version made by the
  new `edit` job, the flip, the turns, the angle and the crop applied, the result
  written by a conversion's rules with its thumbnails, joining as the default with
  `edited_from`, the request's key, `edit_failed`, and `EDIT_PIXELS` with the time
  and memory a picture of that size takes, measured. Whatever resamples a turned
  picture is asked of the owner as a dependency.
- [ ] `unedit-picture` (medium; after `edit-picture`): an edit's undo, which deletes
  the version it made and restores the default, for the person who made it and
  within `EDIT_UNDO`, keeping a blob something else refers to, and refusing what
  has been built on or moved since.
- [ ] `vm-edit` (medium; after `unedit-picture` and `vm-versions`): whether a version
  can be edited and why not, the arithmetic exported, `save_edit` with its key,
  `SavedEdit::joined`, `saving_edit` and `undo_edit`; their commands in the
  developer client.
- [ ] `gnome-editor-frame` (large; after `vm-edit` and `gnome-versions`): Rotate and
  Crop… in the item menu, the editor's page with Cancel, and its widget: the
  picture drawn flipped, turned and straightened by a value the slice sets for the
  trial, the frame with its handles and dimmed surround, drags and keys. Large
  because it first finds how GTK draws a turned texture smoothly under a drag
  ([gnome-screens.md](design/gnome-screens.md#not-confirmed)), and comes back to the
  owner where it cannot.
- [ ] `gnome-editor-tools` (medium; after `gnome-editor-frame`): the bar: the turns
  and flips, the ratio's menu, the straighten scale with its grid, Reset and the
  size.
- [ ] `gnome-editor-save` (medium; after `gnome-editor-tools`): Save, "Saving the
  edit…" in the viewer, the toast and Undo, the question on leaving, the refusals,
  the narrow window and Keyboard Shortcuts.

Built from `design-gnome-slideshow-playing`
([interaction.md](design/interaction.md#a-slideshow),
[gnome-screens.md](design/gnome-screens.md#a-slideshow)), approved on
2026-12-29. An unsaved slideshow of one view; the library is asked nothing new:

- [ ] `vm-slideshow` (large; after `vm-pages` and `vm-selection`):
  [core.md](design/core.md#a-slideshow)'s `SlideshowModel` made from a grid, a
  selection, a collection and a viewer: reading its own ranges and each item, the
  first pass on its grid's snapshot, the order a selection keeps, shuffling, passes and Repeat, what is
  passed over, the timing rule, the settings changed in mid-show, `shown`; `hoard-dev
  slides`. Large for the sequence's state under steps, failures and a new pass.
- [ ] `vm-soundtrack` (medium; after `vm-slideshow`): the soundtrack kept for each
  library, regular or smart, its tracks one at a time and round again, a collection
  that is gone or without sounds, and the collections' tree with smart ones in it; `hoard-dev soundtrack`.
- [ ] `gnome-slideshow-page` (large; after `vm-slideshow` and `gnome-paged-viewer`):
  the slideshow's page with its header, the stack of two slides and its three
  transitions, each kind of slide timed, the wait, fullscreen entered and put back,
  the screen kept awake, and Escape. Started by F5 from a grid alone, with the
  defaults; F5 is taken from Reload here, which keeps Ctrl+R. Large because it first finds whether a `GtkStack` turns smoothly between
  a picture and a playing video and whether a video can be held ready unseen
  ([gnome-screens.md](design/gnome-screens.md#not-confirmed)), and comes back to the
  owner where it cannot.
- [ ] `gnome-slideshow-start` (medium; after `gnome-slideshow-page`,
  `gnome-selection-actions` and `gnome-collections-page`): Play Slideshow in the
  content header, View Options, the action bar, the viewer's item menu and a
  collection's menu; F5 in the viewer and while selecting; where the grid and the
  viewer are on leaving; the states.
- [ ] `gnome-slideshow-options` (medium; after `gnome-slideshow-start`): the control
  bar with its volume and the line of a video's progress, the hiding, Slideshow
  Options and the settings kept, the pointer and the keys, the narrow window and
  Keyboard Shortcuts.
- [ ] `gnome-soundtrack` (large; after `gnome-slideshow-options`, `vm-soundtrack` and
  `gnome-filing`): the Soundtrack row and its chooser with smart collections in it,
  the second player, its fades
  and the ducking under a slide's own sound. Large for two players' lifetimes and
  the level's timing.

Built from `design-gnome-saved-slideshows`
([data-model.md](design/data-model.md#slideshows),
[interaction.md](design/interaction.md#a-saved-slideshow),
[gnome-screens.md](design/gnome-screens.md#saved-slideshows)), approved on
2026-12-29. A saved slideshow of one view:

- [ ] `save-slideshows` (medium): [server.md](design/server.md#slideshows)'s table
  and its five operations, the capability `manage_slideshows` in the bundles and in
  `GET /api/me`, the names' rules, the checks and refusals with `too_many_slideshows`,
  and the notice `slideshows_changed`; the core's calls and `hoard-dev`'s
  commands for them. A slideshow is `views` and `layout` from the start, with one
  view allowed.
- [ ] `slideshow-sources` (large; after `save-slideshows`, `merge-tags` and
  `arrange-collections`): what a slideshow names
  followed through the library: `source_name` and `source_broken`, a deleted tag or
  collection leaving no source (`source_gone`) and no soundtrack, a merged tag
  followed, a deleted field's sort put back to the source's order, a stored query and sort rewritten
  with a smart collection's by `search::names`, and the notice when any of it changes
  a slideshow. Large for the rewriting shared with collections inside one write.
- [ ] `vm-saved-slideshows` (medium; after `slideshow-sources`, `vm-soundtrack` and
  `vm-tag-lists`):
  [core.md](design/core.md#saved-slideshows)'s list in the shell, the ability,
  `Place::Slideshow`, `SavedSlideshowModel` with its grid of what it plays and its
  changes shown at once and put back, renaming and deleting, and
  `slideshow_of_saved` with settings, a soundtrack and a transition that are that
  show's alone, and `set_source`.
- [ ] `vm-save-slideshow` (medium; after `vm-saved-slideshows` and `vm-filing`):
  `saveable` and `save` for each kind of show, and a selection saved
  through a collection it makes, with the failure that leaves the collection.
- [ ] `gnome-slideshows-list` (medium; after `vm-saved-slideshows` and
  `gnome-soundtrack`): the sidebar's Slideshows section, a row's menu, Rename… and
  Delete… and what follows a deletion; playing a saved slideshow by the double-click,
  F5 and the menu, with its title, Slideshow Options starting from the saved values
  and keeping nothing, its transition and soundtrack, and Nothing to Play for one
  with no source. A click shows the slideshow's page with its header and Play alone,
  which the next slice fills.
- [ ] `gnome-saved-slideshow-page` (medium; after `gnome-slideshows-list` and
  `gnome-tag-manager`): a slideshow's page with its header, Plays and its strip,
  Playing and its changes, the chooser of what it plays, read only for someone who
  may not manage slideshows, its states, the narrow window, and the place kept for the next launch and in Back.
- [ ] `gnome-save-slideshow` (medium; after `gnome-saved-slideshow-page` and
  `vm-save-slideshow`): Save Slideshow… in Slideshow Options and its dialog, a
  selection's collection, the refusals and the toast.

Built from `design-gnome-slideshow-layouts`
([interaction.md](design/interaction.md#a-layout),
[gnome-screens.md](design/gnome-screens.md#layouts)), approved on 2026-12-29.
Layouts of several views,
after everything above, and free to move to a later milestone
([decision 0186](decisions/0186-a-slideshow-is-a-thing-of-its-own.md)):

- [ ] `slideshow-views` (medium; after `slideshow-sources`):
  [server.md](design/server.md#slideshows)'s `views` and `layout` taken and
  answered for more than one view, their checks, and each view's source followed
  as one source is; the core's calls.
- [ ] `vm-slideshow-views` (large; after `vm-save-slideshow` and `slideshow-views`):
  [core.md](design/core.md#a-layout)'s show of several views, each a sequence of its
  own, the commands that act on all, the end, saving and playing a saved layout.
  Large for several sequences' state under one show.
- [ ] `vm-layout-edit` (medium; after `vm-slideshow-views`):
  the mode's commands, Cancel's copy, `finish_layout` writing a saved slideshow.
- [ ] `gnome-layout-playing` (large; after `vm-slideshow-views` and
  `gnome-saved-slideshow-page`): the widget that lays views out, overlays at their
  opacity, Fit and Fill, a player for each view and the mixing, the page's header,
  controls and states for several views. Large because it first finds what
  [is not confirmed](design/gnome-screens.md#not-confirmed) of several players and
  of opacity over video, and comes back to the owner where it cannot.
- [ ] `gnome-layout-edit` (large; after `gnome-layout-playing` and
  `vm-layout-edit`): Edit Layout with its header, frames, picking, dividers,
  toolbar, a view's options with the chooser, Done, Cancel and its question, the
  keys and the narrow window. Large for the pointer's and the focus's rules over
  live views.
- [ ] `gnome-layout-saved` (medium; after `gnome-layout-edit` and
  `gnome-save-slideshow`): a saved slideshow's page with Views and the picture of
  the layout, Edit Layout… from the page, and Save Slideshow… for several views.

Built from `design-gnome-library-settings`
([interaction.md](design/interaction.md#library-settings),
[gnome-screens.md](design/gnome-screens.md#library-settings)), approved on 2026-12-30:

- [ ] `library-people` (large): `PATCH /api/library` with the name kept in the
  library, `GET /api/invites` and `DELETE /api/invites/{id}` for any admin, and the
  notices `people_changed`, `devices_changed` and `library_changed`
  ([server.md](design/server.md#library-settings)). Large for notices sent by what a
  stream's holder may do, asked again for each stream, which is a security check.
- [ ] `library-problems` (large; after `library-people`): `GET /api/problems`, retrying,
  dismissing one and all, forgetting after 30 days, `problem_count` in `me`,
  `problems_changed`, and a retried `thumbnails` announcing its item. Large for a
  retry that races the runner and a job's own recovery. Closes issue #41.
- [ ] `vm-settings-people` (medium; after `library-people`): the lists of one's own
  devices, of people with the invites that are waiting and of a person's devices, and
  their commands with `SettingsFailure`, `rename_library` with the name following
  `library_changed`, and `is_owner` in the shell's state
  ([core.md](design/core.md#library-settings)); their commands in the developer
  client.
- [ ] `vm-settings-problems` (medium; after `vm-settings-people` and
  `library-problems`): the list of problems, its commands, `problem_count` in the
  shell's state, and a grid asking again for the thumbnail of an item a notice
  names.
- [ ] `vm-device-code` (medium; after `vm-settings-people`): the add-a-device code of
  the active library, and an admin's read of the addresses from another device.
- [ ] `gnome-settings-dialog` (large; after `vm-settings-people`): Library Settings and
  the ways to it, the library's name, You, and Your Devices with renaming this device
  and removing another. Large because it first confirms what
  [gnome-screens.md](design/gnome-screens.md#not-confirmed) lists of a preferences
  dialog with pushed pages, and comes back to the owner where the design does not
  hold.
- [ ] `gnome-settings-devices` (medium; after `gnome-settings-dialog` and
  `vm-device-code`): the Sharing group and the Add a Device page; the dialog Share
  With Other Devices goes, and the menu's item and Preferences' row open Library
  Settings.
- [ ] `gnome-settings-people` (medium; after `gnome-settings-devices`): People, a
  person's page with its questions, Invite Someone and the invites that are waiting.
- [ ] `gnome-settings-problems` (medium; after `gnome-settings-dialog` and
  `vm-settings-problems`): the Problems page and the sign on the main menu.

Built from `design-gnome-fields`
([interaction.md](design/interaction.md#fields),
[gnome-screens.md](design/gnome-screens.md#fields)), approved on 2026-12-30, one track
through the server, the core and the app:

- [ ] `manage-fields` (medium): the order of fields with `before`, `order_choices`,
  `GET /api/fields/{id}` with its counts, `items` in `in_use`, `if_unused`, `field` in
  a refusal, and the hidden built-in fields
  ([server.md](design/server.md#managing-fields)). Whichever of this and `export` is
  built second makes the export carry the order and the hidden list. Closes issue
  #49.
- [ ] `vm-fields` (medium; after `manage-fields`): the list of fields and its
  commands, `key_for`, and hidden fields left out of the details, the orders and the
  suggestions ([core.md](design/core.md#fields)), the suggested values of
  `vm-suggest-values` included, whichever of the two is built second; their commands
  in the developer client.
- [ ] `gnome-fields` (large; after `vm-fields` and `gnome-settings-people`): the
  Fields group and page, a field's page and New Field, reordering fields and
  choices, Delete Field. Large because it first confirms what
  [gnome-screens.md](design/gnome-screens.md#not-confirmed) lists of rows dragged
  inside a preferences group, and comes back to the owner where the design does not
  hold.

Built from `design-gnome-libraries`
([interaction.md](design/interaction.md#several-libraries),
[gnome-screens.md](design/gnome-screens.md#libraries)), approved on 2026-12-30, one
track through the core and the app:

- [ ] `vm-libraries-desktop` (large): everything
  [core.md](design/core.md#libraries-on-gnome) asks: the core made without the bundled
  library's answer, tokens read after it is made, a store that fails told apart from
  a missing token, forgetting without a token, the mark on a library that stopped
  accepting the device, a link of the bundled library, adding counted per library,
  and forgetting giving up a library's adds; their commands in the developer client;
  the GNOME app made to start its core this way, and the Android app's page for
  `StoreFailed`. Large because forgetting races the upload worker and the core's
  start changes under every app.
- [ ] `gnome-token-store` (large; after `vm-libraries-desktop`): `KeyringSecretStore`
  over libsecret ([gnome.md](design/gnome.md#tokens),
  [decision 0210](decisions/0210-the-gnome-app-keeps-device-tokens-with-libsecret.md)),
  with its build dependencies and its tests against a stand-in Secret Service. Large
  because it holds the tokens, and because it first shows, with a throwaway Flatpak
  as the spikes of 2026-12-06 did, that a token written inside the sandbox is read
  back after a restart and what a locked keyring answers, and comes back to the
  owner if either is not as designed. Closes issue #72.
- [ ] `gnome-libraries-window` (medium; after `gnome-token-store`): the library
  button and its list, switching, a paired library's states, adding per library in
  the sidebar's foot, the toast and the list, what Preferences and closing do with
  a paired library, and the network's change told to the core. Tried with a library
  paired through the developer client's commands until `gnome-pairing` is built.
- [ ] `gnome-pairing` (medium; after `gnome-libraries-window`): Libraries in the main
  menu and its dialog, pairing with a link and each of its failures, a library's
  page with this computer's name and Forget, and `hoard://pair` opened from another
  app ([gnome.md](design/gnome.md#pairing-links)).

Built from `design-gnome-moving-in`
([interaction.md](design/interaction.md#adding-from-an-address),
[gnome-screens.md](design/gnome-screens.md#add-from-an-address) and
[its Export and Import](design/gnome-screens.md#export-and-import)), approved on
2026-12-30, two tracks. The export, the import and the wtag tool themselves are
`server-export`'s (below, with what needs no such design), whose `export` and
`import` also answer the app. Track `add-address`:

- [ ] `fetch-address` (large): `POST`, `GET` and `DELETE /api/fetches`, the `fetch`
  job and `fetches_changed` ([server.md](design/server.md#fetching-from-an-address)).
  Large for the check of which addresses are fetched for whom
  ([decision 0211](decisions/0211-the-library-fetches-private-addresses-only-for-an-admin.md)),
  a security check: the server's own interfaces, resolved addresses, redirects, and
  the connection made only to an address that was judged. It first puts to the owner
  the server's TLS library, its certificate roots and a resolver whose answer can be
  pinned (issue #31).
- [ ] `vm-fetches` (medium; after `fetch-address`): `add_address` and a fetch as a
  row of the upload list, restored from the library
  ([core.md](design/core.md#moving-in)); its command in the developer client.
- [ ] `gnome-add-address` (medium; after `vm-fetches`): Add From an Address, a
  fetch's row and its failures, a pasted or dropped address, and a fetch in the
  closing question.

Track `gnome-export-import`:

- [ ] `vm-moving` (medium): `moving()` with export and import, and the shell's
  `Importing`, with Android's page for it ([core.md](design/core.md#moving-in));
  their commands in the developer client.
- [ ] `gnome-export-import` (medium; after `vm-moving`): the Export and Import group
  and pages, the window's importing page, and Import a Library… on an empty
  library's page. It first confirms what
  [gnome-screens.md](design/gnome-screens.md#not-confirmed) lists of a folder the
  system's chooser gave the app.

What needs no such design:

- [ ] `gnome-icon` (extra large; a design slice): the app's icon, in the shapes the Flatpak,
  Android and the Store need, approved by the owner. It changes Android's icon files,
  which `backlog-android` leaves alone. Takes issue #46.
- [ ] `gnome-metainfo` (medium; after `gnome-icon`): the Flatpak's AppStream metainfo, so
  that a software centre shows the app properly. Takes issue #126.
- [ ] `export` (large): the server writes a library out as
  [server.md](design/server.md#export) describes, from its command line and, for the
  app, over the local socket
  ([Export and import from the app](design/server.md#export-and-import-from-the-app)).
  Large because it copies a library that is in use: one read of the database, and
  files held against a purge meanwhile.
- [ ] `import` (large; after `export`): a server takes in an export, users and device
  enrolments included when they were exported, into an empty library only, from its
  command line and over the local socket, the library answering nothing else
  meanwhile. Large for the enrolments, which are a
  security check.
- [ ] `wtag-import` (medium; after `import`): the tool that brings a wtag library in, as
  [server.md](design/server.md#wtag-import) describes. The Flatpak ships it as a second
  command. Takes issue #42: it is built if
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
- [x] `spike-windows-playback` (medium): one file of every video and audio format in the
  set through FFmpegInteropX and a stream of the spike's own, with LibVLCSharp tried if
  it fails. It needs no bindings and no Hoard server.
- [x] `spike-windows-bindings` (large; after `core-on-windows`): C#
  bindings generated on CI's Windows runner and driven from a console program against
  the server. It generates from `uniffi-bindgen-cs`'s unreleased upgrade to the pinned
  UniFFI, at the commit
  [decision 0218](decisions/0218-the-windows-spikes-generate-from-the-generators-unreleased-upgrade.md)
  names. Its first question is how the core is made from C#
  ([windows.md](design/windows.md#building-the-core-in)).
- [ ] `spike-windows-grid` (large; after `spike-windows-bindings` and `windows-pictures`):
  100,000 tiles in `ItemsView` with pictures decoded by `windows-pictures`' decoder,
  measured on the owner's Windows machine, with
  what [opening many connections at once](design/windows.md#grid) costs over the pipe. It
  generates as `spike-windows-bindings` did; its scripts and workflow are in the
  repository's history at 858d758c, in `spike/windows-bindings/`.
- [x] `windows-vm` (medium): `cargo xtask windows-vm` and the script that provisions
  [the Windows virtual machine](design/tooling.md#the-windows-virtual-machine), tried
  against a machine the owner installs at the slice's start, to the steps the slice
  writes; a crate's tests run in it from a worktree with unpushed work
  ([decision 0107](decisions/0107-a-windows-virtual-machine-for-iterating.md)).

A spike's programs are thrown away; the CI job, the cargo-deny target and what each
spike writes into [windows.md](design/windows.md) are kept.

The Rust the app needs beside the core is a crate, `hoard-windows`
([windows.md](design/windows.md#the-parts)). What it does is built now, as plain Rust
that CI's `windows` job tests, and needs no C#; what it exports through UniFFI is cut
with the screens
([decision 0219](decisions/0219-the-windows-apps-rust-is-built-before-its-bindings.md)).
Each track's first slice makes the crate if `main` has none, and adds its tests to the
`windows` job; the crate builds on Linux too, empty there if need be. Each slice asks
the owner about the dependencies it adds.

- [ ] `windows-supervisor` (large; after `core-on-windows`): `hoard-windows` starts `hoard-server.exe` as its
  child and watches it, as
  [windows.md](design/windows.md#starting-and-watching-the-server) says: a hidden
  console, ready when the pipe answers, the restart limit, the exit codes, the last
  lines of its output, stopped by closing its standard input. It makes the core's
  client of [the pipe](design/windows.md#the-local-pipe) with the child's handle, and a
  new one for a server it starts again. Its tests run the real server in the `windows`
  job. Its plan settles what it shares with the GNOME app's `supervisor.rs`. Large for
  a process's lifetime under concurrency and the check of whose pipe was reached.
- [ ] `windows-token-store` (large; after `windows-supervisor`): the core's
  `SecretStore` over Windows Credential Manager, one generic credential per paired
  library, kept on that PC only
  ([windows.md](design/windows.md#tokens),
  [decision 0089](decisions/0089-windows-device-tokens-are-kept-in-credential-manager.md)),
  with tests that write, read and delete on CI's runner. Large because it holds the
  tokens. It comes back to the owner if the runner has no Credential Manager to test
  against.
- [ ] `windows-pictures` (large): `hoard-windows` decodes AVIF, WebP, animated WebP and
  GIF to BGRA off the caller's thread, with a decode that can be cancelled
  ([windows.md](design/windows.md#images)), and the `windows` job builds dav1d for
  MSVC, pinned. Large because that build is untried and decides whether the decoder
  chosen holds; it comes back to the owner if it does not.

Then the app's screens, built to the approved design, with what `hoard-windows` exports
to them, the two picture caches and the stream the player reads through. Those are cut
into slices and tracks when the spikes are in. The first slice that generates C# for the
app waits for a release of `uniffi-bindgen-cs` that supports the pinned UniFFI
([decision 0088](decisions/0088-uniffi-upgrades-wait-for-both-generators.md)).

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
- [x] `convert-gaps` (medium): the formats and cases the conversion does not handle yet,
  its cancelling and its load. Takes issues #274, #276 and #277.
- [x] `names-and-queries` (medium): saved queries follow renames, and tag suggestions
  ignore accents. Its plan looks at #282 (`core-small-points`), which may share the name
  rules it changes. Takes issues #212 and #215.
- [x] `core-streams` (large): the event stream after a 4xx, its state at a choice with no
  address, its settings, idle connections, and storage calls off the runtime's threads.
  Takes issues #199, #232, #245, #293 and #337.
- [x] `core-grid-and-viewer` (large; after `core-streams`): grids and the viewer stay right
  when tiles' counts change, items leave, edits fail and a person steps fast. Takes issues
  #192, #238, #241, #315, #319 and #321.
- [x] `core-tests` (medium; after `core-grid-and-viewer`): the core's missing tests, and
  its tests held to the rules of [tooling.md](design/tooling.md#tests-and-time). Takes
  issues #200, #202, #203, #281, #294, #363, #386 and #387.
- [x] `core-small-points` (medium; after `core-tests`): the developer client's fill offset,
  one length everywhere, and names checked as the server checks them. Takes issues #207,
  #248 and #282.
- [x] `gnome-viewer-points` (medium): why a file could not be loaded, a sound's cover, keys,
  dates and Reduced Motion. Takes issues #240, #243, #253, #254, #295, #336, #350 and
  #384.
- [x] `gnome-grid-points` (medium; after `gnome-viewer-points`): the grid's drift and
  dimming, the search entry's focus, and names in toasts. Takes issues #222, #310, #328 and
  #329.
- [x] `gnome-uploads-points` (medium; after `gnome-grid-points`): the upload list, the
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
