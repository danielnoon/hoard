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

## M2: Basic clients

Each app is built to its approved design from M1:
[gnome-screens.md](design/gnome-screens.md), approved on 2026-12-08, and
[android-screens.md](design/android-screens.md), approved on 2026-12-09. A slice's line
names the part of its design file it builds; the "left to the slices" list at the end of
each file says what a slice finds out with the real widget or component.

The current milestone. It was cut into slices on 2026-12-09, while M1's last tracks ran
([decision 0047](decisions/0047-m2-is-cut-before-m1-finishes.md)). Its backlog tracks
close the issues the hygiene pass of 2026-12-10 grouped
([decision 0053](decisions/0053-every-open-issue-gets-an-outcome.md)).

### Tracks

The slices below run in tracks
([decision 0032](decisions/0032-slices-run-in-tracks.md)): one session works a track's
slices in the order given and opens one pull request. A track starts when the tracks
under "Starts after" have merged, and the "after" on each slice's line decides when a
track merged only in part. Tracks that are free to start may run in parallel, each in
its own session; how many run at once is the owner's call.

| Track | Slices, in order | Starts after |
|---|---|---|
| `gnome-app` | `gnome-flatpak`, `gnome-bundled-server`, `gnome-window` | nothing |
| `gnome-background-and-sharing` | `gnome-background`, `gnome-share-dialog`, `gnome-share-dialog-fit` | `gnome-app` |
| `gnome-library` | `gnome-grid`, `gnome-places`, `gnome-view-options`, `gnome-search` | `gnome-app`, `items-ready` |
| `gnome-viewer` | `gnome-viewer`, `gnome-details`, `gnome-playback`, `gnome-item-actions` | `gnome-library` |
| `gnome-viewer-wheel` | `gnome-viewer-wheel`, `gnome-viewer-double-click` | `gnome-viewer` |
| `gnome-suggestions` | `gnome-search-suggestions` | `gnome-library` |
| `gnome-adding` | `gnome-add`, `gnome-add-progress`, `gnome-add-with-options`, `gnome-new-collection` | `gnome-viewer`, `gnome-background-and-sharing`, `items-ready` |
| `design-gnome-editing` | `design-gnome-editing` | `gnome-viewer` |
| `source-text` | `source-text` | `backlog-server-storage` |
| `gnome-editing` | `vm-item-editing`, `gnome-details-tags`, `gnome-details-text`, `gnome-details-picks` | `design-gnome-editing`, `gnome-adding`, `source-text` |
| `design-gnome-trash-inbox` | `design-gnome-trash-inbox` | `gnome-viewer` |
| `delete-one-item` | `delete-one-item` | `backlog-server-storage` |
| `item-states` | `vm-item-states`, `vm-viewer-run` | `design-gnome-trash-inbox`, `delete-one-item` |
| `gnome-trash-inbox` | `gnome-item-states`, `gnome-trash-place`, `gnome-delete-for-good` | `item-states` |
| `gnome-dev-copy` | `design-gnome-dev-copy`, `gnome-dev-profile`, `dev-seed`, `gnome-dev-run` | `gnome-adding` |
| `items-ready` | `items-ready`, `upload-waits-ready` | nothing |
| `formats-server` | `format-set`, `refused-files`, `convert-pictures`, `convert-video-and-sound` | `backlog-server-storage` |
| `vm-formats` | `vm-formats` | `formats-server` |
| `formats-clients` | `gnome-formats`, `gnome-animations`, `android-formats` | `vm-formats`, `gnome-adding`, `android-viewer` |
| `android-pairing` | `android-foundation`, `android-pair-with-link`, `android-local-network`, `android-scanner` | nothing |
| `android-frame` | `android-library-frame`, `android-settings-and-about` | `android-pairing` |
| `android-library` | `android-grid`, `android-places`, `android-grid-fixes`, `android-view-options` | `android-frame`, `items-ready` |
| `android-search` | `android-search` | `android-library` |
| `android-viewer` | `android-viewer`, `android-details`, `android-playback`, `android-background-playback` | `android-library` |
| `android-viewer-fixes` | `android-viewer-fixes`, `android-banner` | `android-viewer` |
| `android-release` | `android-release-build`, `android-release-signing` | `android-viewer`, `android-viewer-fixes`, `backlog-android`, `pairing-addresses` |
| `backlog-flaky` | `flaky-tests`, `waits-core-models`, `waits-core-runtime`, `waits-server` | nothing |
| `backlog-waits-lint` | `waits-lint` | `backlog-flaky` |
| `backlog-tooling` | `tooling-pins` | `android-pairing` |
| `ci-off-docker-hub` | `ci-off-docker-hub` | nothing |
| `backlog-server-organising` | `server-organising`, `names-and-values`, `search-cost` | nothing |
| `backlog-server-storage` | `server-storage`, `purge-and-media`, `probe-and-thumbnails` | `items-ready` |
| `backlog-probe` | `probe-metadata`, `album-field`, `file-tags` | `formats-server` |
| `backlog-events` | `server-connections`, `change-notices`, `core-streams`, `stream-hardening` | `backlog-flaky`, `backlog-server-organising`, `items-ready` |
| `backlog-core` | `uploads-hardening`, `core-libraries`, `dev-client-hardening`, `grid-and-query` | `items-ready`, `vm-formats` |
| `backlog-gnome` | `gnome-supervisor`, `gnome-background-sharing` | `gnome-adding` |
| `backlog-android` | `android-pairing-hardening`, `android-screens` | `android-viewer` |
| `pairing-addresses` | `prove-and-addresses`, `core-pairing-addresses`, `core-address-choice`, `android-addresses` | `backlog-android`, `backlog-core` |
| `flatpak-channel` | `migration-copy`, `flatpak-remote`, `flatpak-stable` | nothing |
| `release-version` | `release-version` | `android-release`, `flatpak-channel` |

- A backlog track's "Starts after" keeps it from running beside a feature track that
  changes the same code: the GNOME and Android ones run after their app's feature
  tracks, and `android-release` waits for `backlog-android`. `backlog-tooling` is the
  exception: it changes the strings generator and the SDK pins, which every feature
  track only uses, so it waits only for `android-pairing`, which changed the generator.
