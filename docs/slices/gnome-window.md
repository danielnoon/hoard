# Slice: gnome-window

- Track: gnome-app, milestone M2
- Design areas: [gnome-screens.md](../design/gnome-screens.md#the-window) (The window:
  Size, What changes with width, The sidebar, The content header, Keys that work
  everywhere; The main menu; Keyboard Shortcuts and About; Starting; Icons),
  [gnome.md](../design/gnome.md) (Settings, Resources, Async),
  [core.md](../design/core.md) (`shell()`, the `ShellModel`), [strings.md](../design/strings.md)
- Model: medium (Sonnet). The plan follows established widgets and the pattern
  `gnome-bundled-server` set for crossing from the core to the main loop; the hardest
  decision left is keeping the sidebar's selection by place while the shell's state
  replaces its collections.

## Goal

The GNOME app opens to the library's window as gnome-screens.md draws it: a sidebar with
All, the Inbox and its count, Tags and the top-level collections from the shell; a
content header with the place's name; the sidebar over the content below 700 sp; the
main menu with Keyboard Shortcuts and About; and the window's size kept across starts.

## Acceptance checks

- [ ] Settings (`settings.rs`), unit tests: a missing, unreadable or garbled file gives
      the defaults (1200 × 760, not maximised); what is written reads back; writing
      replaces the file through a temporary one and leaves no temporary behind.
- [ ] The sidebar's rows (`sidebar.rs`), unit tests over a pure function of
      `ShellState` and the chosen place, no GTK: the Inbox's count is shown only above
      zero; collections come in the state's order, regular with `folder-symbolic`,
      smart with `folder-saved-search-symbolic`, `Other` with `folder-symbolic`; unread
      collections (`None`) are none; the chosen place stays chosen when the collections
      change; a chosen collection that is gone gives All.
