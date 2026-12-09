# Roadmap

The order of work. This is the only place "what's next" lives.

- Only the current milestone is broken into slices and tracks. Later milestones stay
  coarse until the one before them finishes, so a change of direction has little to
  invalidate.
- A slice's box is ticked in the commit that closes it, on its track's branch.
- A track is **active** or **parked** when a `track/<slug>` branch exists for it; that
  is read from git, never written here.
- Ideas and follow-ups that are not yet slices are GitHub issues.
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
design of both apps.

### Gates

From [decision 0016](decisions/0016-app-design-before-app-code.md). They hold whatever
else changes in this list.

- No view-model slice (`vm-shell`, `vm-library`, `core-query-editing`, `vm-item`,
  `vm-upload-queue`, `vm-libraries`, `vm-sharing`) holds anything that
  [interaction.md](design/interaction.md#what-each-screen-needs-from-the-core), which
  the owner approved on 2026-12-08, does not give it.
- No GNOME slice of M2 starts before `design-gnome` is approved, and no Android slice of
  M2 before `design-android` is approved.
- A design slice ends in a design document the owner approves, a written interaction
  model with rendered mockups of the key screens, and writes no app code. Nothing in M1
  draws a screen. `android-http-client` is Kotlin that draws none, which the gate does
  not hold ([decision 0019](decisions/0019-adapters-without-a-screen-are-not-gated.md)).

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
| `view-models` | `vm-library`, `vm-item` | `shell-and-query`, `serving-and-purge` |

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
- [ ] `media-serving` (medium; after `items-api`, `derivatives`): originals and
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
- [ ] `trash-purge` (large; after `items-api`, `jobs`, `derivatives`): emptying the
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
- [ ] `derivatives` (medium; after `ingest-commit`): a job makes the AVIF thumbnails at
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
- [ ] `core-uploads` (medium; after `core-api-client`, `ingest-commit`): the core's tus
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
- [ ] `vm-library` (medium; after `vm-shell`, `core-query-editing`, `sorting`,
  `media-serving`): a grid: its place, a search with its scope, the order, the
  children, ranges loaded with the visible ones first, the last good result kept while
  a query is not good, whether the result may have changed, and a library's last ten
  searches.
- [x] `core-query-editing` (medium; after `query-parser`, `tags`, `custom-fields`,
  `core-api-client`): a
  query text is validated with the span and reason of a mistake, an incomplete query is
  told from a wrong one, and suggestions complete the word at the cursor, with the
  server's lookup of tags by what is typed.
- [ ] `vm-item` (medium; after `vm-library`, `tags`, `custom-fields`): the viewer and
  details: the current item of a grid, where its file loads from, its tags,
  collections, fields and files, and the name of a file's kind.
- [ ] `vm-upload-queue` (medium; after `core-uploads`, `core-events`): the upload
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

Each app is built to its approved design from M1. No GNOME slice starts before
`design-gnome` is approved, and no Android slice before `design-android` is.

- GNOME: the Flatpak and its CI build
  ([decision 0009](decisions/0009-flatpak-built-in-ci.md)); supervise the bundled
  server, browse the grid, search by text, view images, video and audio, add files,
  make a collection
  ([decision 0031](decisions/0031-gnome-design-changes-three-points.md)), share with
  other devices and add one
  ([decision 0024](decisions/0024-gnome-m2-gains-search-and-sharing.md)). Built to
  [gnome-screens.md](design/gnome-screens.md).
- Android: pair with a server, browse, search, view. Built to
  [android-screens.md](design/android-screens.md).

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
