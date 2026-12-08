# Roadmap

The order of work. This is the only place "what's next" lives.

- Only the current milestone is broken into slices. Later milestones stay coarse until
  the one before them finishes, so a change of direction has little to invalidate.
- A box is ticked in the pull request that completes the slice.
- A slice is **active** or **parked** when a `slice/<slug>` branch exists for it; that is
  read from git, never written here.
- Ideas and follow-ups that are not yet slices are GitHub issues.

## M0: Foundations (current)

Prove the risky assumptions and set up the rails before building on them. A spike's
output is a finding written into the design documents (and a decision record if it
changes one); its code is thrown away.

- [x] `repo-scaffold`: GitHub repository, Cargo workspace with empty crates, licences,
  `cargo xtask check`, CI running it with path filters, branch protection on `main`,
  a check that `docs/slices/` is empty on `main`.
- [x] `model-sizing`: a working norm for choosing the model size of each slice and
  subagent. ([decision 0008](decisions/0008-model-sizing.md))
- [x] `spike-flatpak-background`: a windowless app process supervising a child server
  shows in Background Apps, stops from there, reattaches on relaunch, and its port is
  reachable from another device over Tailscale on Bazzite.
  ([decision 0002](decisions/0002-app-supervises-bundled-server.md), findings in
  [gnome.md](design/gnome.md#observed-on-the-owners-desktop),
  [decision 0010](decisions/0010-quit-on-close-when-background-refused.md))
- [x] `spike-android-bindings`: a stub core on a real phone through UniFFI: an async
  call, the HTTP trait implemented with OkHttp, a callback stream, built by a Gradle task
  with cargo-ndk, 16 KB compliant, reaching a plain-HTTP server over Tailscale.
  ([decision 0005](decisions/0005-platform-http-behind-a-trait.md), findings in
  [android.md](design/android.md#observed-on-the-owners-phone) and
  [core.md](design/core.md#bindings),
  [decision 0012](decisions/0012-streamed-responses-are-pulled.md),
  [decision 0013](decisions/0013-local-network-permission-when-needed.md))
- [x] `android-skeleton`: the Android project the spike proved, kept: `android/` builds
  a minimal UniFFI surface of `hoard-core` into an APK through its own Gradle task, the
  CI `android` job builds it, the check verifies 16 KB alignment, and `deny.toml` allows
  UniFFI's MPL-2.0. ([android.md](design/android.md#building-the-core-in),
  [tooling.md](design/tooling.md#the-check-command))
- [x] `spike-grid-100k`: a `GtkGridView` over a sparse model stays smooth at 100k tiles.
  ([decision 0014](decisions/0014-grid-fetched-by-position.md),
  [decision 0015](decisions/0015-grid-own-selection-model.md), findings in
  [gnome.md](design/gnome.md#grid-measured-on-the-owners-desktop))
- [x] `spike-avif-throughput`: measure thumbnail encode time; choose the size ladder and
  encoder settings. ([decision 0003](decisions/0003-avif-thumbnails.md),
  [decision 0011](decisions/0011-avif-kept-after-measurement.md), findings in
  [server.md](design/server.md#measured-thumbnail-cost))
- [ ] `strings-catalog`: choose the catalog format with the owner; build generation,
  export, apply and the staleness check.

## M1: Server and core

Everything behind the UI, exercised by tests and a small developer command-line client
over the core. Areas, to be cut into slices when M0 ends:

- Schema and migrations; blob store.
- tus uploads and the commit step; ingest jobs (probe, metadata, derivatives).
- Items and media serving; tags; collections; fields; Inbox; Trash.
- The query language crate; search execution.
- Local-socket trust, pairing, device tokens, capabilities, the sensitive filter.
- The event stream.
- Core: HTTP trait and API client; view-models for library, item and upload queue. The
  view-models wait for the [design track](#design-track-alongside-m1)'s interaction
  model.

## Design track (alongside M1)

Design sessions, each in its own session and ending in a design document the owner
approves: a written interaction model with rendered mockups of the key screens. No app
code is written for a screen or flow without one
([decision 0016](decisions/0016-app-design-before-app-code.md)). To be cut into sessions
when M0 ends:

- The interaction model both apps share: every area of v1 and how the user moves between
  them, laid out coarsely; then pairing, browsing, search, viewing and adding in detail.
  This comes first: it chooses the format of the mockups and where they are kept, and
  M1's view-models wait for it.
- The basic GNOME app's screens and flows. M2's GNOME slices wait for it.
- The basic Android app's screens and flows. M2's Android slices wait for it.

## M2: Basic clients

Each app is built to its approved design from the design track.

- GNOME: the Flatpak and its CI build
  ([decision 0009](decisions/0009-flatpak-built-in-ci.md)); supervise the bundled
  server, browse the grid, view images, video and audio, add files.
- Android: pair with a server, browse, search, view.

## M3: GNOME complete

Designed in detail, with mockups, before its slices are cut.

Tag editor and tag tree, collections and smart collections, chips builder, selection
and bulk operations, Inbox and Trash, multi-file items, slideshows, rotate and crop,
custom fields, users and devices, sharing and pairing, add by URL, export and import,
wtag import, polish.

## M4: Android parity

Designed in detail, with mockups, before its slices are cut. Everything the GNOME app
does, then polish.

## Later

Standalone server packaging for an always-on machine; web client with passkeys; public
share links; casting; media analysis; offline pinning.
