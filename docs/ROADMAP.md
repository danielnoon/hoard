# Roadmap

The order of work. This is the only place "what's next" lives.

- Only the current milestone is broken into slices and tracks. Later milestones stay
  coarse until the one before them finishes, so a change of direction has little to
  invalidate. M2 is the one exception: it was cut while M1's last tracks ran, and its
  slices start as soon as what they stand on has merged
  ([decision 0047](decisions/0047-m2-is-cut-before-m1-finishes.md)).
- A slice's box is ticked in the commit that closes it, on its track's branch.
- A track is **active** or **parked** when a `track/<slug>` branch exists for it; that
  is read from git, never written here.
- Ideas and follow-ups that are not yet slices are GitHub issues. Each hygiene pass
  gives every open one to a slice ("Takes issue #N" on its line), to a **backlog
  track** (`backlog-<slug>`: a track whose slices each close a group of issues), or to
  the owner to close or park
  ([decision 0053](decisions/0053-every-open-issue-gets-an-outcome.md)).
- A slice's line gives the size proposed for its implementer (the Models section of
  [`CLAUDE.md`](../CLAUDE.md)), which the owner confirms with the slice's plan, and the
  slices it stands on.

## Done

- **M0: Foundations** (2026-12-06 to 2026-12-08): the repository, the check command and
  CI; the model-sizing norm; spikes for the Flatpak in the background, the Android
  bindings, the grid at 100k items and AVIF throughput; the Android skeleton; the
  strings catalog. Their findings are in the design files and the decision records.

## M1: Server and core