- `backlog-flaky`'s `waits-` slices rewrite tests across `hoard-core` and
  `hoard-server`. A track that runs beside it writes its tests to
  [the rule](design/tooling.md#tests-and-time) and, when it merges second, takes `main`
  in as below.
- `backlog-waits-lint` adds a clippy ban and `#[allow]`s across every crate. A track
  that merges before it adds no fixed wait; one that merges after it takes `main` in,
  and any new sleep it has (a poll, a production wait) carries its own `#[allow]` with
  a reason, or clippy fails.
- A GNOME track and an Android track share no app code and run side by side. Two
  tracks of one app meet in that app's window and navigation, so they are best run one
  after the other even where the table lets both start.
- `design-gnome-editing` is a design slice: it ends in design files the owner approves
  and writes no app code, so it runs beside any GNOME track. No slice of `gnome-editing`
  starts before it is approved
  ([decision 0016](decisions/0016-app-design-before-app-code.md)). `gnome-editing` waits
  for `gnome-adding` as well, whose `gnome-add-with-options` builds the tag entry it
  reuses ([decision 0066](decisions/0066-gnome-details-are-edited-in-m2.md)), and for
  `source-text`, which renames the item's source under the core's viewer
  ([decision 0077](decisions/0077-an-items-source-is-any-text.md)). `source-text`
  changes the server's fields and items and the records the core reads them into: it
  is small, and waits for `backlog-server-storage`, which is in the same files of the
  API.
- `design-gnome-trash-inbox`, `delete-one-item`, `item-states` and `gnome-trash-inbox`
  build [decision 0081](decisions/0081-gnome-acts-on-the-inbox-and-the-trash-in-m2.md):
  the GNOME app acts on the Inbox and the Trash in M2, one item at a time.
  `design-gnome-trash-inbox` is a design slice, like `design-gnome-editing`: it ends in
  design files the owner approves, writes no app code and runs beside any track, and
  no slice of the two build tracks starts before it is approved
  ([decision 0016](decisions/0016-app-design-before-app-code.md)). `delete-one-item`
  is the one thing the server lacks
  ([decision 0082](decisions/0082-one-trashed-item-can-be-deleted-for-good.md)); it
  touches the server's items, purge and API, which no track in flight changes, and may
  start at once, beside the design. The design cut the build in two (owner,
  2026-12-23,
  [decision 0083](decisions/0083-how-the-gnome-app-acts-on-one-items-state.md)):
  `item-states` is the core's, two slices of subtle work in the shell, the viewer and
  the grid, and waits for the design and for `delete-one-item`, whose call its delete
  uses; `gnome-trash-inbox` is the app's three slices and waits for `item-states`.
  `item-states` touches the two apps only where each matches the viewer's status, one
  arm apiece. `gnome-trash-inbox` meets `gnome-suggestions`,
  `backlog-gnome` and `formats-clients` in the GNOME window, grid and viewer: of each
  such pair, one runs after the other even where the table lets both start.
- `formats-server`, `vm-formats` and `formats-clients` build
  [decision 0071](decisions/0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md):
  Hoard takes only media, in a fixed set of formats, and the server converts into it
  ([server.md](design/server.md#formats)). `formats-server` waits for
  `backlog-server-storage`, whose `probe-and-thumbnails` changes the probe it extends.
  `vm-formats` is a track of its own, started as soon as `formats-server` merges:
  until it merges, an app's upload row for a file the server refuses waits at
  Processing for good, since the core does not yet read `item_refused` (seen by the
  owner, 2026-12-18). `backlog-core`, whose `uploads-hardening` changes the same upload
  list in the core, waits for it (owner's choice, 2026-12-18, over holding
  `formats-server` until `vm-formats` was built on it and over a smaller core fix
  first). `formats-clients` holds slices of both apps, each small and all standing on
  `vm-formats`; it waits for `gnome-adding`, whose `gnome-add` builds the file chooser
  as [gnome-screens.md](design/gnome-screens.md#adding) now describes it and whose
  `gnome-add-progress` builds the upload list that shows a refused file.
  It meets `gnome-editing` in the core's viewer and the GNOME details pane, and
  `backlog-android`'s `android-screens` in the Android viewer's pages: of each such
  pair, one runs after the other even where the table lets both start. M2 does not
  close before both formats tracks have merged: its promise is that what a library
  holds shows on both apps.
- `gnome-dev-copy` builds a development copy of the GNOME app for quick iterations and
  the owner's feedback; CI's Flatpak stays the check
  ([decision 0078](decisions/0078-a-development-copy-of-the-gnome-app.md)). Its slices
  change `hoard-gnome`'s start-up, paths and settings, and add a command to the
  developer client. It meets `gnome-editing`, `formats-clients` and `backlog-gnome` in
  those files: of each such pair, one runs after the other even where the table lets
  both start.
- `pairing-addresses` builds
  [decision 0080](decisions/0080-a-pairing-code-carries-every-address.md): a code
  carries every address, and a library proves itself before it gets a token. It runs
  through the server, the core and the Android app in one track, since each slice
  stands on the one before and the pairing they change cannot be half done: a server
  that makes the new link and an app that reads the old one do not pair. It waits for
  `backlog-android`, which changes the same pairing code in the Android app; its first
  slice touches only the server and may start before that. Each core slice makes the
  smallest change to the Android app that keeps it building, and leaves its behaviour
  to `android-addresses`. A device paired before keeps working at its one address, and
  is paired again to gain the others. The GNOME app has no slice: the Share dialog
  draws whatever link the server makes, and the owner scanning its denser code is part
  of `android-addresses`.
- `flatpak-channel` builds
  [decision 0099](decisions/0099-ci-publishes-the-flatpak-to-a-signed-remote.md): CI
  publishes the Flatpak to a signed remote an install updates from. Its first slice is
  the server's, the copy of the database before a migration
  ([decision 0100](decisions/0100-the-server-copies-the-database-before-it-migrates.md)),
  and comes first because the owner's install moves to the remote only once it has
  merged. It touches the migration runner and the CI workflow, which no track in flight
  changes, and may start at once. `flatpak-remote` waits, inside the track, for what
  only the owner can do: Pages turned on, the key made and its secret added.
- Tracks meet each other in `Cargo.lock`, `docs/design/dependencies.md`, the checked-in
  OpenAPI document, the numbered migrations, the decision index, `strings/catalog.toml`
  and the files generated from it, and each app's tracks in its manifest, its build
  files and its list of keys or icons. `main` takes only a branch that is up to date
  ([tooling.md](design/tooling.md#the-repository)): the second to merge takes `main` in
  and renumbers its migrations and decision records, and CI runs the check again.
- Every slice adds the strings its screen shows to the catalog, the keys it binds to
  Keyboard Shortcuts (GNOME) and the icons it first draws.
- GUI behaviour on the desktop or a phone usually needs the owner's eyes. What a
  slice's checks could not show is listed under "Not verified" in its pull request.

### Server and core

- [x] `delete-one-item` (large; after `purge-and-media`): `DELETE /api/items/{id}`
  deletes for good one item that is in the Trash, as
  [server.md](design/server.md#trash) gives it
  ([decision 0082](decisions/0082-one-trashed-item-can-be-deleted-for-good.md)): under
  `empty_trash`, in the request, behind the store's gate and through the `purge`
  batch's code, with its notice and `not_trashed`; the OpenAPI document; the core's
  call; a command in the developer client. Large for what it deletes: files, in a
  race with commits and the `purge` job.
- [x] `items-ready` (large): an item appears in no list, search or count until it is
  ready ([decision 0057](decisions/0057-an-item-appears-once-its-thumbnails-are-made.md),
  [server.md](design/server.md#items)): the item's processing state, with a migration
  that makes every existing item ready and remakes the places' indexes;
  `hoard_api::Item::processing` and the OpenAPI document; every grid's, search's and
  count's filter; the runner's ending-write hook, through which whichever of `probe`
  and `thumbnails` ends second sets the item ready and announces it with the
  committing device; the ready sweep at server open; and no notice naming a processing
  item. Takes issue #108's notice for a second item sharing a blob.
- [x] `upload-waits-ready` (large; after `items-ready`): the core's upload list keeps a
  file Processing from its commit until its item is ready, a file a processing item
  already holds included, learning it from the event stream with no timer of its own;
  a batch ends only then; `finishing` for a full bar while files are still processed
  ([core.md](design/core.md)).

- [x] `format-set` (large; after `probe-and-thumbnails`): the server judges every new
  file ([server.md](design/server.md#formats),
  [decision 0071](decisions/0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)).
  The probe finds each version's format in the set, convertible or neither, by a rule
  over ffprobe's report that this slice writes into
  [the set](design/server.md#the-set). A file that is neither is refused: its
  processing item is removed, with the blobs nothing else names. Kinds are image,
  animation, video and audio in the schema, the API, the OpenAPI document and the query
  language, the commit's guess follows, and the core's records follow the API's kinds
  so that the workspace builds. The probe's ending write enqueues `thumbnails`. Its
  plan settles what the migration does with rows the new schema cannot hold.
- [x] `refused-files` (large; after `format-set`): a refusal is told and is the only
  other ending ([From a file to a ready item](design/server.md#from-a-file-to-a-ready-item)).
  Every stream that would have been told of the item becoming ready is told of its
  refusal, with the reason; a `probe` that fails for good, or that the runner fails
  itself, refuses its item, and the ready sweep refuses where it would have made such
  an item ready. Its plan settles the event's shape and how a device that missed the
  notice learns the reason (with issue #198).
- [x] `convert-pictures` (large; after `refused-files`): the `convert` job and the
  original ([From a file to a ready item](design/server.md#from-a-file-to-a-ready-item)).
  A still picture outside the set becomes PNG or AVIF and an animation animated WebP;
  the conversion is the page's default version and the file as added its original, a
  marker on a version in the schema and the API; the item is ready when its last job
  has ended, its thumbnails made of the default version; a conversion that ends any way
  but in success refuses the file; adding a converted file again finds its original.
  Its plan settles how a JPEG XL is read for whether it is lossless or holds a
  recompressed JPEG, what a conversion keeps of a picture's colour profile and
  metadata, and it measures the AVIF's quality setting.
- [x] `convert-video-and-sound` (large; after `convert-pictures`): a video outside the
  set becomes AV1 by SVT-AV1 with Opus sound in MP4, its streams that are in the set
  copied and a file with only a wrong container repackaged; sound becomes FLAC or Opus,
  or is repackaged when only its container is outside the set. One conversion runs at
  a time, reports its progress in a way a client can tie to its item, and starts over
  after a stop. It measures SVT-AV1's preset and quality on the owner's desktop, as
  [decision 0011](decisions/0011-avif-kept-after-measurement.md) did for thumbnails,
  writes the cost into [server.md](design/server.md#converting), and settles what a
  conversion keeps of further sound and subtitle streams, of tags and cover art, and
  of high dynamic range.
- [x] `source-text` (medium; after `purge-and-media`): an item's source is any text
  ([decision 0077](decisions/0077-an-items-source-is-any-text.md),
  [data-model.md](design/data-model.md#fields)): `PATCH /api/items/{id}/fields` sets
  `source` by a string, as it sets `artist`, the empty string clearing it; the item's
  `source_url` becomes `source` in the API and, by a migration, in the database, and
  the core, the developer client and both apps follow the name. Both apps' details go
  on showing a source that is an `http` or `https` address as a link and any other as
  text.
- [x] `vm-formats` (large; after `convert-video-and-sound`, its own track): the core follows
  ([core.md](design/core.md)): the viewer's item carries its original, with its type's
  name and size in the details; the upload list fails a file the library refused with
  which of the two reasons, learned from the event stream, a row waiting on another
  upload's item included, and its Processing row says a file is being converted, with
  the conversion's progress; no row is left at Processing with nothing to end it (the
  owner's `.txt` on 2026-12-18 sat there, and Cancel All did nothing); the GNOME and
  Android upload lists show a refused row with the failed row they already have, so
  neither app hangs before `formats-clients`; `hoard-dev` shows an original and a
  refusal. Its plan also looks at the list's header saying "Adding 0 of 1" over two
  rows in the same case. Large because
  it changes what the upload list's waiter does with the event stream, as
  `upload-waits-ready` did. Its plan settles what a folder's walk does with files
  whose names say they are not media.

### GNOME

Built to [gnome-screens.md](design/gnome-screens.md), on the engineering in
[gnome.md](design/gnome.md).

- [x] `gnome-flatpak` (medium): `hoard-gnome` is a libadwaita application that opens an
  empty window, and CI builds it and `hoard-server` into one Flatpak from a manifest and
  uploads the bundle ([decision 0009](decisions/0009-flatpak-built-in-ci.md)). It
  settles how the check command, CI and the Flatpak SDK each compile the app, how the
  SDK's Rust is kept compatible with the pinned toolchain, and whether the CI image is
  pinned by digest ([tooling.md](design/tooling.md#flatpak)). The app's icon is a
  placeholder (issue #46).
- [x] `gnome-bundled-server` (large; after `gnome-flatpak`): opening the app starts the
  bundled server on the library's directory as its child and makes the core over its
  local socket; a server that exits is started again, up to three times in a row; Ctrl+Q
  stops it cleanly. The starting, could-not-start and stopped pages, with Try Again and
  Copy Details ([Starting](design/gnome-screens.md#starting),
  [decision 0002](decisions/0002-app-supervises-bundled-server.md)).
- [x] `gnome-window` (medium; after `gnome-bundled-server`): [the
  window](design/gnome-screens.md#the-window): the sidebar with All, the Inbox and its
  count, Tags and the top-level collections; the content header; the 700 sp breakpoint;
  the main menu, Keyboard Shortcuts and About; the window's size remembered. The content
  is empty until `gnome-grid`.
- [x] `gnome-background` (medium; after `gnome-window`): closing the window hides the
  app when background running is allowed and quits it otherwise
  ([decision 0010](decisions/0010-quit-on-close-when-background-refused.md)); the line
  of status in Background Apps and its close button; Preferences, with Run in
  Background, Start at Login and the library's status and location
  ([Preferences](design/gnome-screens.md#preferences),
  [gnome.md](design/gnome.md#background-permission)). Takes issue #8.
- [x] `gnome-share-dialog` (medium; after `gnome-background`): [Share With Other
  Devices](design/gnome-screens.md#share-with-other-devices): the switch, the addresses,
  the add-a-device code as a QR code and a link, its countdown and renewal, and the
  toast naming a device that used it; its row in Preferences, and "Shared on the
  network" in Background Apps.
- [x] `gnome-share-dialog-fit` (medium; after `gnome-share-dialog`): the owner's review
  of #169 (2026-12-10): Share With Other Devices as tall as its content, 520 wide, the
  QR code about 260 across on a white rounded square in a card that follows the light
  or dark style.
- [x] `gnome-grid` (large; after `gnome-window`): All and the Inbox are
  [grids](design/gnome-screens.md#a-grid): the list model over the core's grid, tiles
  with thumbnails and badges at the four sizes' columns, the visible tiles loaded first,
  the keyboard, reloading, every state of All and the Inbox, and the place and position
  last shown restored ([gnome.md](design/gnome.md#grid)). Takes issue #18.
- [x] `gnome-places` (medium; after `gnome-grid`): collections and tags are places:
  folder tiles before the items, the Tags top level, the path bar and the count, back,
  forward and up, the sidebar's row following, and the New Items pill.
- [x] `gnome-view-options` (medium; after `gnome-grid`):
  [view options](design/gnome-screens.md#view-options): the sort and its direction as
  the core lists them, Shuffle Again, and the tile size, kept on this computer.
- [x] `gnome-search` (medium; after `gnome-places`):
  [search](design/gnome-screens.md#search): the entry, typing in the grid, the scope
  switch, the line above the results, a mistake underlined with its reason
  in words, the search bar of a narrow window, the 500 sp breakpoint (owner's choice,
  2026-12-10: the first slice with something to move there), and a search as an entry in
  back and forward. Takes issue #88. Suggestions are `gnome-search-suggestions`
  (owner, 2026-12-11).
- [x] `gnome-search-suggestions` (medium; after `gnome-search`):
  [suggestions](design/gnome-screens.md#suggestions): the popover hung from the entry,
  Up and Down, Tab completing, and Escape closing it first. Takes issue #226.
- [x] `gnome-viewer` (medium; after `gnome-grid`):
  [the viewer](design/gnome-screens.md#the-viewer) for pictures: the page over the
  library, always dark; the file replacing the enlarged thumbnail; zoom and pan;
  previous and next; the header and controls that hide; fullscreen; its states.
- [x] `gnome-details` (medium; after `gnome-viewer`, `gnome-places`):
  [details](design/gnome-screens.md#details) as a pane beside the media and a sheet in
  a narrow window; a chip goes to its tag or collection and back returns to the item.
- [x] `gnome-playback` (large; after `gnome-viewer`): a video or a sound plays in the
  viewer through GStreamer with the device's token on its requests: the control bar,
  volume, subtitles, the playback menu (speed, audio track, repeat), the narrow
  layout, and the page for a video or a sound this computer cannot decode. Closing the
  window stops what is playing.
- [x] `gnome-item-actions` (medium; after `gnome-details`):
  [the tile's menu](design/gnome-screens.md#the-tiles-menu) and the viewer's item menu:
  Open, Details, Copy and Open in Another App, with the file fetched into the app's
  cache first.
- [x] `gnome-viewer-wheel` (medium; after `gnome-item-actions`): the viewer's scroll
  wheel goes to the previous or next item, or zooms a picture, as Preferences' new
  [Scroll Wheel](design/gnome-screens.md#preferences) row chooses; a touchpad steps only
  after a deliberate distance (owner, 2026-12-15). Takes issue #250.
- [x] `gnome-viewer-double-click` (medium; after `gnome-viewer-wheel`): a double-click
  on the viewer's media goes fullscreen on a picture, a video and a sound alike, in
  place of the picture's fit and 100 % toggle, and Ctrl+1 shows a picture at 100 %
  ([decision 0068](decisions/0068-a-double-click-in-the-viewer-is-fullscreen.md); owner,
  2026-12-15).
- [x] `gnome-add` (medium; after `gnome-places`): files and folders are
  [added](design/gnome-screens.md#adding) from the add button and its menu, by a drop on
  the window and by pasting, start uploading at once, and join the regular collection
  being shown.
- [x] `gnome-add-progress` (medium; after `gnome-add`, `gnome-viewer`,
  `gnome-background`): [progress](design/gnome-screens.md#progress) at the sidebar's
  foot or in the narrow header, the list with each file's state, Cancel, Try Again and
  Show; the toast or notification when a batch has finished; the question before a quit
  that would stop uploads, and "Adding 5 files" in Background Apps.
- [x] `gnome-add-with-options` (medium; after `gnome-add`):
  [Add With Options](design/gnome-screens.md#add-with-options): the dialog gathers
  files and folders, takes tags, new ones included, and regular collections, and adds
  with them.
- [x] `gnome-new-collection` (medium; after `gnome-places`, `gnome-add`):
  [a collection is made](design/gnome-screens.md#making-a-collection) from the
  sidebar's plus, the add menu and Shift+Ctrl+N, and shown
  ([decision 0031](decisions/0031-gnome-design-changes-three-points.md)). Takes issue
  #142.
- [x] `gnome-formats` (medium; after `vm-formats`, `gnome-add-progress`,
  `gnome-item-actions`): Open Original in Another App… in
  [the tile's menu](design/gnome-screens.md#the-tiles-menu) and the viewer's, for an
  item whose file the library converted; Original in the details' File group; the
  upload list's rows for a refused file and for one being converted; the sidebar's foot
  says how many files a folder's walk passed over (`passed_over`). The page and the
  tile icon for a file that is not media are removed, with their strings and tests.
- [x] `gnome-animations` (medium; after `gnome-viewer`): GIF and animated WebP play in
  the viewer, as the set promises of every client
  ([gnome.md](design/gnome.md#images)), and Space or a click pauses them. Takes issue
  #227.
- [x] `design-gnome-editing` (extra large; after `gnome-details`): a design slice. The
  details pane while it is edited is approved, with mockups, in
  [gnome-screens.md](design/gnome-screens.md#details): tags added with suggestions and
  removed, a new tag made by typing its name; the title, the description, the built-in
  fields a person sets and the values of custom fields, each by its type; how an edit
  saves itself, and how one that fails or is overtaken from another device shows; the
  keyboard, in the pane and in the narrow window's sheet; what someone who may not edit
  sees. It also settles, in [interaction.md](design/interaction.md) and
  [core.md](design/core.md), what the core's viewer offers for an edit, for both apps
  ([decision 0066](decisions/0066-gnome-details-are-edited-in-m2.md)).
- [x] `vm-item-editing` (large; after `design-gnome-editing`): the core's viewer edits
  the item it shows, as [core.md](design/core.md#editing-an-item) gives it: commands
  that add and remove a tag and set and clear a field, each naming its item by id and
  answering with a typed reason when it fails; the details listing every field the library has, with its type,
  its choices, whether it can be edited and the address a value opens when it is a web
  address, the source as text among them; the shell's abilities to edit and to make
  tags; edits shown at once, sent in order, read again and carried through a step and
  a dropped future; and a grid under an open viewer that meets this device's own edit
  as it meets another device's, in place. Both apps' details go on showing only the
  fields that have a value, in the fields' new order. A command
  for each in the developer client.
- [x] `gnome-details-tags` (medium; after `vm-item-editing`, `gnome-add-with-options`):
  someone who may edit sees [the form that takes edits](design/gnome-screens.md#editing-the-details),
  its rows kept from item to item, and adds and removes tags in it
  ([Tags in the details](design/gnome-screens.md#tags-in-the-details)), in the tag
  entry `gnome-add-with-options` built: suggestions, a new tag made by typing its
  name, a chip's Remove, Ctrl+T, and a pick that could not be saved
  ([An edit that is not saved](design/gnome-screens.md#an-edit-that-is-not-saved)).
  Page Up and Page Down step from inside the details, in either form, with the focus
  kept and the form staying while the next item's details are read
  ([From item to item](design/gnome-screens.md#from-item-to-item)); quitting waits for
  an edit on its way ([Saving](design/gnome-screens.md#saving)); and Escape takes
  its new order ([Keys in the details](design/gnome-screens.md#keys-in-the-details)).
  The title, the description and the fields show as they did until the next two
  slices.
- [x] `gnome-details-text` (medium; after `gnome-details-tags`): the rows that are
  typed in: [Title and Description](design/gnome-screens.md#title-and-description),
  and a text, the source, a web address and a number among
  [the fields](design/gnome-screens.md#a-row-for-each-type-of-field), every field of
  those types having its row, a link opened by its button. [Saving](design/gnome-screens.md#saving) on Enter and on
  leaving, Escape putting back, text that is not valid or not saved with its note and
  Try Again, text dropped when its item is left, and
  [a change from another device](design/gnome-screens.md#a-change-from-another-device)
  while typing.
- [x] `gnome-details-picks` (medium; after `gnome-details-text`): the rows that are
  picked from: the rating's stars, [a date](design/gnome-screens.md#a-date) with its
  popover, a yes or no and a single choice
  ([A row for each type of field](design/gnome-screens.md#a-row-for-each-type-of-field)),
  each saving when the pick is made, with its toast when it could not be saved. With
  it every field has its row, and
  [the narrow sheet](design/gnome-screens.md#editing-in-the-narrow-sheet) is checked
  with all of them.
- [x] `design-gnome-trash-inbox` (extra large; after `gnome-item-actions`): a design
  slice. Acting on one item's Inbox and Trash state is approved, with mockups, in
  [gnome-screens.md](design/gnome-screens.md): Move to Trash and Mark as Triaged in the
  viewer and on an item in the grid, with no selection, in a way M3's selection grows
  from; what the viewer and the grid show once the item has left the place; the Trash
  in the sidebar for those who may see it, its grid, its empty state and what its
  viewer and details offer; Restore; Delete for an admin, and Empty Trash with the
  purge job's progress, each with what it asks before it destroys; the keys; what a
  role that may not triage, or may not delete, sees; and each failure. It also
  settles, in [interaction.md](design/interaction.md) and
  [core.md](design/core.md), what the core's viewer, grid and shell offer for these,
  for both apps
  ([decision 0081](decisions/0081-gnome-acts-on-the-inbox-and-the-trash-in-m2.md)).
- [x] `vm-item-states` (large; after `design-gnome-trash-inbox`, `delete-one-item`):
  the core changes an item's state as
  [core.md](design/core.md#an-items-state) gives it: the shell's commands that move an
  item to the Trash, restore it, mark it triaged, put it back in the Inbox, delete it
  for good and ask for the Trash to be emptied, each answering a `StateError`, taken at
  its first poll and sent in order; the abilities `triage` and `delete_for_good`;
  `ShellState::emptying`, made from the `purge` job's events; the viewer's item saying
  whether it is in the Inbox and in the Trash, and `ViewerStatus::Trashed` apart from
  `Gone`, which each app shows as it shows `Gone` until its own slice. A command in the developer client for any call that has none.
- [x] `vm-viewer-run` (large; after `vm-item-states`): a grid under an open viewer
  keeps each item this device took out as departed, at its position, reads on past it
  with nothing skipped or shown twice, takes it back at an undo, meets its own
  command's notice whichever of notice and answer comes first, keeps the departed over
  a reload, and forgets them and reloads in place when its last viewer is dropped, with
  no pill;
  `ViewerState::tile_after` says where the item will be then; a grid with no viewer
  reloads at a command's answer when no notice did it
  ([core.md](design/core.md#an-items-state), "The grids, with no viewer open" and "A
  grid under an open viewer", which also says what is not followed: issue #315).
- [x] `gnome-item-states` (medium; after `vm-viewer-run`): Move to Trash and Mark as
  Triaged, on a tile and in the viewer, with their keys, toasts and Undo, what the grid
  and the viewer do after, the page In the Trash with its Restore, each failure, what each role sees,
  the two keys in Keyboard Shortcuts and the wait at quitting: all of
  [An item's state](design/gnome-screens.md#an-items-state) and, for an item that is
  not in the Trash, what it adds to the
  [tile's menu](design/gnome-screens.md#the-tiles-menu), the viewer's
  [header](design/gnome-screens.md#header), [item menu](design/gnome-screens.md#the-two-menus)
  and [states](design/gnome-screens.md#states-1).
- [x] `gnome-trash-place` (medium; after `gnome-item-states`): the Trash is a place in
  the sidebar for someone who may see it, with its header, its grid and order, the row
  above the grid with its count, its empty state, its tile's menu, Restore, and its
  viewer with details that only show: what the tile's menu, the viewer's header and
  its item menu hold for an item in the Trash, but Delete Permanently…
  ([The Trash](design/gnome-screens.md#the-trash): Its grid, Restore, The Trash's
  viewer, The narrow window (1, 2)). [gnome.md](design/gnome.md) no longer says that
  the app never shows the Trash.
- [x] `gnome-delete-for-good` (medium; after `gnome-trash-place`): for an admin, Delete
  Permanently on an item in the Trash and Empty Trash with its progress, each asking
  first at any width, with the Delete key in the Trash, and what each says when it
  fails ([Delete Permanently](design/gnome-screens.md#delete-permanently),
  [Empty Trash](design/gnome-screens.md#empty-trash)).

### Development copy

A development copy of the GNOME app runs beside the owner's primary install, holds only
test libraries, and shows a session's change on the owner's desktop within about a
minute ([gnome.md](design/gnome.md#development-copy),
[tooling.md](design/tooling.md#the-development-copy)). It is for prototyping and the
owner's feedback, never evidence: CI's Flatpak is the check
([decision 0078](decisions/0078-a-development-copy-of-the-gnome-app.md)).

- [x] `design-gnome-dev-copy` (design slice, written by the track's orchestrator on the
  large model and reviewed on the extra-large, owner's choice 2026-12-17): the development copy, and
  the rule that CI's Flatpak stays the check, written into this roadmap, decision 0078,
  [gnome.md](design/gnome.md#development-copy) and
  [tooling.md](design/tooling.md#the-development-copy).
- [x] `gnome-dev-profile` (medium; after `design-gnome-dev-copy`): a cargo feature
  `devel` on `hoard-gnome` gives the app id `dev.beaw.Hoard.Devel`, the `hoard-devel`
  folders for the library, the store, the settings and the originals, the resource base
  path kept at `/dev/beaw/Hoard`, libadwaita's striped `devel` header bar, and no
  background running or `--background` option. Built without it, the app is unchanged.
- [x] `dev-seed` (medium; after `gnome-dev-profile`): `hoard-dev seed` fills a library
  through its running server with generated pictures, videos, tags and collections;
  `--reset` empties the library first, sensitive and still-processing items included,
  through the server's new count of processing items (`GET /api/items/processing`). It
  takes only a local socket inside a `hoard-devel` folder.
- [x] `gnome-dev-run` (medium; after `dev-seed`): one command builds `hoard-gnome` with
  `devel` and `hoard-server`, stops the running development copy cleanly, waits for it
  to leave the session bus, and starts the new one detached from the session, or says
  why it could not; `--fresh` starts it on empty folders; it reopens the item that was
  open in the viewer as well as the place and window size the app keeps; it reloads
  `style.css` from the source folder when the file changes.

### Android

Built to [android-screens.md](design/android-screens.md), on the platform in
[android.md](design/android.md). The first slice replaces the skeleton's one screen.

- [x] `android-foundation` (large): the app makes the core with its OkHttp client, a
  store for device tokens backed by the Keystore and its own directory, and wraps the
  core's listeners as Flows; with it come the theme, Navigation 3, the network
  configuration ([android.md](design/android.md#network)) and the splash screen. While
  no library is paired it opens on [the first pairing
  screen](design/android-screens.md#the-first-screen), in the skeleton's place. The
  app's icon is a placeholder (issue #46). It settles how one text takes Android's
  capitals and GNOME's in the strings catalog ([strings.md](design/strings.md#open)).
  Takes issue #73.
- [x] `android-pair-with-link` (medium; after `android-foundation`):
  [Pair with a link](design/android-screens.md#pair-with-a-link), the confirmation,
  the pages for when pairing does not work, and `hoard://pair` links from other apps
  ([decision 0036](decisions/0036-pairing-links-use-the-apps-own-scheme.md)).
- [x] `android-local-network` (medium; after `android-pair-with-link`): the rule for
  which addresses are local; the permission asked before the first request to one, its
  refused page, and the check when a local address times out
  ([the local network](design/android-screens.md#the-local-network),
  [decision 0013](decisions/0013-local-network-permission-when-needed.md)). Takes
  issue #14.
- [x] `android-scanner` (medium; after `android-pair-with-link`):
  [scanning](design/android-screens.md#scanning) a pairing code with the camera: the
  viewfinder, the torch, a code that is not Hoard's, and the camera refused.
- [x] `android-library-frame` (medium; after `android-local-network`,
  `android-scanner`): a paired library opens on [its
  frame](design/android-screens.md#the-top-level): the four places in a bar or a rail by
  width, the search bar with the avatar, the Inbox's badge, [the account
  list](design/android-screens.md#the-account-list) with switching and Pair with another
  library, and the pages and banner for a library that does not answer or no longer
  accepts this device. The places are empty until `android-grid`.
- [x] `android-settings-and-about` (medium; after `android-library-frame`):
  [Settings](design/android-screens.md#settings), with this device's name and Forget
  this library for each paired library, and
  [About Hoard](design/android-screens.md#about-hoard).
- [x] `android-grid` (medium; after `android-library-frame`): All and the Inbox are
  grids: [tiles](design/android-screens.md#tiles) with thumbnails and badges at the four
  sizes' columns, pulling down to reload, the New items pill, every
  [state](design/android-screens.md#a-grids-states) of All and the Inbox, and the place
  and position last shown restored.
- [x] `android-places` (medium; after `android-grid`):
  [Collections and Tags](design/android-screens.md#collections-and-tags): their top
  levels of folder tiles, a place's top bar, folder tiles before the items, and each of
  the four places keeping its own back stack.
- [x] `android-grid-fixes` (medium; after `android-places`): folder tiles are the item
  tiles' square ([decision 0059](decisions/0059-android-folder-tiles-are-the-item-tiles-square.md));
  a place's grid that failed is read again once the library is paired again; and
  scrolling a grid keeps up with the phone's display, measured on the owner's phone.
  Found by the owner on the phone, 2026-12-11.
- [x] `android-view-options` (medium; after `android-grid-fixes`):
  [view options](design/android-screens.md#view-options) as a sheet or a card, with the
  sort, its direction and the tile size, and
  [the scroll handle](design/android-screens.md#the-scroll-handle) with its label.
- [x] `android-search` (medium; after `android-view-options`; its own track since
  [decision 0059](decisions/0059-android-folder-tiles-are-the-item-tiles-square.md)):
  [search](design/android-screens.md#search): typing full screen or in a panel, scope
  chips, suggestions, recent searches, a mistake underlined with its reason in words,
  and the results screen. Takes issue #88, with `gnome-search`.
- [x] `android-viewer` (large; after `android-grid`): [the
  viewer](design/android-screens.md#the-viewer) for pictures: the pager over the grid,
  the tile growing into it, zoom and pan, which gesture wins, the bars, swiping down to
  close, the mouse and keys, its states, and Open in another app.
- [x] `android-details` (medium; after `android-viewer`, `android-places`):
  [details](design/android-screens.md#details) as a sheet that is not modal and, from
  840 dp, a pane; a chip goes to its tag or collection.
- [x] `android-playback` (large; after `android-viewer`): a video or a sound plays in
  the viewer from a Media3 player in a media session service:
  [the controls](design/android-screens.md#video), the menu (subtitles, speed, audio
  track, repeat), Turn, and the page for a video or a sound this device cannot decode.
- [x] `android-background-playback` (large; after `android-playback`):
  [playing with Hoard out of sight](design/android-screens.md#playing-with-hoard-out-of-sight):
  a sound, and a video's sound, play on while the viewer is the open screen; Android's
  media controls; headphones, calls and other players.
- [x] `android-viewer-fixes` (medium; after `android-background-playback`): what the
  owner found in the viewer on 2026-12-16. A video the device cannot decode says "Can't
  play" with its codec named, never "The library did not answer". A video or a picture is
  fitted from its first frame, with no flash of a larger size. A state's page fades as
  the viewer closes, instead of resting on the shrinking thumbnail.
- [x] `android-banner` (medium; after `android-viewer-fixes`): the connection banner goes
  as soon as the library answers again, and sits above the search bar, its error
  container colour under Android's status bar (owner, 2026-12-16).
- [x] `android-formats` (medium; after `vm-formats`, `android-details`): Open original
  in another app in [the viewer's menu](design/android-screens.md#open-in-another-app),
  for an item whose file the library converted, and the original's format and size in
  the details. The page and the tile icon for a file that is not media are removed,
  with their strings and tests. The owner adds a JPEG XL picture and a 4:4:4 WebM and
  sees both on the phone.
- [x] `android-release-build` (medium; after `android-addresses`, `android-background-playback`,
  `android-banner`, `android-search`, `android-details`, `android-settings-and-about`,
  `android-pairing-hardening`, `android-screens`): a minified release build runs on the
  owner's phone, signed with the debug key: the keep rules for JNA, the bindings and the
  saved back stack, the ABI that ships, and a run on a 16 KB system if one can be had
  ([android.md](design/android.md#open)). CI builds and checks the release APK. Takes
  issues #12, #13 and #14.
- [x] `android-release-signing` (large; after `android-release-build`): a pushed tag `v*`
  on a commit of `main` has CI sign the release APK that its run built, in a workflow of
  its own with the key in an environment that admits only `main`
  ([decision 0102](decisions/0102-ci-signs-the-android-release-on-a-tag.md)). CI gains
  the tag trigger that `flatpak-stable` also needs. The slice writes the owner's exact
  steps for the key and the environment. The first signed APK, on the owner's phone, is
  seen after the merge. Large for who can reach the signing key, a security check.

### Pairing over every address

Takes issue #298. The design is [auth.md](design/auth.md#proving-the-library),
[server.md](design/server.md#listening), [core.md](design/core.md#addresses) and
[android.md](design/android.md#network).

- [x] `prove-and-addresses` (large; after `backlog-core`): `server-info` gives the
  library's ID; `POST /api/prove` answers a challenge with the hash keyed by the
  device's token hash, and for an unknown device with one that matches no one;
  `GET /api/me` gives the listener's addresses. The link stays as it is. Large for the
  proof, a security check of Hoard's own.
- [x] `core-pairing-addresses` (large; after `prove-and-addresses`): the server's links
  name every address the listener reports, as `to`, and the core reads them in the
  same change, saying of an older link that the library needs updating; `look` and
  `pair` ask every address at once and go on at the one chosen, with the platform's
  gate holding addresses back; a library is kept by its ID with all its addresses, in
  `libraries.json` version 2, version 1 read as it is; the developer client follows.
  Large for the choice among addresses asked at once.
- [x] `core-address-choice` (large; after `core-pairing-addresses`): a paired library's
  address is chosen by proof before any request carries the token, again when a
  request cannot connect and when the platform says the network changed; a 401 is
  believed only after a proof; a failed proof with the library's ID, once nothing
  passed, is no longer paired, until the next choice; the addresses in `me` are merged
  into those kept; the connection says which addresses were held back. BLAKE3 joins
  the core. Large for the rule that no token goes to an address that has not passed.
- [x] `android-addresses` (medium; after `core-address-choice`, `android-screens`): the
  app's gate holds back local addresses without the permission, the prompt comes when
  nothing else answered, at pairing by itself and later from its page, and the app
  says when the network changed; No answer names every address tried; an older
  library's link has its page; pictures and playback follow a change of address, and
  what is cached is kept across it. The owner pairs from the Share dialog's code at
  home with Tailscale off, opens the library away with it on, and back
  ([the local network](design/android-screens.md#the-local-network)). What issue #14
  leaves to observe is tried where the owner's devices allow. The local network's page
  covers every place and can be dismissed to a banner with its button (decision 0098).

### Backlog

Each slice closes the group of issues on its line, which the hygiene pass of 2026-12-10
made by the code they touch; it takes no others unless the owner adds them with its
plan. Its plan settles the design questions those issues raise with the owner first.
The `waits-` slices close no group: three remove the fixed waits that
[decision 0056](decisions/0056-no-test-waits-a-fixed-time.md) bans, each plan settling
what replaces them, and `waits-lint` adds the lint that holds the rule
([decision 0058](decisions/0058-the-no-fixed-waits-lint-is-a-track-of-its-own.md)).

- [x] `flaky-tests` (large): the five tests that fail under load pass reliably, each
  waiting for the state it checks rather than for a time or an order the scheduler
  picks. Takes issues #90, #97, #125, #138 and #160.
- [x] `waits-core-models` (medium; after `flaky-tests`): no test of the sharing, upload
  queue, grid, viewer, shell and libraries view-models waits a fixed time. A request
  gate shared by the fake `HttpClient`s, in `crates/hoard-core/src/http/testing/`, holds
  a chosen request until the test lets it go; a sharing test that needs a code to run out
  is handed one already expired, and a gate holds its renewal; the upload queue's
  `set_add_delay` is gone. The sleeps that keep two
  items' ids apart stay for `waits-server`.
- [x] `waits-core-runtime` (large; after `waits-core-models`): the core's event-stream
  tests run on tokio's paused clock; the tests of `runtime.rs` and `http/mod.rs` wait
  for a signal from the task they watch; the HTTP conformance suite
  (`http/testing/cases.rs`) shows that no further request came with a sentinel request,
  and measures time only in its cases for a time limit. Takes the timing point of issue
  #71.
- [x] `waits-server` (medium; after `waits-core-runtime`): no test of `hoard-server` or
  `hoard-gnome` waits a fixed time. A sentinel replaces `quiet_for`, `no_run_within`,
  `is_quiet`, `woken`, `completes`, `notices` and the waits like them; the blob pin gate
  has hooks a test waits on; the job tests drive the jobs' due times; items made in a
  row get distinct ids without a sleep, in the core's tests too;
  `one_core_is_made_at_a_time` holds its listener at a barrier.
- [x] `waits-lint` (medium; after `waits-server`): clippy's `disallowed-methods` bans
  `tokio::time::sleep`, `tokio::time::sleep_until` and `std::thread::sleep`, with each
  production sleep, each poll and each fake's sleep on a paused clock allowed by name
  ([tooling.md](design/tooling.md#tests-and-time),
  [decision 0058](decisions/0058-the-no-fixed-waits-lint-is-a-track-of-its-own.md)).
- [x] `tooling-pins` (medium; after `android-scanner`): the Android SDK packages are
  pinned in one place; the strings catalog takes labels on plurals and handles its
  title-case edge cases; `core_version` is used or removed. Takes issues #26, #154 and
  #158 (#27, cargo-deny's version, went to `ci-off-docker-hub`).
- [x] `ci-off-docker-hub` (medium): no CI job pulls from Docker Hub without
  credentials. The check job's Ubuntu image comes from `mirror.gcr.io` by the same
  digest, and the deny job installs cargo-deny's release binary at the version
  `CARGO_DENY_VERSION` names, in place of cargo-deny's action. Takes issues #257 and #27.
- [x] `server-organising` (medium): the hardening the reviews of items, tags,
  collections and custom fields found; a saved sort that survives a field key's rename;
  `hoard-api`'s doc comments matching the behaviour. Takes issues #50, #55, #74, #78,
  #83, #91 and #178.
- [x] `names-and-values` (medium; after `server-organising`): names and values fold and
  compare one way: whether names are normalized, word starts in tag suggestions, text
  order, and the edges of reading values. Takes issues #69, #87, #92 and #103.
- [x] `search-cost` (medium; after `names-and-values`): search, tag suggestions and the
  Trash's field sorts measured at 1M items and made fast where they are not; the
  full-text table keyed on something a `VACUUM` keeps. Takes issues #85, #86, #93 and
  #102.
- [x] `server-storage` (medium): tus uploads, ingest's recovery of a failed commit, old
  pairing codes pruned, the command-line invite's errors, and binary bodies in the
  OpenAPI document. Takes issues #57, #58, #64, #96 and #117.
- [x] `purge-and-media` (large; after `server-storage`): a file request racing a purge
  answers 404; reconcile does not delete what a restored database lacks without a
  safeguard; purge and reconcile hardened. Takes issues #120, #122 and #123.
- [x] `probe-and-thumbnails` (medium; after `purge-and-media`): a video's date and
  rotation, and an AVIF's alpha. Takes issues #105 and #109 (#108 is delivered by
  `items-ready`). Probing again (#106) waited until `formats-server` had settled what a
  probe does to a ready item (owner, 2026-12-16).
- [x] `probe-metadata` (large; after `formats-server`): the probe reads the metadata it
  does not read yet ([decision 0092](decisions/0092-what-a-files-own-metadata-fills.md)):
  a photo's title, description, artist, rating and date from XMP, IPTC and EXIF, a
  sound's or video's description, and a sound's cover art, saved as its cover
  attachment; its tests read real camera and software files (HEIC, an `avis` sequence,
  Matroska) as well as written ffprobe reports. Takes issues #106, whose probing again
  is dropped: a probe runs once, on a new item (owner, 2026-12-17), #275 and #280.
- [x] `album-field` (medium; after `probe-metadata`): `album`, a built-in text field, in
  the database, the API, the query language, search and the core, filled by the probe
  from a sound's tags, and named in both apps.
- [x] `file-tags` (medium; after `album-field`): the probe tags a new item with the
  library's existing tags that a picture's keywords name (XMP `dc:subject`, IPTC
  Keywords), and ignores the others.
- [x] `server-connections` (large; after `waits-server`, `search-cost`): the network
  listener and the local socket bound slow clients and end their connections at the
  drain deadline, and an event stream ends when its listener closes. Takes issues #52,
  #53, #54, #59, #60 and #66.
- [x] `change-notices` (medium; after `server-connections`): the server announces
  changes to tags, collections, field definitions and a user's role, and the shell,
  the grids and the query editor follow them. Takes issues #68, #75, #80, #99 and #104.
- [x] `core-streams` (large; after `change-notices`): the shell and sharing use the
  library's one shared event stream; the server announces a change to sharing, and
  sharing follows it; the hardening and race tests the reviews of sharing and the shell
  view-model found. Takes issues #81, #98 and #100.
- [x] `stream-hardening` (medium; after `core-streams`): the core's event stream
  hardened against a server that drops at once, a 408 or 429, odd IDs, unbounded
  buffers and settings out of range; `hoard-dev events` tested and stopped cleanly.
  Takes issue #76.
- [x] `uploads-hardening` (medium): the core's uploader and the upload list hardened
  against odd settings, answers and files, with the fault tests they lack. Takes issues
  #113, #114, #115, #116, #128, #129 and #179.
- [x] `core-libraries` (medium; after `uploads-hardening`): the paired libraries
  hardened; typed reasons for a pairing that fails. Takes issues #79 and #159.
- [x] `dev-client-hardening` (medium; after `core-libraries`): the developer client and
  the core's tests hardened. Takes issues #70, #71 and #89. Split from `core-libraries`
  when its plan found some thirty points still open (owner's choice, 2026-12-18).
- [x] `grid-and-query` (medium; after `dev-client-hardening`): a grid recovers from a kept
  order the place refuses, forgets the orders of deleted places, and keeps only
  searches the library accepted; the viewer's thumbnail follows its item; the query
  cursor inside an operator or an escape. Takes issues #29, #145, #146, #147, #161 and
  #168.
- [x] `gnome-supervisor` (medium; after `gnome-new-collection`): the bundled server's
  supervision bounds a server that never answers, sees an exit at once, caps a line of
  its output, checks the server is its own child, keeps the starting page across a
  restart and words each exit truly; settings are written safely; dialogs and a second
  quit behave. Takes issues #132, #133, #134, #135, #136, #137, #139, #140 and #141.
- [x] `gnome-background-sharing` (medium; after `gnome-supervisor`): the Background
  portal's calls time out, are checked and tested, and Preferences and Background Apps
  show the present state; the owner sees Start at Login start Hoard windowless; the
  Share dialog draws only the listener's states, keeps its rows, says when a link cannot
  be drawn, and its rules are tested. Takes issues #8, #148, #149, #150, #151, #162,
  #163, #164 and #165.
- [x] `android-pairing-hardening` (medium; after `android-background-playback`): the
  token store, backup, the core made off the main thread, the pairing link and code
  kept safely, a local-network ask that always returns, and body reads' own threads.
  Takes issues #38, #153, #155, #156, #166, #167 and #172.
- [x] `android-screens` (medium; after `android-pairing-hardening`): pages for a core
  that cannot be made and a camera that cannot be opened; the scanner legible over a
  bright picture, not acting twice on a code, and checked on a phone; the first screen
  opening at its buttons. Takes issues #152, #157, #174, #175, #176 and #177.

### Flatpak update channel

An install of the GNOME app updates itself from what CI builds
([decision 0099](decisions/0099-ci-publishes-the-flatpak-to-a-signed-remote.md)). The
design is [tooling.md](design/tooling.md#the-flatpak-remote),
[gnome.md](design/gnome.md#installing-and-updating) and
[server.md](design/server.md#migrations).

- [x] `migration-copy` (medium): before the server applies pending migrations to a
  database that already holds a library, it writes a copy of the database into the
  library and migrates only once the copy is complete; a copy it cannot write stops
  the server; it keeps the newest few
  ([decision 0100](decisions/0100-the-server-copies-the-database-before-it-migrates.md)).
  [server.md](design/server.md#migrations) gains the copies' folder and names and the
  steps that put one back.
- [x] `flatpak-remote` (large; after `migration-copy`, and after the owner has turned
  Pages on and added the key): after a push to `main`, a publishing workflow commits
  the `flatpak` job's build to the app's `main` branch in a signed OSTree repository,
  restores what the remote already holds, and deploys it to GitHub Pages with a
  `.flatpakrepo`, as [tooling.md](design/tooling.md#the-flatpak-remote) gives it, and
  settles what that section leaves to it. Shown by the workflow's run after a push to
  `main`; by the published summary, its signature and the `.flatpakrepo` fetched and
  checked against the key; and by a pull request's run that names the environment
  being refused the key. The slice writes the owner's exact steps for Pages, the
  environment and the key, and waits for them. Large for who can reach the signing
  key, which is a security check.
- [x] `flatpak-stable` (medium; after `flatpak-remote` has merged and its first
  publication has been seen, in a pull request of its own: the owner's choice,
  2026-12-24, because the publishing workflow exists only once it is on `main`): a pushed
  tag `v*` on a commit that is or was the tip of `main` republishes the app's `stable`
  branch and leaves `main` in place, a push to `main` leaves `stable`, and a tag on any
  other commit publishes nothing; the README and [gnome.md](design/gnome.md#installing-and-updating) give
  the commands that add the remote, install `stable`, and move an install that came
  from a bundle or a local build onto it with its library kept. Shown by a tag's run
  and both branches read from the published remote. The owner moves their own
  install and reports; until then that is listed as not verified.

### Release version

- [ ] `release-version` (medium): a tag `vX.Y.Z` gives its number to both apps' About, the
  server's reported version and Android's `versionCode`, and a tag of any other shape fails
  CI; any other build shows `dev`, with its commit when CI built it. Takes the version
  numbers of issue #353.

### Not in M2

Pairing the GNOME app with another library, and with it a store for device tokens on
the desktop (issue #72), is M3's. So is everything
[gnome-screens.md](design/gnome-screens.md) and
[android-screens.md](design/android-screens.md) name as M3's or M4's.

## M3: GNOME complete, Windows basic

Two parts, run side by side. They meet in the server and the core, which both change.

### GNOME complete

Begins with design slices: its screens and flows are detailed and approved before they
are built.

Tag manager and tag tree, collections and smart collections, filing an item into
collections from its details, chips builder, selection and bulk operations (triage and
the Trash over many items among them), multi-file items, slideshows, rotate and crop, custom fields, users and devices,
invites and pairing with other libraries, add by URL, export and import, wtag import,
polish. The server sides of reshaping items, rotate and crop, add by URL, export and
import, and the wtag importer are built here too.

### Windows basic

A Windows client, for friends the owner gives Hoard to
([decision 0084](decisions/0084-hoard-gets-a-windows-client.md)); its design is
[windows.md](design/windows.md), written on 2026-12-23 with nothing built. This part
ends with a basic Windows app submitted to the Microsoft Store: its own library with
the tray icon and sharing, browsing, search, viewing and playing, adding, editing
details, the Inbox and the Trash one item at a time, and pairing with another library.
That is what the GNOME app of M2 does, and pairing.

Its first slices are named here, ahead of the rule that a later milestone stays coarse:
they wait on nothing M2 builds, and what they find decides how the rest is cut
([decision 0084](decisions/0084-hoard-gets-a-windows-client.md)). Their order is by
what each stands on:

- `server-on-windows` (large; takes issue #33): the server builds, runs and passes its
  tests on Windows: the named pipe and [who may open it](design/windows.md#the-local-pipe),
  with the core's client of it, stopping, file permissions, ffmpeg's place. It brings the `windows` job to CI and the
  Windows target to cargo-deny. It needs no C#.
- `spike-windows-package` (large; after `server-on-windows`): an MSIX holding the
  server and ffmpeg behind a throwaway window, its firewall rules, its start at sign-in
  and its link scheme, and a trial submission to the Store. The owner opens the
  developer account first. It needs no bindings.
- `spike-windows-playback` (medium): one file of every video and audio format in the
  set through FFmpegInteropX and a stream of the spike's own, with LibVLCSharp tried if
  it fails. It needs no bindings and no Hoard server.
- `spike-windows-bindings` (large; after `server-on-windows`, and after a release of
  `uniffi-bindgen-cs` supports the pinned UniFFI,
  [decision 0088](decisions/0088-uniffi-upgrades-wait-for-both-generators.md)): C#
  bindings generated on CI's Windows runner and driven from a console program against
  the server. Its first question is how the core is made from C#
  ([windows.md](design/windows.md#building-the-core-in)).
- `spike-windows-grid` (large; after `spike-windows-bindings`): 100,000 tiles in
  `ItemsView` with pictures decoded in Rust, measured on the owner's Windows machine.
- [x] `design-windows` (extra large; a design slice): `windows-screens.md` and its mockups,
  the Windows part of [interaction.md](design/interaction.md), and the format of the
  catalog's third generated file. Its grid and its player wait for those spikes'
  findings; the rest does not.

A spike's programs are thrown away; the CI job, the cargo-deny target and what each
spike writes into [windows.md](design/windows.md) are kept.

Then the Rust the app needs beside the core (proposed as a crate, `hoard-windows`: the
HTTP client, the server's supervision, picture decoding, the secret store), and the
app's screens, built to the approved design. Those are cut into slices and tracks when
the spikes and the design are in.

## M4: Android and Windows parity

Begins with design slices, as M3 does. Everything the GNOME app does, on Android and
on Windows, then polish. The two run side by side.

## Later

Standalone server packaging for an always-on machine; web client with passkeys; macOS
and iOS clients; public share links; casting; media analysis; offline pinning; the
Windows app on ARM64.
