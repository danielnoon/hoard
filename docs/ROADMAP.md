# Roadmap

The order of work. This is the only place "what's next" lives.

- Only the current milestone is broken into slices. Later milestones stay coarse until
  the one before them finishes, so a change of direction has little to invalidate.
- A box is ticked in the pull request that completes the slice.
- A slice is **active** or **parked** when a `slice/<slug>` branch exists for it; that is
  read from git, never written here.
- Ideas and follow-ups that are not yet slices are GitHub issues.
- A slice's line gives the model size proposed for it (the Models section of
  [`CLAUDE.md`](../CLAUDE.md)), which the owner confirms with the slice's plan, and the
  slices that must have merged before it starts.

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

- `design-interaction-model` is among the first slices started. No view-model slice
  (`vm-library`, `vm-item`, `vm-upload-queue`) starts before the owner has approved it.
- No GNOME slice of M2 starts before `design-gnome` is approved, and no Android slice of
  M2 before `design-android` is approved.
- A design slice ends in a design document the owner approves, a written interaction
  model with rendered mockups of the key screens, and writes no app code. Nothing in M1
  draws a screen. `android-http-client` is Kotlin that draws none, which the gate does
  not hold ([decision 0019](decisions/0019-adapters-without-a-screen-are-not-gated.md)).

### Order

- Five slices wait for nothing and can run in parallel from the start:
  `design-interaction-model`, `server-skeleton`, `query-parser`, `core-http-trait`,
  `dependabot`.
- Every other slice starts when the slices after "after" on its line have merged. Slices
  that are both free to start run in parallel, each in its own session.
- The server track begins as a chain: `server-skeleton`, then `database`. It fans out
  from there.