- [ ] Under Broadway (orchestrator), a fresh settings file: the window opens at
      1200 × 760 (or as large as Broadway's screen allows); the sidebar's header says
      "Hoard" with the main menu button (`open-menu-symbolic`, tooltip "Main Menu");
      All (chosen), Inbox and Tags with their icons, the tag and inbox icons drawn from
      the app's resource, not the missing-image icon; a "Collections" heading with no
      rows in a new library; the content header's title is "All", and choosing another
      row changes it to that place's name.
- [ ] Under Broadway, a library with two top-level collections (one regular, one smart,
      made with `hoard-dev --socket <library>/server.sock collection-make` while the app
      is not running) and one item in the Inbox: the collections show in order with their
      icons, a name too long for the row is cut with an ellipsis and whole in its
      tooltip, and the Inbox shows its count; an item added to the Inbox while the app
      runs raises the count.
- [ ] Under Broadway, with the window under 700 sp wide (`width=600` in the settings
      file): the sidebar is hidden and the header has the sidebar button
      (`sidebar-show-symbolic`, "Show Sidebar"); the button and F9 slide it over the
      content; choosing a place, and Escape, put it away. Over 700 sp the button is gone
      and F9 does nothing.
- [ ] Under Broadway: F10 opens the main menu with Keyboard Shortcuts and About Hoard;
      Ctrl+? and the menu item open Keyboard Shortcuts listing F10, F9, Ctrl+?, Ctrl+W
      and Ctrl+Q; About shows the icon, "Hoard", the version, the website and issue
      links, and a Troubleshooting page holding what Copy Details copies.
- [ ] Under Broadway: after a resize, then Ctrl+Q, the next start opens at that size;
      maximised, then closed with the close button or Ctrl+W, the next start opens
      maximised; `settings.ini` shows the values.
- [ ] Under Broadway: the starting, could-not-start and stopped pages show in the
      content pane with the sidebar beside them (the in-use check of
      `gnome-bundled-server` repeated).
- [ ] CI's Flatpak builds with the resource compiled in the SDK, and on the owner's
      desktop the window opens at its default size, the icons are drawn, the sidebar
      folds under 700 sp, and the size is remembered.
- [ ] `cargo xtask check` passes.

## Out of scope

- The New Collection button in the Collections heading: `gnome-new-collection`.
- Add, search and view options in the content header: `gnome-add`, `gnome-search`,
  `gnome-view-options`. The 500 sp breakpoint: `gnome-search` (owner's choice,
  2026-12-10). Until search, the header's title is the place's name at every width.
- Upload progress at the sidebar's foot and in the narrow header: `gnome-add-progress`.
- Share With Other Devices and Preferences in the main menu, and Ctrl+comma:
  `gnome-share-dialog`, `gnome-background`.
- The viewer page of the navigation view: `gnome-viewer`. Here the navigation view holds
  the library page only.
- What each place shows, focus in the grid, and the banner over a grid while the library
  starts again: `gnome-grid`. The place and scroll position last open
  (`keep_last_shown`), choosing the row already chosen to go to the top level, the path
  bar and Alt+Left: `gnome-places`.
- Closing the window hiding the app: `gnome-background`. Here closing quits, as now.
- Dropping files on the window: `gnome-add`.

## Plan

1. **Resources.** `crates/hoard-gnome/build.rs` calls
   `glib_build_tools::compile_resources(&["resources"],
   "resources/resources.gresource.xml", "hoard.gresource")`; `glib-build-tools =
   "0.22.8"` under `[build-dependencies]` (owner's choice, 2026-12-10). The XML has prefix
   `/dev/beaw/Hoard` and the files `icons/scalable/actions/tag-symbolic.svg` and
   `icons/scalable/actions/inbox-symbolic.svg`, copied from the GNOME Icon Development
   Kit at commit `ec29596a6ed363cbad1f6b36ac64f76f30d41ea0`
   (`https://gitlab.gnome.org/api/v4/projects/Teams%2FDesign%2Ficon-development-kit/repository/files/icons%2Ftag.svg/raw?ref=ec29596a6ed363cbad1f6b36ac64f76f30d41ea0`,
   and `inbox.svg` the same way), unchanged, with a line in a `README` beside them
   naming the source, commit and CC0-1.0. `main` registers it with
   `gio::resources_register_include!("hoard.gresource")` before `run()`;
   GtkApplication adds `<base>/icons` to the icon theme itself. If `cargo xtask
   flatpak-sources` output or the manifest needs anything for the build script, add it.

2. **Settings** (`settings.rs`), as gnome.md's Settings section says: `pub struct
   WindowSize { pub width: i32, pub height: i32, pub maximized: bool }` with `Default`
   1200 × 760 not maximised; `pub struct Settings` with `pub fn load(path: PathBuf) ->
   Settings`, `pub fn window(&self) -> WindowSize`, `pub fn set_window(&mut self, size:
   WindowSize) -> std::io::Result<()>`, over a `glib::KeyFile` (group `window`, keys
   `width`, `height`, `maximized`); written to `settings.ini.tmp` and renamed. A width or
   height under the window's minimum (360 × 294) is taken as the default. The path is
   `paths.rs`'s new `settings: glib::user_config_dir()/hoard/settings.ini`, the
   directory made when writing. Tests in a temporary directory under
   `std::env::temp_dir()` named for the test (no new crate).

3. **The window's frame** (`window.rs`), plain builders as now:
   `adw::ApplicationWindow` (default size from the settings, maximised if it was;
   `width-request` 360, `height-request` 294) → `adw::ToastOverlay` →
   `adw::NavigationView` with one `adw::NavigationPage` (tag `library`, title "Hoard")
   → `adw::OverlaySplitView` whose sidebar and content are each an `adw::ToolbarView`
   with an `adw::HeaderBar`. The content's toolbar view holds today's stack of status
   pages; the "nothing" page stays empty when the library is ready.
   - One `adw::Breakpoint` on the window, condition `max-width: 700sp`, setting the
     split view's `collapsed` to true and the sidebar button's `visible` to true.
   - The content header: a `gtk::ToggleButton` (`sidebar-show-symbolic`, tooltip "Show
     Sidebar", hidden over 700 sp) bound both ways to the split view's `show-sidebar`;
     an `adw::WindowTitle` as the title widget, its title the chosen place's name.
   - F9: a `win.toggle-sidebar` action that flips `show-sidebar` only while collapsed.
     Ctrl+W: the window's own `window.close`, which is `close-request`, which quits as
     now. Escape while the overlaid sidebar shows puts it away (an
     `gtk::EventControllerKey` or the split view's own handling, whichever works).
     Choosing a place while collapsed puts it away.

4. **The sidebar** (`sidebar.rs`): `pub enum Place { All, Inbox, Tags, Collection { id:
   i64, name: String } }` with `fn title(&self) -> String`. A pure `pub fn rows(state:
   &ShellState) -> Rows` (`inbox_count: Option<u64>`, `Some` only above zero;
   `collections: Vec<CollectionRow { id, name, icon: &'static str }>`) and `pub fn
   keep(chosen: &Place, rows: &Rows) -> Place`, both tested. The widget: an
   `adw::Sidebar` in the sidebar's toolbar view; its header bar's title is "Hoard"
   (`adw::WindowTitle`) with a `gtk::MenuButton` at its end (`open-menu-symbolic`,
   tooltip "Main Menu", `primary` so F10 opens it). A first section with no title: All
   (`view-grid-symbolic`), Inbox (`inbox-symbolic`, its count a `gtk::Label` with the
   `dim-label` style as the item's suffix, hidden at zero or unread) and Tags
   (`tag-symbolic`). A second section titled "Collections", its items rebuilt from
   `rows` at each state, the chosen one selected again by `keep`; each item's tooltip is
   its name and its title ellipsizes. `drag-motion-activate` off on every item.
   Activating an item sets the place, the content title and, collapsed, hides the
   sidebar.

5. **The shell on the main loop** (`application.rs`): when the core is kept (the
   first `CoreMade`), `core.shell().watch(listener)` with a `ShellListener` whose
   `on_change` sends the `ShellState` on a `futures_channel::mpsc::unbounded` channel;
   a future spawned with `glib::spawn_future_local` receives each state and gives it to
   the sidebar (gnome.md, Async). The listener lives as long as the app; nothing
   unwatches it before quitting.

6. **The main menu, Keyboard Shortcuts and About.** A `gio::Menu` with "Keyboard
   Shortcuts" (`app.shortcuts`) and "About Hoard" (`app.about`). `app.shortcuts` on
   `<Control>question` builds an `adw::ShortcutsDialog` in code (owner's choice,
   2026-12-10): one `adw::ShortcutsSection` "General" with `adw::ShortcutsItem`s for the
   main menu (F10), show or hide the sidebar (F9), Keyboard Shortcuts (Ctrl+?), close the
   window (Ctrl+W) and quit (Ctrl+Q), every title from the catalog, in one function a
   later slice adds its keys to. `app.about` builds an `adw::AboutDialog`: application
   icon `APP_ID`, name "Hoard", version `CARGO_PKG_VERSION`, developer name "The Hoard
   contributors", website `https://github.com/danielnoon/hoard`, issue URL
   `https://github.com/danielnoon/hoard/issues`, licence MIT or Apache-2.0
   (`gtk::License::MitX11` with an `add_legal_section` for Apache-2.0, or a custom
   licence line, whichever the dialog shows plainly), and `debug_info` the text Copy
   Details copies (the same `details()`, with the server's version read as Copy Details
   reads it).

7. **Keeping the size.** Before the window hides on quitting (Ctrl+Q, the close button,
   Ctrl+W, `app.quit` from outside), the app writes the window's `default-width`,
   `default-height` (its unmaximised size) and `maximized` to the settings; a failure to
   write is logged and does not stop the quit.

8. **Strings**: every new text enters `strings/catalog.toml` with a note: "All", "Inbox",
   "Tags", "Collections", "Main Menu", "Show Sidebar", "Keyboard Shortcuts", "About
   Hoard", "General", the five shortcut titles ("Main Menu", "Show or Hide the Sidebar",
   "Keyboard Shortcuts", "Close the Window", "Quit"), "The Hoard contributors", and the
   licence line if one is used; the Inbox count is a number formatted by the app, not a
   string. `cargo xtask strings` regenerates.

9. **Docs**: gnome-screens.md only where a widget differs from what it names; gnome.md's
   Settings and Resources sections to what was built; dependencies.md's glib-build-tools
   and icon rows already say what this plan uses.

## Decisions made here

Owner's choices, 2026-12-10:

- The app's settings are a GLib key file, `hoard/settings.ini` in the user config
  directory, not GSettings ([gnome.md](../design/gnome.md#settings)).
- Keyboard Shortcuts is built in code from the strings catalog, not from a
  `shortcuts-dialog.ui` ([gnome-screens.md](../design/gnome-screens.md#keyboard-shortcuts-and-about)).
- The bundled icons are in a GResource compiled by glib-build-tools 0.22.8
  ([gnome.md](../design/gnome.md#resources),
  [dependencies.md](../design/dependencies.md#gnome)); the icons are the Icon
  Development Kit's, CC0-1.0.
- The 500 sp breakpoint comes with `gnome-search`, the first slice with something to
  move there ([ROADMAP.md](../ROADMAP.md)).

## State

Approved by the owner, 2026-12-10. Built by the implementer, 2026-12-10, steps 1 to 9.

**Built:** `build.rs`, `resources/` (two icons, README, gresource XML), `settings.rs`,
`sidebar.rs`, `dialogs.rs`, the new `window.rs` frame, the shell watch, menu, actions and
size-keeping in `application.rs`, strings in the catalog (regenerated), docs.
`cargo xtask check` passed.

**Shown under Broadway (1024 px screen):**

- Fresh settings: window opens (clamped to Broadway's 1024 width; `settings.ini` then
  read `width=1024`); sidebar header "Hoard" with the menu button; All (chosen), Inbox,
  Tags with their icons drawn (tag and inbox from the resource); content title "All";
  choosing Tags retitles it. F10 opens the menu with Keyboard Shortcuts and About Hoard.
- Keyboard Shortcuts opened from the menu: F10, F9, Ctrl+?, Ctrl+W, Ctrl+Q under
  "General". About opened: icon (placeholder, no app icon installed), "Hoard", "0.0.0",
  Website, Report an Issue, Troubleshooting, Legal.
- Library with two collections (regular, long name; smart) and one Inbox item: both
  rows with icons, long name ellipsized with the whole name in its tooltip, Inbox count
  1; an item committed while the app ran raised it to 2 with the chosen collection kept.
- `width=600`: sidebar hidden, sidebar button shown; F9 slid the sidebar over; Escape put
  it away; the button showed it; choosing Inbox put it away and retitled. Over 700 sp
  (1000 wide) the button was absent.
- After Ctrl+Q the file held the size; opened with `width=1000` the window took it.
  Maximised, then Ctrl+W: `maximized=true` written, no `.tmp` left.
- With another server holding the library: "The Library Could Not Start" showed in the
  content with the sidebar beside it.

**Not shown:** Ctrl+? opening the dialog by key under Broadway (the synthesised key did
not arrive; the menu item opened it); a resize by dragging (Broadway's size is clamped);
F9 doing nothing over 700 sp (the action is disabled there; not seen); the starting
page and the stopped page beside the sidebar (only could-not-start); that a maximised
start restores maximised (the file was written; the second start was not made); the
Troubleshooting page's text (page opened mid-transition); the Flatpak build and the
owner's desktop.

**Departures and findings:**

- `adw::Sidebar` does not draw the heading of a section with no items, so a new library
  shows no "Collections" heading (the acceptance line says it should). Closest the plan
  allows: left as it is, noted in gnome-screens.md; `gnome-new-collection` needs a
  placeholder or its own row to keep the plus reachable.
- `futures-util` (no default features) added to `hoard-gnome` for `StreamExt::next`;
  `futures-channel` alone has no async receive. Needs the owner's yes; row added to
  dependencies.md.
- `Rows` has `collections_known`, so a chosen collection is kept while the shell's
  collections are unread (`None`), rather than falling to All on every reconnect.
- The About licence is `gtk::License::Custom` with a catalog line, not MIT with an
  Apache legal section.
- A place change forced by a vanished collection also puts the overlaid sidebar away.

## Finishing (orchestrator, 2026-12-10)

- Step 1, acceptance checks, under Broadway `:8` with scratch `XDG_*` directories and a
  library made by a hand-started server: two collections by `hoard-dev collection-make`
  (one regular with a long name, one smart) and an Inbox item by a tus upload over the
  socket and `hoard-dev commit`. Seen: the sidebar with "Hoard", the menu button, All,
  Inbox (count 1), Tags with the resource's icons, "Collections" with both rows and
  their icons, the long name cut and whole in its tooltip; choosing Recent retitles the
  content; an item added while the app ran raised the count to 2. F10 opens the menu
  (Keyboard Shortcuts shows Ctrl+? beside it). `gapplication action dev.beaw.Hoard
  shortcuts` and `about` open the dialogs: the five keys under General; About with
  "Hoard", "The Hoard contributors", 0.0.0, Website, Report an Issue, Troubleshooting
  whose Debugging Information is the Copy Details text, Legal. Quit wrote
  `width=1024 height=760 maximized=false`. With `width=600`: sidebar hidden, sidebar
  button; F9 slides it over; choosing Inbox retitles and puts it away; Escape puts it
  away. Maximised: sidebar beside, no button, F9 changes nothing; Ctrl+W wrote
  `maximized=true` with width 600, and the next start opened maximised. Four kills:
  "The Library Stopped" beside the sidebar; a slow stand-in server: "Starting the
  Library…" beside it. Not shown: Ctrl+? by key (neither the browser's key nor a
  dispatched DOM event reached the app under Broadway, where F10 and F9 did); the
  "Collections" heading in a new library (not drawn; owner: left to
  `gnome-new-collection`); a drag resize; the Flatpak and the owner's desktop.
- Step 2: `cargo xtask check` passed on 7176197.
- Step 3, scope: every file is in the plan. futures-util, added without asking, kept by
  the owner (2026-12-10).
- Step 4, docs: dependencies.md (futures-util, the owner's choice), gnome-screens.md
  (the empty section's heading), gnome.md's Settings rewrapped.
- Step 5: reviewed on Opus, one pass, 2026-12-10. Four defects, below, back to the
  implementer (the fourth confirmed under Broadway: at `width=600` F10 does nothing).
  Filed as issues at close: the settings write without fsync (`KeyFile::save_to_file`),
  no upper bound on width and height, other keys erased by a write; a second quit
  saving again; a second Ctrl+? or About stacking a dialog; Ctrl+W with a dialog open
  quitting the app; the empty Collections heading for `gnome-new-collection`.

## Next step

Implementer: fix these four defects from the review, with unit tests where `sidebar.rs`'s
pure functions hold the rule; run `cargo xtask check` (with `ANDROID_HOME`); commit.

1. **A library switch keeps an old collection** (`sidebar.rs`, `keep` and
   `collections_known`). The shell's collections are `None` only after the active library
   changes (`start_over`), never on a reconnect, so `collections_known` keeps a
   collection of the old library, and one of the new library with the same id is then
   chosen under its own name. Drop `collections_known`: as the plan says, unread
   collections are none, and a chosen collection that is gone gives All. Test it.
2. **The Collections section is rebuilt on every state** (`sidebar.rs`, `update`): each
   Inbox count or connection change runs `remove_all` and appends again, which destroys
   the focused row and its tooltip. Rebuild the section only when the collections shown
   differ from the new rows; set the Inbox count on its own.
3. **A change of place the person did not make closes the overlaid sidebar**
   (`window.rs` `chosen_changed`, `sidebar.rs`): only a person's choice of a row (and
   Escape, and F9) puts the sidebar away; a place replaced by `update` (a collection
   gone or renamed) changes the title only.
4. **F10 does nothing in a narrow window**: the only menu button is in the hidden
   sidebar. Give F10 to a `win.main-menu` action (not the button's `primary`) that,
   when the split view is collapsed, shows the sidebar and then pops the menu up, and
   otherwise pops it up. The design's "Main menu: F10" holds at every width.

Also: the stale doc comment on `install_actions` in `application.rs`.
