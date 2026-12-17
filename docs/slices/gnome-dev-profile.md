# Slice: gnome-dev-profile

- Track: gnome-dev-copy, milestone M2
- Design areas: [gnome.md](../design/gnome.md#development-copy) (Development copy, the dev
  profile), [decision 0078](../decisions/0078-a-development-copy-of-the-gnome-app.md)
- Issues taken: none
- Model: medium (Sonnet). Every choice is fixed below; the subtlest part is keeping the
  Background portal out of the dev profile's start, close and Preferences paths without
  changing the app built without the feature

## Goal

A build of `hoard-gnome` with the cargo feature `devel` is the development copy's
profile: app id `dev.beaw.Hoard.Devel`, `hoard-devel` folders, the resource base path
`/dev/beaw/Hoard`, the striped header bar, and no background running; a build without
it is unchanged.

## Acceptance checks

- [ ] `cargo test -p hoard-gnome` and `cargo test -p hoard-gnome --features devel` pass,
  and `cargo clippy -p hoard-gnome --all-targets -- -D warnings` passes with and without
  `--features devel`. (Local runs aimed at the crate; CI's run on the head commit is the
  check.)
- [ ] A unit test in `profile.rs` shows the plain profile is `dev.beaw.Hoard` / `hoard` and
  the dev profile `dev.beaw.Hoard.Devel` / `hoard-devel`, each through the functions the
  app calls, both branches tested in one build (the test calls the functions with the
  profile as an argument; see the plan).
- [ ] Unit tests show `Paths` and the originals' root use the profile's folder:
  `hoard-devel/library`, `hoard-devel` store, `hoard-devel/settings.ini`,
  `hoard-devel/originals` for the dev profile, and today's paths for the plain one.
- [ ] A unit test in `background.rs` shows that in the dev profile the switches are both
  off and insensitive with no refused note, and closing always quits, whatever is stored.
- [ ] Read in the diff: in the dev profile no call reaches `portal::request_background`
  or `portal::set_status`, no `--background` option is added, the resource base path is
  set to `/dev/beaw/Hoard` before the application starts, and the main window has the
  `devel` style class. Without the feature, behaviour is unchanged.
- [ ] CI on the head commit passes (its `flatpak` job builds the app without the
  feature).
- [ ] Owner's eyes (with their leave, asked in this plan): the orchestrator runs
  `target/debug/hoard-gnome` built with `--features devel` once from the container. The
  owner sees a window with the striped header bar, the icons in the sidebar, and the
  app's styles; it runs beside the installed Flatpak if that is open; it shows the empty
  library the bundled server made under `~/.local/share/hoard-devel/library`; closing it
  quits it. The orchestrator then confirms no process is left and no
  `~/.config/autostart` entry was written. This is feedback, not evidence.

## Out of scope

- The seed (`dev-seed`) and the run command, reopening the viewed item and live
  `style.css` (`gnome-dev-run`).
- An icon or desktop file of the development copy's own (gnome.md says it has none).
- A different window title or app name: the stripes mark it.
- Running the tests with `--features devel` in CI: `cfg!()` makes CI compile both
  branches, and the profile's tests test both in the plain build.

## Plan

1. **`Cargo.toml`** of `hoard-gnome`: `[features] devel = []`, with a comment pointing at
   gnome.md's Development copy.