- Parallel slices meet in `Cargo.lock`, `docs/design/dependencies.md`, the checked-in
  OpenAPI document and the numbered migrations. `main` takes only a branch that is up to
  date
  ([tooling.md](design/tooling.md#the-repository)): the second to merge takes `main` in,
  renumbers its migration and runs the check again.
- `core-api-client` covers every endpoint on `main` when it finishes. A server slice
  that merges after it adds the core's call for its endpoints and their command in the
  developer client, in the same pull request.
- The first slice to run on a medium model also tries issue #5: a subagent call from a
  smaller model up to a larger one.

### Design slices

- [ ] `design-interaction-model` (large): the interaction model both apps share is
  approved: every area of v1 and how the user moves between them, laid out coarsely;
  in detail, the flows M2 builds; and the format of the mockups and where they are kept.
- [ ] `design-gnome` (large; after `design-interaction-model`): the basic GNOME app's
  screens and flows are approved, with mockups. Takes issue #18 as input.
- [ ] `design-android` (large; after `design-interaction-model`): the basic Android
  app's screens and flows are approved, with mockups. Takes issue #14 as input.

### Server

- [ ] `server-skeleton` (large): `hoard-server` starts on a library directory and
  answers a server-info request over the local socket; `hoard-api` holds the types, the
  one error shape and the checked-in OpenAPI document the check command keeps current.
  It sets the patterns every later server slice follows. Takes issue #1.
- [ ] `database` (large; after `server-skeleton`): SQLite in WAL mode behind one writer
  and a pool of readers, with numbered migrations.
- [ ] `jobs` (large; after `database`): a jobs table whose rows are enqueued in the
  caller's transaction and worked by async tasks, with retries, progress and recovery
  after a crash.
- [ ] `blob-store` (medium; after `database`): blobs are stored byte-exact under
  `b3:<hash>` on local disk, behind a seam: written atomically, one per hash, read by
  range.
- [ ] `auth-principals` (large; after `database`): users, roles as bundles of
  capabilities, and devices with hashed tokens; every request becomes a principal at the
  boundary, the local socket is trusted as the owner, and each operation declares its
  capability in one place. Users are managed, devices listed and revoked, and the two
  switches for sensitive items (an admin's grant, a device's opt-in) are kept.
- [ ] `item-model` (large; after `auth-principals`, `blob-store`): items, pages,
  versions, attachments, built-in fields, attribution and state (Inbox, sensitive,
  Trash) are in the schema, with the operations on them and time-ordered IDs.
- [ ] `items-api` (large; after `item-model`): items are read and changed over HTTP: a
  grid fetched by position with its total, the state operations (triage, sensitive,
  Trash and restore), and the sensitive filter on every response. Takes issue #19.
- [ ] `media-serving` (medium; after `items-api`, `derivatives`): originals and
  derivatives are served with range requests, through the same capability check and
  sensitive filter.
- [ ] `tags` (large; after `items-api`): the tag tree with aliases, tagging as add and
  remove operations, ancestors implied when querying, and rename, move, merge and
  delete.
- [ ] `collections` (medium; after `items-api`): nestable regular collections in a
  manual order, and smart collections stored as a query and a sort (`search-execution`
  validates them and shows their matches).
- [ ] `custom-fields` (medium; after `items-api`): typed fields an admin defines, their
  values on items, and field edits as operations.
- [ ] `trash-purge` (large; after `items-api`, `jobs`, `derivatives`): emptying the
  Trash purges its items and removes the blobs nothing references and their derivatives,
  as a job that is safe beside an ingest of the same bytes; another job reconciles the
  blob store with the database.
- [ ] `tus-uploads` (large; after `auth-principals`): the server side of the tus
  protocol, to the specification, with partial uploads kept in the library directory.
- [ ] `ingest-commit` (large; after `tus-uploads`, `item-model`, `jobs`, `tags`,
  `collections`): a finished upload is committed with its instructions (tags,
  collections, several uploads as one item) into an item in the Inbox: hashed,
  duplicates resolved, ingest jobs enqueued.
- [ ] `probe-and-metadata` (medium; after `ingest-commit`): jobs probe a file with
  `ffprobe` and map its embedded metadata onto built-in fields.
- [ ] `derivatives` (medium; after `ingest-commit`): a job makes the AVIF thumbnails at
  256 and 512 px, from a poster frame for video, and the format of short video previews
  is settled. Takes issue #10.
- [ ] `query-parser` (large): `hoard-query` turns any input, half-typed included, into a
  tolerant syntax tree with spans, error positions and the set expected at the cursor.
- [ ] `search-execution` (large; after `query-parser`, `tags`, `collections`,
  `custom-fields`): a query runs on the server: validated against the schema, compiled
  to SQL with full-text search and sorting, its results fetched by position; a smart
  collection shows its matches.
- [ ] `pairing` (large; after `auth-principals`): invites and add-a-device codes, single
  use and consumed atomically; the invite from the command line; the TCP listener that
  sharing opens. Takes issue #7.
- [ ] `event-stream` (large; after `jobs`, `items-api`): each client holds one
  server-sent event stream of job progress and change notices, resumable from the last
  event seen.

### Core

- [ ] `core-http-trait` (large): the HTTP trait with its contract written down
  (timeouts, redirects, retries, how a stream ends, cancellation), implemented with
  reqwest and in memory, both passing one shared test suite. Takes issue #15.
- [ ] `android-http-client` (medium; after `core-http-trait`): the Kotlin implementation
  of the HTTP trait over OkHttp passes the same suite, cancelling during a body read
  included. It draws no screen.
- [ ] `core-api-client` (medium; after `android-http-client`, `items-api`, `pairing`):
  the core's API client speaks `hoard-api` types over the trait, pairs, and keeps the
  device token in the platform's secure storage; a developer command-line client drives
  it.
- [ ] `core-events` (medium; after `core-api-client`, `event-stream`): the core consumes
  the event stream: parsing, reconnecting and resuming.
- [ ] `core-uploads` (large; after `core-api-client`, `ingest-commit`): the core's tus
  client uploads in bounded chunks, resumes an interrupted upload and commits it. It is
  protocol code that holds nothing a screen shows; the queue around it is
  `vm-upload-queue`.
- [ ] `vm-library` (large; after `design-interaction-model` is approved,
  `search-execution`, `media-serving`, `core-events`): the library view-model: query,
  sort, ranges loaded, following the event stream.
- [ ] `vm-item` (medium; after `design-interaction-model` is approved, `tags`,
  `custom-fields`, `core-api-client`): the item view-model: files, tags and fields.
- [ ] `vm-upload-queue` (medium; after `design-interaction-model` is approved,
  `core-uploads`): the upload queue view-model.

The three view-model slices are half of the starting set in
[core.md](design/core.md#what-lives-in-the-core). What each holds follows the interaction
model, so they are cut again when it is approved. That cut also places what this one
leaves unplaced: the list of paired servers and pairing, which M2's apps need; the
core's query editing (validation, suggestions, text to chips) as far as M2's search
needs it; selection and the tag editor. Slideshow sequencing comes with M3.

### Tooling

- [ ] `dependabot` (medium): Dependabot opens grouped, scheduled pull requests for the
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
  server, browse the grid, view images, video and audio, add files.
- Android: pair with a server, browse, search, view.

## M3: GNOME complete

Begins with design slices: its screens and flows are detailed and approved before they
are built.

Tag editor and tag tree, collections and smart collections, chips builder, selection
and bulk operations, Inbox and Trash, multi-file items, slideshows, rotate and crop,
custom fields, users and devices, sharing and pairing, add by URL, export and import,
wtag import, polish. The server sides of reshaping items, rotate and crop, add by URL,
export and import, and the wtag importer are built here too.

## M4: Android parity

Begins with design slices, as M3 does. Everything the GNOME app does, then polish.

## Later

Standalone server packaging for an always-on machine; web client with passkeys; public
share links; casting; media analysis; offline pinning.