The current milestone. Everything behind the UI that the basic apps need, exercised by
tests and a small developer command-line client over the core; and, alongside it, the
design of both apps. The tracks of [M2](#m2-basic-clients) that stand only on what has
merged run beside its last tracks.

### Gates

From [decision 0016](decisions/0016-app-design-before-app-code.md). They hold whatever
else changes in this list.

- No view-model slice (`vm-shell`, `vm-library`, `vm-search`, `core-query-editing`, `vm-item`,
  `vm-upload-queue`, `vm-libraries`, `vm-sharing`) holds anything that
  [interaction.md](design/interaction.md#what-each-screen-needs-from-the-core), which
  the owner approved on 2026-12-08, does not give it.
- No GNOME slice of M2 starts before `design-gnome` is approved, and no Android slice of
  M2 before `design-android` is approved. Both are: `design-gnome` on 2026-12-08 and
  `design-android` on 2026-12-09. This gate is met, and it is the only one M1 puts on
  M2: an M2 slice does not wait for M1 to finish, only for the slices on its own
  "after" list ([decision 0047](decisions/0047-m2-is-cut-before-m1-finishes.md)).
- A design slice ends in a design document the owner approves, a written interaction
  model with rendered mockups of the key screens, and writes no app code. No slice of
  M1 draws a screen; the screens are drawn by M2's slices, each to its approved design.
  `android-http-client` is Kotlin that draws none, which the gate does not hold
  ([decision 0019](decisions/0019-adapters-without-a-screen-are-not-gated.md)).

### Tracks

The slices below run in tracks
([decision 0032](decisions/0032-slices-run-in-tracks.md)): one session works a track's
slices in the order given and opens one pull request. A track starts when the tracks
under "Starts after" have merged. Tracks that are free to start may run in parallel,
each in its own session; how many run at once is the owner's call.

| Track | Slices, in order | Starts after |
|---|---|---|
| `design-android` | `design-android` | nothing |
| `items` | `item-model`, `items-api`, `event-stream` | nothing |
| `pairing-and-uploads` | `sharing`, `pairing`, `tus-uploads` | nothing |
| `organising` | `tags`, `collections`, `custom-fields`, `search-execution`, `sorting` | `items` |
| `core-client` | `core-api-client`, `core-events`, `vm-libraries`, `vm-sharing` | `items`, `pairing-and-uploads` |
| `ingest` | `ingest-commit`, `probe-and-metadata`, `derivatives` | `organising`, `pairing-and-uploads` |
| `serving-and-purge` | `media-serving`, `trash-purge` | `ingest` |
| `core-uploads` | `core-uploads`, `vm-upload-queue` | `core-client`, `ingest` |
| `shell-and-query` | `vm-shell`, `core-query-editing`, `vm-shell-android` | `organising`, `core-client`, `design-android` |
| `view-models` | `vm-library`, `vm-search`, `vm-item` | `shell-and-query`, `serving-and-purge` |

- The table follows from the "after" on each slice's line. When a track merged only in
  part, those lines decide what may start.
- `shell-and-query` was split from `view-models` so that its slices, which do not
  need `media-serving`, run before `serving-and-purge` merges (owner, 2026-12-09).

- The slices ticked below ran before tracks, each as its own pull request.
- Tracks meet each other in `Cargo.lock`, `docs/design/dependencies.md`, the checked-in
  OpenAPI document, the numbered migrations and the decision index. `main` takes only a
  branch that is up to date
  ([tooling.md](design/tooling.md#the-repository)): the second to merge takes `main` in,
  renumbers its migrations and decision records, and runs the check again.
- `core-api-client` covers every endpoint on `main` when it finishes. A track that
  merges after it adds the core's call for each endpoint it built, and their command in
  the developer client, in its own pull request.

### Design slices

- [x] `design-interaction-model` (large): the interaction model both apps share is
  approved: every area of v1 and how the user moves between them, laid out coarsely;
  in detail, the flows M2 builds; and the format of the mockups and where they are kept.
- [x] `design-gnome` (extra large; after `design-interaction-model`): the basic GNOME
  app's screens and flows are approved, with mockups, search and Share with Other
  Devices among them
  ([decision 0024](decisions/0024-gnome-m2-gains-search-and-sharing.md)). Takes issue
  #18 as input.
- [x] `design-android` (extra large; after `design-interaction-model`): the basic
  Android app's screens and flows are approved, with mockups. Takes issue #14 as input.

### Server

- [x] `server-skeleton` (large): `hoard-server` starts on a library directory and
  answers a server-info request over the local socket; `hoard-api` holds the types, the
  one error shape and the checked-in OpenAPI document the check command keeps current.
  It sets the patterns every later server slice follows. Takes issue #1.
- [x] `database` (large; after `server-skeleton`): SQLite in WAL mode behind one writer
  and a pool of readers, with numbered migrations.
- [x] `jobs` (large; after `database`): a jobs table whose rows are enqueued in the
  caller's transaction and worked by async tasks, with retries, progress and recovery
  after a crash.
- [x] `blob-store` (medium; after `database`): blobs are stored byte-exact under
  `b3:<hash>` on local disk, behind a seam: written atomically, one per hash, read by
  range.
- [x] `auth-principals` (large; after `database`): users, roles as bundles of
  capabilities, and devices with hashed tokens; every request becomes a principal at the
  boundary, the local socket is trusted as the owner, and each operation declares its
  capability in one place. Users are managed, devices listed and revoked, and the two
  switches for sensitive items (an admin's grant, a device's opt-in) are kept.
- [x] `item-model` (medium; after `auth-principals`, `blob-store`): items, pages,
  versions, attachments, built-in fields, attribution and state (Inbox, sensitive,
  Trash) are in the schema, with the operations on them and time-ordered IDs.
- [x] `items-api` (medium; after `item-model`): items are read and changed over HTTP: a
  grid fetched by position with its total, the state operations (triage, sensitive,
  Trash and restore), and the sensitive filter on every response. Takes issue #19.
- [x] `media-serving` (medium; after `items-api`, `derivatives`): originals and
  derivatives are served with range requests, through the same capability check and
  sensitive filter.
- [x] `tags` (medium; after `items-api`): the tag tree with aliases, tagging as add and
  remove operations, ancestors implied when querying, and rename, move and delete;
  merging is deferred (owner, 2026-12-09, issue #67).
- [x] `collections` (medium; after `items-api`): nestable regular collections in a
  manual order, and smart collections stored as a query and a sort (`search-execution`
  validates them and shows their matches).
- [x] `custom-fields` (medium; after `items-api`): typed fields an admin defines, their
  values on items, and field edits as operations, the built-in fields' included.
- [x] `trash-purge` (large; after `items-api`, `jobs`, `derivatives`): emptying the
  Trash purges its items and removes the blobs nothing references and their derivatives,
  as a job that is safe beside an ingest of the same bytes; another job reconciles the
  blob store with the database.
- [x] `tus-uploads` (medium; after `auth-principals`): the server side of the tus
  protocol, to the specification, with partial uploads kept in the library directory.
- [x] `ingest-commit` (medium; after `tus-uploads`, `item-model`, `jobs`, `tags`,
  `collections`): a finished upload is committed with its instructions (tags,
  collections, several uploads as one item) into an item in the Inbox: hashed,
  duplicates resolved, and the place where ingest jobs are enqueued, which
  `probe-and-metadata` and `derivatives` fill with their kinds.
- [x] `probe-and-metadata` (medium; after `ingest-commit`): jobs probe a file with
  `ffprobe` and map its embedded metadata onto built-in fields.
- [x] `derivatives` (medium; after `ingest-commit`): a job makes the AVIF thumbnails at
  256 and 512 px, from a poster frame for video, and the format of short video previews
  is settled. Takes issue #10.
- [x] `query-parser` (large): `hoard-query` turns any input, half-typed included, into a
  tolerant syntax tree with spans, error positions and the set expected at the cursor.
- [x] `search-execution` (large; after `query-parser`, `tags`, `collections`,
  `custom-fields`): a query runs on the server within a scope: validated against the
  schema, with the span and reason of a mistake, compiled to SQL with full-text search,
  its results fetched by position in the orders places already have; a smart collection
  shows its matches.
- [x] `sorting` (large; after `search-execution`): one sort form everywhere,
  `<key>:asc`, `<key>:desc`, `random:<seed>` and `collection`, replacing the grids'
  order names; any field sorts, missing values last; a random order repeats from its
  seed; a smart collection's saved sort. Split from `search-execution` and kept in its
  track as a fifth slice (owner, 2026-12-09).
- [x] `sharing` (large; after `auth-principals`): the TCP listener, on every interface,
  which a standalone server opens at start and an admin opens and closes while the
  server runs, saying why when it cannot; the addresses it can be reached at; the
  library's name in the server's information. Takes issue #7.
- [x] `pairing` (medium; after `sharing`): invites and add-a-device codes, single use and
  consumed atomically, and readable before they are used; the invite from the command
  line.
- [x] `event-stream` (large; after `jobs`, `items-api`): each client holds one
  server-sent event stream of job progress and change notices, resumable from the last
  event seen.

### Core

- [x] `core-http-trait` (large): the HTTP trait with its contract written down
  (timeouts, redirects, retries, how a stream ends, cancellation), implemented with
  reqwest and in memory, both passing one shared test suite. Takes issue #15.
- [x] `android-http-client` (medium; after `core-http-trait`): the Kotlin implementation
  of the HTTP trait over OkHttp passes the same suite, cancelling during a body read
  included. It draws no screen.
- [x] `core-api-client` (medium; after `android-http-client`, `items-api`, `pairing`):
  the core's API client speaks `hoard-api` types over the trait, pairs, and keeps the
  device token in the platform's secure storage; a developer command-line client drives
  it.
- [x] `core-events` (medium; after `core-api-client`, `event-stream`): the core consumes
  the event stream: parsing, reconnecting and resuming.
- [x] `core-uploads` (medium; after `core-api-client`, `ingest-commit`): the core's tus
  client uploads in bounded chunks, resumes an interrupted upload and commits it. It is
  protocol code that holds nothing a screen shows; the queue around it is
  `vm-upload-queue`.
- [x] `vm-shell` (medium; after `collections`, `core-events`): what is true of the
  whole library: its name, what the user's role can do, the Inbox's count, the
  top-level collections, and the connection's state, a library that no longer accepts
  this device told from one that does not answer; the command that makes a
  collection ([decision 0031](decisions/0031-gnome-design-changes-three-points.md));
  and the per-device store for what is kept between uses.
- [x] `vm-shell-android` (medium; after `vm-shell`, `design-android`): what the
  Android design adds to the shell and the paired libraries: the library's server
  version; the user's role in each paired library, kept with its entry; a device name
  the library refuses on renaming, told from no answer
  ([android-screens.md](design/android-screens.md#what-this-adds-to-what-the-core-and-the-server-are-asked-for)).
  Split from `vm-shell`, which `design-android` widened while it was built, and kept in
  its track as a third slice (owner, 2026-12-09).
- [x] `vm-library` (medium; after `vm-shell`, `sorting`, `media-serving`): a place's
  grid: its place, the order, the children, ranges loaded with the visible ones first,
  and whether the result may have changed, over one event stream per library that the
  grids share.
- [x] `vm-search` (medium; after `vm-library`, `core-query-editing`): a search on a
  grid: its query and scope (a smart collection's search combined with its saved
  query), the last good result kept while a query is not good, and a library's last
  ten searches. Split from `vm-library` (owner, 2026-12-10).
- [x] `core-query-editing` (medium; after `query-parser`, `tags`, `custom-fields`,
  `core-api-client`): a
  query text is validated with the span and reason of a mistake, an incomplete query is
  told from a wrong one, and suggestions complete the word at the cursor, with the
  server's lookup of tags by what is typed.
- [x] `vm-item` (medium; after `vm-library`, `tags`, `custom-fields`): the viewer and
  details: the current item of a grid, where its file loads from, its tags,
  collections, fields and files, and the name of a file's kind.
- [x] `vm-upload-queue` (medium; after `core-uploads`, `core-events`): the upload
  list: files and folders accepted with their collection and options, each file's
  state, the whole's progress, cancel and retry. It keeps nothing on disk: an upload is
  not resumed after the app was quit
  ([interaction.md](design/interaction.md#the-upload-list-gnome-m2)).
- [x] `vm-libraries` (medium; after `core-api-client`, `pairing`): the paired libraries
  and the active one; pairing, with a look at the code before it is used. The first
  view-model exported to Kotlin.
- [x] `vm-sharing` (medium; after `vm-libraries`, `sharing`): sharing the bundled
  library and making an add-a-device code (split from `vm-libraries`, owner's choice,
  2026-12-09).

What each holds is in
[interaction.md](design/interaction.md#what-each-screen-needs-from-the-core). The
interaction model also asks things of server slices (`item-model`, `items-api`,
`ingest-commit`, `derivatives`, `query-parser`, `search-execution`, `sharing`, `pairing`,
`event-stream`): each reads its row in
[its table](design/interaction.md#what-this-asks-of-other-slices) when it is planned.
Selection, the tag editor, text to chips, and slideshow sequencing are M3's, each after
its design slice.

### Tooling

- [x] `dependabot` (medium): Dependabot opens grouped, scheduled pull requests for the
  toolchain pin, the actions pinned by commit, the crates and the Gradle files
  ([decision 0018](decisions/0018-dependabot-keeps-pins-current.md)). Takes issue #2.

### Not in M1

The server sides of reshaping items (combining, splitting, attaching a file, adding a
version), rotate and crop, add by URL, export and import, and the wtag importer are
built in M3, each with the screen that uses it (owner's choice, 2026-12-08). So are
bulk operations over a selection and a collection's slideshow settings, which M3's
list already holds.

## M2: Basic clients

Each app is built to its approved design from M1:
[gnome-screens.md](design/gnome-screens.md), approved on 2026-12-08, and
[android-screens.md](design/android-screens.md), approved on 2026-12-09. A slice's line
names the part of its design file it builds; the "left to the slices" list at the end of
each file says what a slice finds out with the real widget or component.

M2 was cut into slices on 2026-12-09, while M1's last tracks ran
([decision 0047](decisions/0047-m2-is-cut-before-m1-finishes.md)). An M2 slice starts
when every slice on its "after" list has merged, whether or not M1 has finished.

### Tracks

As in M1, a track starts when the tracks under "Starts after" have merged, and the
"after" on each slice's line decides when a track merged only in part. Tracks of M1 are
named there too.

| Track | Slices, in order | Starts after |
|---|---|---|
| `gnome-app` | `gnome-flatpak`, `gnome-bundled-server`, `gnome-window` | `shell-and-query` |
| `gnome-background-and-sharing` | `gnome-background`, `gnome-share-dialog`, `gnome-share-dialog-fit` | `gnome-app` |
| `gnome-library` | `gnome-grid`, `gnome-places`, `gnome-view-options`, `gnome-search` | `gnome-app`, `view-models` |
| `gnome-viewer` | `gnome-viewer`, `gnome-details`, `gnome-playback`, `gnome-item-actions` | `gnome-library` |
| `gnome-adding` | `gnome-add`, `gnome-add-progress`, `gnome-add-with-options`, `gnome-new-collection` | `gnome-viewer`, `gnome-background-and-sharing`, `core-uploads` |
| `android-pairing` | `android-foundation`, `android-pair-with-link`, `android-local-network`, `android-scanner` | `core-client` |
| `android-frame` | `android-library-frame`, `android-settings-and-about` | `android-pairing` |
| `android-library` | `android-grid`, `android-places`, `android-view-options`, `android-search` | `android-frame`, `view-models` |
| `android-viewer` | `android-viewer`, `android-details`, `android-playback`, `android-background-playback` | `android-library` |
| `android-release` | `android-release-build` | `android-viewer` |

- `core-client` and `shell-and-query` have merged, so on 2026-12-09 `gnome-app` and
  `android-pairing` are free to start, and `gnome-background-and-sharing` and
  `android-frame` follow them without waiting for anything of M1. The other six wait
  for `vm-library`, `vm-search`, `vm-item` or `vm-upload-queue`.
- A GNOME track and an Android track share no app code and run side by side. Two
  tracks of one app meet in that app's window and navigation, so they are best run one
  after the other even where the table lets both start.
- Beyond the files M1's tracks meet in, M2's meet in `strings/catalog.toml` and the
  files generated from it, and each app's tracks in its manifest, its build files and
  its list of keys or icons.
- Every slice adds the strings its screen shows to the catalog, the keys it binds to
  Keyboard Shortcuts (GNOME) and the icons it first draws.
- GUI behaviour on the desktop or a phone usually needs the owner's eyes. What a
  slice's checks could not show is listed under "Not verified" in its pull request.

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
- [x] `gnome-window` (medium; after `gnome-bundled-server`, `vm-shell`):
  [the window](design/gnome-screens.md#the-window): the sidebar with All, the Inbox and
  its count, Tags and the top-level collections; the content header; the 700 sp
  breakpoint; the main menu, Keyboard Shortcuts and About; the window's size
  remembered. The content is empty until `gnome-grid`.
- [x] `gnome-background` (medium; after `gnome-window`): closing the window hides the
  app when background running is allowed and quits it otherwise
  ([decision 0010](decisions/0010-quit-on-close-when-background-refused.md)); the line
  of status in Background Apps and its close button; Preferences, with Run in
  Background, Start at Login and the library's status and location
  ([Preferences](design/gnome-screens.md#preferences),
  [gnome.md](design/gnome.md#background-permission)). Takes issue #8.
- [x] `gnome-share-dialog` (medium; after `gnome-background`, `vm-sharing`):
  [Share With Other Devices](design/gnome-screens.md#share-with-other-devices): the
  switch, the addresses, the add-a-device code as a QR code and a link, its countdown
  and renewal, and the toast naming a device that used it; its row in Preferences, and
  "Shared on the network" in Background Apps.
- [x] `gnome-share-dialog-fit` (medium; after `gnome-share-dialog`): the owner's review
  of #169 (2026-12-10): Share With Other Devices as tall as its content, 520 wide, the
  QR code about 260 across on a white rounded square in a card that follows the light
  or dark style.
- [ ] `gnome-grid` (large; after `gnome-window`, `vm-library`): All and the Inbox are
  [grids](design/gnome-screens.md#a-grid): the list model over the core's grid, tiles
  with thumbnails and badges at the four sizes' columns, the visible tiles loaded first,
  the keyboard, reloading, every state of All and the Inbox, and the place and position
  last shown restored
  ([gnome.md](design/gnome.md#grid)). Takes issue #18.
- [ ] `gnome-places` (medium; after `gnome-grid`): collections and tags are places:
  folder tiles before the items, the Tags top level, the path bar and the count, back,
  forward and up, the sidebar's row following, and the New Items pill.
- [ ] `gnome-view-options` (medium; after `gnome-grid`):
  [view options](design/gnome-screens.md#view-options): the sort and its direction as
  the core lists them, Shuffle Again, and the tile size, kept on this computer.
- [ ] `gnome-search` (medium; after `gnome-places`, `core-query-editing`, `vm-search`):
  [search](design/gnome-screens.md#search): the entry, typing in the grid, the scope
  switch, suggestions, the line above the results, a mistake underlined with its reason
  in words, the search bar of a narrow window, the 500 sp breakpoint (owner's choice,
  2026-12-10: the first slice with something to move there), and a search as an entry
  in back and forward. Takes issue #88.
- [ ] `gnome-viewer` (medium; after `gnome-grid`, `vm-item`):
  [the viewer](design/gnome-screens.md#the-viewer) for pictures: the page over the
  library, always dark; the file replacing the enlarged thumbnail; zoom and pan;
  previous and next; the header and controls that hide; fullscreen; its states.
- [ ] `gnome-details` (medium; after `gnome-viewer`, `gnome-places`):
  [details](design/gnome-screens.md#details) as a pane beside the media and a sheet in
  a narrow window; a chip goes to its tag or collection and back returns to the item.
- [ ] `gnome-playback` (large; after `gnome-viewer`): a video or a sound plays in the
  viewer through GStreamer with the device's token on its requests: the control bar,
  volume, subtitles, the playback menu (speed, audio track, repeat), the narrow
  layout, and the page for a video or a sound this computer cannot decode. Closing the
  window stops what is playing.
- [ ] `gnome-item-actions` (medium; after `gnome-details`):
  [the tile's menu](design/gnome-screens.md#the-tiles-menu) and the viewer's item menu:
  Open, Details, Copy and Open in Another App, with the original fetched into the app's
  cache first.
- [ ] `gnome-add` (medium; after `gnome-places`, `vm-upload-queue`): files and folders
  are [added](design/gnome-screens.md#adding) from the add button and its menu, by a
  drop on the window and by pasting, start uploading at once, and join the regular
  collection being shown.
- [ ] `gnome-add-progress` (medium; after `gnome-add`, `gnome-viewer`,
  `gnome-background`): [progress](design/gnome-screens.md#progress) at the sidebar's
  foot or in the narrow header, the list with each file's state, Cancel, Try Again and
  Show; the toast or notification when a batch has finished; the question before a
  quit that would stop uploads, and "Adding 5 files" in Background Apps.
- [ ] `gnome-add-with-options` (medium; after `gnome-add`):
  [Add With Options](design/gnome-screens.md#add-with-options): the dialog gathers
  files and folders, takes tags, new ones included, and regular collections, and adds
  with them.
- [ ] `gnome-new-collection` (medium; after `gnome-places`, `gnome-add`):
  [a collection is made](design/gnome-screens.md#making-a-collection) from the
  sidebar's plus, the add menu and Shift+Ctrl+N, and shown
  ([decision 0031](decisions/0031-gnome-design-changes-three-points.md)).

### Android

Built to [android-screens.md](design/android-screens.md), on the platform in
[android.md](design/android.md). The first slice replaces the skeleton's one screen.

- [ ] `android-foundation` (large; after `vm-libraries`): the app makes the core with
  its OkHttp client, a store for device tokens backed by the Keystore and its own
  directory, and wraps the core's listeners as Flows; with it come the theme,
  Navigation 3, the network configuration ([android.md](design/android.md#network))
  and the splash screen. While no library is paired it opens on
  [the first pairing screen](design/android-screens.md#the-first-screen), in the
  skeleton's place. The app's icon is a placeholder (issue #46). It settles how one
  text takes Android's capitals and GNOME's in the strings catalog
  ([strings.md](design/strings.md#open)). Takes issue #73.
- [ ] `android-pair-with-link` (medium; after `android-foundation`):
  [Pair with a link](design/android-screens.md#pair-with-a-link), the confirmation,
  the pages for when pairing does not work, and `hoard://pair` links from other apps
  ([decision 0036](decisions/0036-pairing-links-use-the-apps-own-scheme.md)).
- [ ] `android-local-network` (medium; after `android-pair-with-link`): the rule for
  which addresses are local; the permission asked before the first request to one, its
  refused page, and the check when a local address times out
  ([the local network](design/android-screens.md#the-local-network),
  [decision 0013](decisions/0013-local-network-permission-when-needed.md)). Takes
  issue #14.
- [ ] `android-scanner` (medium; after `android-pair-with-link`):
  [scanning](design/android-screens.md#scanning) a pairing code with the camera: the
  viewfinder, the torch, a code that is not Hoard's, and the camera refused.
- [ ] `android-library-frame` (medium; after `android-local-network`,
  `android-scanner`, `vm-shell-android`): a paired library opens on
  [its frame](design/android-screens.md#the-top-level): the four places in a bar or a
  rail by width, the search bar with the avatar, the Inbox's badge,
  [the account list](design/android-screens.md#the-account-list) with switching and
  Pair with another library, and the pages and banner for a library that does not
  answer or no longer accepts this device. The places are empty until `android-grid`.
- [ ] `android-settings-and-about` (medium; after `android-library-frame`):
  [Settings](design/android-screens.md#settings), with this device's name and Forget
  this library for each paired library, and
  [About Hoard](design/android-screens.md#about-hoard).
- [ ] `android-grid` (medium; after `android-library-frame`, `vm-library`): All and the
  Inbox are grids: [tiles](design/android-screens.md#tiles) with thumbnails and badges
  at the four sizes' columns, pulling down to reload, the New items pill, every
  [state](design/android-screens.md#a-grids-states) of All and the Inbox, and the place
  and position last shown restored.
- [ ] `android-places` (medium; after `android-grid`):
  [Collections and Tags](design/android-screens.md#collections-and-tags): their top
  levels of folder tiles, a place's top bar, folder tiles before the items, and each of
  the four places keeping its own back stack.
- [ ] `android-view-options` (medium; after `android-grid`):
  [view options](design/android-screens.md#view-options) as a sheet or a card, with the
  sort, its direction and the tile size, and
  [the scroll handle](design/android-screens.md#the-scroll-handle) with its label.
- [ ] `android-search` (medium; after `android-places`, `android-view-options`,
  `core-query-editing`, `vm-search`):
  [search](design/android-screens.md#search): typing full screen or in a panel, scope
  chips, suggestions, recent searches, a mistake underlined with its reason in words,
  and the results screen. Takes issue #88, with `gnome-search`.
- [ ] `android-viewer` (large; after `android-grid`, `vm-item`):
  [the viewer](design/android-screens.md#the-viewer) for pictures: the pager over the
  grid, the tile growing into it, zoom and pan, which gesture wins, the bars, swiping
  down to close, the mouse and keys, its states, and Open in another app.
- [ ] `android-details` (medium; after `android-viewer`, `android-places`):
  [details](design/android-screens.md#details) as a sheet that is not modal and, from
  840 dp, a pane; a chip goes to its tag or collection.
- [ ] `android-playback` (large; after `android-viewer`): a video or a sound plays in
  the viewer from a Media3 player in a media session service:
  [the controls](design/android-screens.md#video), the menu (subtitles, speed, audio
  track, repeat), Turn, and the page for a video or a sound this device cannot decode.
- [ ] `android-background-playback` (medium; after `android-playback`):
  [playing with Hoard out of sight](design/android-screens.md#playing-with-hoard-out-of-sight):
  a sound, and a video's sound, play on while the viewer is the open screen; Android's
  media controls; headphones, calls and other players.
- [ ] `android-release-build` (medium; after `android-background-playback`,
  `android-search`, `android-details`, `android-settings-and-about`): a minified,
  signed release build runs on the owner's phone: the keep rules for JNA and the
  bindings, the ABIs that ship, and a run on a 16 KB system if one can be had
  ([android.md](design/android.md#open)). Takes issues #12 and #13.

### Not in M2

Pairing the GNOME app with another library, and with it a store for device tokens on
the desktop (issue #72), is M3's. So is everything
[gnome-screens.md](design/gnome-screens.md) and
[android-screens.md](design/android-screens.md) name as M3's or M4's.

## M3: GNOME complete

Begins with design slices: its screens and flows are detailed and approved before they
are built.

Tag editor and tag tree, collections and smart collections, chips builder, selection
and bulk operations, Inbox and Trash, multi-file items, slideshows, rotate and crop,
custom fields, users and devices, invites and pairing with other libraries, add by URL,
export and import, wtag import, polish. The server sides of reshaping items, rotate and
crop, add by URL, export and import, and the wtag importer are built here too.

## M4: Android parity

Begins with design slices, as M3 does. Everything the GNOME app does, then polish.

## Later

Standalone server packaging for an always-on machine; web client with passkeys; public
share links; casting; media analysis; offline pinning.