2. **New module `src/profile.rs`** (declared in `main.rs` with a doc comment like the
   others). It holds:
   ```rust
   /// Which build this is: the app, or the development copy (docs/design/gnome.md,
   /// Development copy).
   #[derive(Clone, Copy, Debug, PartialEq, Eq)]
   pub enum Profile { App, Devel }

   impl Profile {
       /// This build's profile: `Devel` with the cargo feature `devel`.
       pub const fn current() -> Profile { if cfg!(feature = "devel") { Profile::Devel } else { Profile::App } }
       /// The application's id.
       pub const fn app_id(self) -> &'static str { /* "dev.beaw.Hoard" | "dev.beaw.Hoard.Devel" */ }
       /// The folder under each GLib user directory: "hoard" | "hoard-devel".
       pub const fn folder(self) -> &'static str { .. }
       /// Whether the app may run in the background and ask the Background portal.
       pub const fn background(self) -> bool { matches!(self, Profile::App) }
   }

   /// The resources' base path, the same for both profiles: libadwaita finds the icons
   /// and style.css under it.
   pub const RESOURCE_BASE_PATH: &str = "/dev/beaw/Hoard";
   /// The icon the About dialog shows: the app's, for both profiles.
   pub const ICON: &str = "dev.beaw.Hoard";
   ```
   Tests: both profiles' id and folder; `current()` is `App` without the feature and
   `Devel` with it (`assert_eq!(Profile::current() == Profile::Devel, cfg!(feature = "devel"))`).
3. **`main.rs`**: remove `APP_ID`, or keep it as `pub const APP_ID: &str =
   Profile::current().app_id();` with its doc comment updated, whichever leaves fewer
   call sites changed. Build the application with that id, then call
   `application.set_resource_base_path(Some(profile::RESOURCE_BASE_PATH))` before
   `run()`. Add the `background` main option and its `handle_local_options` handler only
   when `Profile::current().background()`.
4. **`dialogs.rs`**: `set_application_icon(profile::ICON)`.
5. **`paths.rs`**: `Paths::find()` becomes `Paths::find_for(Profile::current())`, with a
   `pub fn find_for(profile: Profile) -> Paths` that uses `profile.folder()` in place of
   `"hoard"` for library, store and settings. `find()` stays as the caller's entry point.
   Tests: each profile's library, store and settings end in the right folders (compare
   `ends_with`, since GLib's directories differ per machine).
6. **`originals.rs`**: `root()` uses `Profile::current().folder()`, through a
   `root_for(profile)` the tests call for both profiles.
7. **Background** (`portal.rs`, `background.rs`, `application.rs`):
   - `portal::request_background` returns `System::Refused` without touching D-Bus, and
     `portal::set_status` returns `false` without touching D-Bus, when
     `!Profile::current().background()`.
   - `App`'s initial `system` is `System::Refused` in the dev profile (today it starts
     as `NoPortal`), so the quit-before-close check at `close_window` sees the refusal
     from the first close.
   - `background::switches` takes the profile:
     `pub fn switches(profile: Profile, settings: Background, system: &System) -> Switches`;
     for `Devel` it returns both switches off and insensitive with `refused_note: false`,
     whatever `system` is. `on_close` already quits on `Refused`. Update its callers.
     Tests: the dev profile's switches for each `System` and stored pair; `on_close` in
     the dev profile through `Refused`. Existing tests pass `Profile::App`.
8. **`window.rs`**: where the `adw::ApplicationWindow` is built (around line 1679), add
   the `devel` CSS class when `Profile::current() == Profile::Devel`.
9. Run the crate's tests and clippy, with and without `--features devel`, one at a time.
   `cargo fmt -p hoard-gnome`. Commit.
10. Update gnome.md's Development copy section: drop "(`gnome-dev-profile`)" as the part
    not yet built, and name `profile.rs`.

The orchestrator, not the implementer, shows the window to the owner (last acceptance
check), with `cargo build -p hoard-server` first so the server is beside the program.

## Decisions made here

- The profile is an enum with `current()` from `cfg!`, so both branches compile and are
  unit-tested in the plain build (follows decision 0078's `cfg!()` rule).
- In the dev profile, Preferences shows no "system refuses" note: the switches are off
  and insensitive with no note, as gnome.md says.
- The About dialog keeps the app's icon name.

## State

Planned. Waiting for the owner's approval, and for their leave to show the development
copy's window on their desktop once at the end of the slice.

## Next step

When approved: dispatch the implementer (Sonnet) with this file.
