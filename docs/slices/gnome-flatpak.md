# Slice: gnome-flatpak

- Track: gnome-app, milestone M2
- Design areas: [tooling.md](../design/tooling.md#flatpak) (Flatpak, the check command,
  CI, path filters, Dependabot), [gnome.md](../design/gnome.md#packaging),
  [dependencies.md](../design/dependencies.md#gnome) (GNOME, Tooling),
  [gnome-screens.md](../design/gnome-screens.md#size) (the new window's size only),
  [decision 0009](../decisions/0009-flatpak-built-in-ci.md),
  [decision 0048](../decisions/0048-the-flatpak-builds-offline-with-the-pinned-toolchain.md)
- Model: medium (Sonnet). The hardest part left to the implementer is making the
  manifest's offline build and the two container jobs work in CI; every choice in them is
  fixed below, which leaves following the plan and reading the tools' errors.

## Goal

`hoard-gnome` is a libadwaita application that opens an empty window, the check and CI
compile it against GNOME 51's GTK and libadwaita, and CI builds it and `hoard-server`
into one Flatpak, offline with the pinned Rust, and uploads the bundle.

## Acceptance checks

- [ ] `cargo xtask check` passes in the dev container with `hoard-gnome` depending on
      gtk4 0.11.5 (`v4_24`) and libadwaita 0.9.2 (`v1_10`); `deny` included.
- [ ] `cargo run -p hoard-gnome` in the dev container opens one window titled "Hoard",
      1200 × 760, with a header bar and nothing else; launching it a second time while
      it runs presents the same window rather than opening a second (the owner's eyes).
- [ ] `cargo xtask flatpak-sources` writes `flatpak/cargo-sources.json` from
      `Cargo.lock`: one archive and one checksum file per crates.io package, and the
      cargo configuration that points crates.io at them. It refuses a package from any
      other source, saying which (unit tests on small lock files).
- [ ] `cargo xtask flatpak-toolchain` rewrites `flatpak/rust-toolchain.json` for the
      channel in `rust-toolchain.toml`, with the three components' URLs and the
      sha256 sums it reads from static.rust-lang.org; run once, it leaves the committed
      file unchanged.
- [ ] The check's new `flatpak` step fails when `flatpak/rust-toolchain.json` names a
      version other than `rust-toolchain.toml`'s channel, saying to run
      `cargo xtask flatpak-toolchain`, and when `Cargo.lock` has a package that is not
      from crates.io (unit tests, and a run with the version edited by hand).
- [ ] CI's `check` job runs in `ubuntu:26.10`, pinned by digest, and passes; read in
      `ci.yml` that it installs the GTK and libadwaita development packages.
- [ ] CI's `flatpak` job, in `ghcr.io/flathub-infra/flatpak-github-actions:gnome-51`
      pinned by digest, builds the manifest with no network in the build, fails when
      `hoard-gnome` or `hoard-server` is missing from `/app/bin`, runs
      `hoard-server --help` inside the built Flatpak, and uploads the bundle as an
      artifact. Shown by its run on the track's pull request (see Next step).
- [ ] The bundle installs on the owner's desktop (`flatpak install --user`), Hoard
      appears in the app grid with the placeholder icon, and opening it shows the same
      empty window (the owner's eyes).
- [ ] `changed-areas.sh` answers `gnome=true` for the paths listed in the plan and
      `false` for an Android-only change; the `ci` job needs the new jobs.

## Out of scope

- The app's real icon: issue #46. A placeholder is drawn here.
- AppStream metainfo, needed before the app is published anywhere: a new issue.
- An aarch64 Flatpak: the toolchain module is x86_64 only; a new issue.
- Starting the server from the app, the library's directory, its sandbox permissions:
  `gnome-bundled-server`. Whether the runtime's `ffmpeg` and `ffprobe` are on the path
  and decode H.264 there (gnome.md records what was read): `gnome-bundled-server`,
  where the server first runs in the Flatpak beyond `--help`.
- The window's content, its size remembered, how widgets are written (templates or
  code): `gnome-window`.
- Tests that need a display: none here; the first slice that tests a widget decides.
- Keeping the two image digests current: the hygiene pass (dependencies.md).

## Plan

1. **Crates.** In `crates/hoard-gnome/Cargo.toml`:
   `gtk = { package = "gtk4", version = "0.11.5", features = ["v4_24"] }` and
   `adw = { package = "libadwaita", version = "0.9.2", features = ["v1_10"] }`. glib
   and gio are used through `gtk::glib` and `gtk::gio`, not added. Run `cargo check` to
   update `Cargo.lock`, then `cargo deny --all-features check licenses bans sources`;
   if a crate brings a licence not on `deny.toml`'s list, stop and return the question
   (the owner decides licences). The dev container already has `libgtk-4-dev` 4.24.1
   and `libadwaita-1-dev` 1.10.0.

2. **The app.** `crates/hoard-gnome/src/main.rs`:
   - `pub const APP_ID: &str = "dev.beaw.Hoard";`
   - `fn main() -> gtk::glib::ExitCode` builds an `adw::Application` with `APP_ID` and
     default flags, connects `activate`, and runs it.
   - On `activate`: if the application has a window, present it; otherwise build an
     `adw::ApplicationWindow` with title `strings::app_name()`, default size 1200 × 760
     ([gnome-screens.md](../design/gnome-screens.md#size)), and as content an
     `adw::ToolbarView` whose top bar is an `adw::HeaderBar` and whose content is empty;
     present it. Plain Rust builders; no templates, no resources.
   - Keep the two strings tests. Add no test that needs a display.

3. **The Flatpak files**, in a new top-level `flatpak/`:
   - `dev.beaw.Hoard.yml`, the manifest. `app-id: dev.beaw.Hoard`,
     `runtime: org.gnome.Platform`, `runtime-version: "51"`, `sdk: org.gnome.Sdk`,
     `command: hoard-gnome`. `finish-args`: `--share=network`, `--share=ipc`,
     `--socket=wayland`, `--socket=fallback-x11`, `--device=dri`; a comment says the
     network is for the server's listener ([gnome.md](../design/gnome.md#packaging)).
     Modules, in order:
     1. `rust-toolchain.json` (a module in its own file, written by xtask; below).
     2. `hoard`: `buildsystem: simple`; `build-options`: `append-path:
        /app/toolchain/bin`, `env: { CARGO_HOME: /run/build/hoard/cargo }`, and no
        `--share=network`. Sources: `type: dir, path: ..` with `skip` for `target`,
        `.git`, `.claude`, `android`, `flatpak` and `docs`; then `cargo-sources.json`.
        Commands: `cargo build --offline --release --locked -p hoard-gnome -p
        hoard-server`; install both binaries to `/app/bin`, the desktop file to
        `/app/share/applications/dev.beaw.Hoard.desktop`, the icon to
        `/app/share/icons/hicolor/scalable/apps/dev.beaw.Hoard.svg`.
   - `rust-toolchain.json`: a module named `rust-toolchain`, `buildsystem: simple`,
     `only-arches: [x86_64]`, `cleanup: ["*"]` (removed from the finished app;
     flatpak-builder cleans up after every module has built). Three `archive` sources
     from `https://static.rust-lang.org/dist/<component>-<version>-x86_64-unknown-linux-gnu.tar.xz`
     for `rustc`, `cargo` and `rust-std`, each with its `sha256` and its own `dest`;
     commands run each component's `./install.sh --prefix=/app/toolchain
     --disable-ldconfig`. Written only by `cargo xtask flatpak-toolchain`, pretty-printed
     with a trailing newline.
   - `dev.beaw.Hoard.desktop`: `Name=Hoard`, `Exec=hoard-gnome`, `Icon=dev.beaw.Hoard`,
     `Type=Application`, `Categories=GTK;GNOME;Graphics;AudioVideo;`,
     `StartupNotify=true`, `DBusActivatable` not set. The name repeats the catalog's
     `app_name`; a comment in the file says so.
   - `dev.beaw.Hoard.svg`: a plain placeholder, 128 × 128, a rounded square in one
     colour with no text; a comment in it names issue #46.
   - `.gitignore` gains `/flatpak/cargo-sources.json` and flatpak-builder's local
     directories (`/.flatpak-builder/`, `/flatpak/build-dir/`).

4. **xtask**, a new module `xtask/src/flatpak.rs`, following `openapi.rs` (a command
   that writes, and a `check` the check command calls):
   - `cargo xtask flatpak-sources [--output <path>]`, default
     `flatpak/cargo-sources.json`. Reads `Cargo.lock` with the `toml` crate already in
     xtask. For every `[[package]]` with a `source`: it must be
     `registry+https://github.com/rust-lang/crates.io-index`, else an error naming the
     package. Writes a JSON array: per package an `archive` source
     (`archive-type: tar-gzip`, `url:
     https://static.crates.io/crates/<name>/<name>-<version>.crate`, `sha256:
     <checksum>`, `dest: cargo/vendor/<name>-<version>`) and an `inline` source
     (`contents: {"package":"<checksum>","files":{}}`, same `dest`,
     `dest-filename: .cargo-checksum.json`); then one `inline` source, `dest: cargo`,
     `dest-filename: config.toml`, replacing `crates-io` with a `vendored-sources`
     directory `cargo/vendor`. Packages without a `source` (workspace members) are
     skipped. Sorted as `Cargo.lock` is.
   - `cargo xtask flatpak-toolchain`: reads `channel` from `rust-toolchain.toml`,
     fetches each component's `.sha256` with `curl --fail --silent --show-error`
     (no new crate), and writes `flatpak/rust-toolchain.json`.
   - `check(root)`: the version in every URL of `rust-toolchain.json` equals the
     channel; and the sources can be generated from `Cargo.lock` (in memory, nothing
     written). Its error says which command to run.
   - Register both commands in `main.rs`, and a step `flatpak` in `check.rs`, after
     `openapi`, with its doc comment.
   - Unit tests: a small lock file with two registry packages and a workspace member
     gives the expected sources; a git package is refused by name; a toolchain file
     with another version fails the check.
   - Run `cargo xtask flatpak-toolchain` once and commit the file it writes.

5. **CI**, `.github/workflows/ci.yml` and `.github/scripts/changed-areas.sh`:
   - `check` job: `container: image: ubuntu:26.10@sha256:29ac5e68db830ab61b7d77c1ffdb78c73f0631de88a5d77bf4399868f64f38dd`
     (seen 2026-12-09, tag updated 2026-11-23). Before checkout, install as root with
     `apt-get`: `ca-certificates git build-essential pkg-config curl rustup
     libgtk-4-dev libadwaita-1-dev ffmpeg nasm` (`--no-install-recommends`); git
     first, so checkout makes a real repository. Then `rustup toolchain install`, the
     cache, and the same `cargo xtask check --for-main --skip deny --skip android`.
     If Ubuntu's `rustup` package proves unworkable, use rustup's installer from
     `https://sh.rustup.rs` with `--default-toolchain none` and say so in the report.
   - `flatpak-sources` job on `ubuntu-latest`, `needs: changes`, same `if` pattern
     with the new `gnome` output: checkout, toolchain, rust-cache, `cargo xtask
     flatpak-sources`, then `actions/upload-artifact` (pinned by commit, with the
     `# vX.Y.Z` comment) of `flatpak/cargo-sources.json`.
   - `flatpak` job, `needs: [changes, flatpak-sources]`, same `if`; `container: image:
     ghcr.io/flathub-infra/flatpak-github-actions:gnome-51@sha256:c9ef2bd7f2458a5c9066ad991017f3b7545f8ba6cffdac262f0785f952ff682f`
     with `options: --privileged`. Steps: checkout; `actions/download-artifact`
     (pinned) into `flatpak/`; `flatpak/flatpak-github-actions/flatpak-builder@79327416609af08178ad73b352877e51450790b3 # v6.8`
     with `manifest-path: flatpak/dev.beaw.Hoard.yml`, `bundle: hoard.flatpak`,
     `cache-key` including the hash of `Cargo.lock` and `flatpak/rust-toolchain.json`.
     Then a step that fails unless both binaries are in the build directory's
     `files/bin`, and runs `hoard-server --help` with `flatpak-builder --run` (or
     `flatpak build`) against that build directory.
   - `ci`: add both jobs to `needs`.
   - `changed-areas.sh`: a `gnome` output, true for `crates/hoard-gnome/*`,
     `crates/hoard-server/*`, `crates/hoard-core/*`, `crates/hoard-api/*`,
     `crates/hoard-query/*`, `flatpak/*`, `strings/*`, `xtask/*`, `Cargo.toml`,
     `Cargo.lock`, `rust-toolchain.toml`, `.cargo/*`, `.github/*`; `--all` sets it
     true. Its header comment and the `changes` job's outputs follow.

6. **Documentation**, in the same commits as the behaviour:
   - [tooling.md](../design/tooling.md): the check command's table gains `flatpak`;
     `cargo xtask flatpak-sources` and `flatpak-toolchain` described under it; the CI
     table gains both jobs and says `check` runs in the Ubuntu container; Path filters
     gain `gnome`; "Pull requests that need more than a merge", under The toolchain:
     run `cargo xtask flatpak-toolchain` on the branch; the build environment's install
     line gains `libgtk-4-dev libadwaita-1-dev`; the local debugging build with
     `org.flatpak.Builder` runs `cargo xtask flatpak-sources` first.
   - [dependencies.md](../design/dependencies.md): versions in the GNOME toolkit row
     confirmed with their features; the CI rows already updated by the plan's commit
     are checked against what was built; upload/download-artifact added as CI rows.
   - [gnome.md](../design/gnome.md#packaging): where the manifest lives and what it
     grants.
   - Close issue #110 in the close-out if the build shows nasm in the SDK (the
     freedesktop SDK 26.08.6 lists it); otherwise say what was found.

## Decisions made here

Owner's choices, 2026-12-09, written into the design files in this commit:

- CI's check job runs in an `ubuntu:26.10` container, the dev container's distribution,
  so the app compiles against GNOME 51's GTK 4.24 and libadwaita 1.10 in both places
  ([tooling.md](../design/tooling.md#flatpak)).
- The Flatpak build installs the pinned Rust from static.rust-lang.org in a build-only
  module, kept equal to `rust-toolchain.toml` by the check and rewritten by an xtask
  command ([tooling.md](../design/tooling.md#flatpak), decision 0048).
- The build is offline: crates come from a sources file that xtask generates from
  `Cargo.lock` just before the build, not committed (over network during the build,
  which was recommended; decision 0048).
- Both CI container images are pinned by digest, refreshed by the hygiene pass
  ([dependencies.md](../design/dependencies.md#tooling)).
- gtk4 0.11.5 and libadwaita 0.9.2, used directly, with `v4_24` and `v1_10`, over
  Relm4 ([dependencies.md](../design/dependencies.md#gnome)).

## State

Approved by the owner, 2026-12-09. The owner chose a draft pull request for the track
once this slice is built, so CI's jobs run on it before the slice closes.

Built, 2026-12-09: steps 1 to 6. Not shown here: the window (owner's eyes), the CI
`check` and `flatpak` jobs and the bundle (their run on the pull request), issue #110.

Finish-slice, 2026-12-09: the orchestrator's `cargo xtask check` passed (deny and
android included). Scope: every changed file is the plan's; xtask's use of serde_json
(already a workspace dependency) is accepted. Docs compared and matching. The review has
run; its findings are below, sorted. Not yet fixed.

Review findings:

1. Defect: the check job's `rustup toolchain install` with no argument needs rustup
   1.28; Ubuntu 26.10's package is 1.27.1, where the argument is required. Fix below.
2. Defect: the check job now runs as root, so `blobs.rs`'s
   `a_failed_adopt_leaves_the_file_as_it_was` returns early and the permission path
   goes untested in CI. Fix below.
3. The draft PR's `check` job will fail at the `slices` step while this file exists;
   expected, read the steps before it. No change.
4. The flatpak job's `cache-key` never matches the action's restore prefix, so every
   `Cargo.lock` change starts cold. Cheap; fixed below.
5. `hoard-server --help` runs on the SDK, not the Platform. Cheap; fixed below.
6. `check_toolchain` checks only the URLs' version. Cheap; fixed below.
7. `repo/` from a local build is not skipped by the manifest's `dir` source. Cheap;
   fixed below.
8. The desktop file names two main categories: a hint of `desktop-file-validate`, not
   an error. Dropped.

## Next step

For the implementer, then rerun `cargo xtask check`:

1. `ci.yml`, check job: install the toolchain with
   `rustup show active-toolchain || rustup toolchain install`, the pattern the other jobs
   use; in rustup 1.27.1 `rustup show active-toolchain` installs the pinned toolchain.
2. `ci.yml`, check job: run the toolchain install and `cargo xtask check` as an
   unprivileged user created in the container (apt stays as root), so the test above
   runs. Keep rust-cache effective: `HOME` in a container job is `/github/home`; the user
   must own it and the workspace (chown after checkout and after the cache restores),
   and the commands run with `runuser -u <user> --` keeping the environment. Say in a
   comment why.
3. `ci.yml`, flatpak job: a `cache-key` the action's restore prefix can match (read
   `flatpak-builder/index.js` at the pinned commit for how it appends the arch and what
   it restores by), so a `Cargo.lock` change restores the newest earlier cache.
4. `ci.yml`, flatpak job: `flatpak build --runtime …` so `hoard-server --help` runs
   against the Platform the app ships with.
5. `xtask/src/flatpak.rs`: `check_toolchain` compares the whole file with what
   `toolchain_json(channel, <the sums read from the file>)` writes, so any hand edit
   fails; a unit test with an edited build command.
6. `flatpak/dev.beaw.Hoard.yml`: add `repo` to the `dir` source's `skip`.

Then the orchestrator pushes `track/gnome-app` and opens the track's pull request as a
draft, so CI's `check` and `flatpak` jobs run and the bundle can be installed by the
owner.
