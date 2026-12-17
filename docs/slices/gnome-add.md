# Slice: gnome-add

- Track: gnome-adding, milestone M2
- Design areas: [gnome-screens.md, Adding](../design/gnome-screens.md#adding) (the add
  button and its menu, Drop and paste, Where they go); [gnome.md, Adding
  media](../design/gnome.md#adding-media); [core.md](../design/core.md) for the upload
  list it calls
- Issues taken: none
- Model: medium. The hardest decision left is GTK plumbing with a known shape: a
  window-wide drop target with a preloaded file list, and a Ctrl+V that a focused text
  field keeps. The core's upload list is built and tested; this slice only calls it.

## Goal

From the GNOME app, files and folders are added by the add button and its menu, by a
drop on the window and by pasting, start uploading at once, and join the regular
collection being shown.

## Acceptance checks

- [ ] The content header holds an `AdwSplitButton` after the sidebar button and before
  the scope switch: `list-add-symbolic`, tooltip "Add Files", the arrow's tooltip "More
  Ways to Add". Its menu holds Add Files… and Add Folder… (the later slices of this
  track add Add With Options… and, under a separator, New Collection…).
- [ ] The plus, Add Files… and Ctrl+O open `GtkFileDialog::open_multiple`, titled "Add
  Files", accept label "Add", with the filters "Pictures, Video and Sound" (default:
  `image/*`, `video/*`, `audio/*`) and "All Files"; Add Folder… opens
  `select_multiple_folders`, titled "Add Folder". Each opens at the folder last added
  from in this run (the parent of the first file or folder chosen last), and at the
  chooser's own default before the first add.
- [ ] What is chosen is handed to `UploadQueue::add` at once, with no further step.
- [ ] One `GtkDropTarget` for `gdk::FileList` covers the whole window, the viewer
  included. While a drag of files is over it, an overlay covers the window with
  `upload-symbolic` and "Drop to Add 12 Files" ("Drop to Add 1 File" for one), or "Drop
  to Add" when the count is not known; the overlay leaves when the drag leaves or drops.
  Dropping adds the files and folders.
- [ ] Ctrl+V with focus anywhere but a text field adds the files on the clipboard, or
  else a copied picture as PNG named "Pasted Image 2026-12-16 14-03-22.png" (local
  time); text on the clipboard does nothing. Ctrl+V in the search entry still pastes
  text into it.
- [ ] While an `AdwDialog` is open over the window, neither a drop nor Ctrl+V adds
  anything.
- [ ] Added while a regular collection is shown (its grid, or a search scoped to it),
  `AddOptions::collections` holds that collection's id; from All, the Inbox, Tags, a
  tag, a smart collection or a search scoped Everywhere it is empty. Every add sends
  the local time zone's GLib identifier as `time_zone`.
- [ ] For a role that cannot add, or before the role is read, there is no add button,
  Ctrl+O and Ctrl+V add nothing, and a drag shows no overlay and is refused.
- [ ] Keyboard Shortcuts lists Ctrl+O and Ctrl+V in the library's section.
- [ ] `upload-symbolic.svg` is bundled from the Icon Development Kit at the commit the
  icons README names, listed in the GResource and the README.
- [ ] Every new string is in `strings/catalog.toml`, and `cargo xtask strings` has
  regenerated `crates/hoard-gnome/src/strings.rs` (and the Android file) with them.
- [ ] Unit tests in the new module pass with `cargo test -p hoard-gnome adding`: the
  drop label for a list of files, of one file, and with a folder or an unknown entry in
  it; the pasted picture's name for a given `glib::DateTime`; the collections an add
  joins for each place above.
- [ ] `docs/design/gnome.md`'s "Adding media" says what the app does as built: which
  module, the drop target, the paste rule, the folder kept for the run.
- [ ] Owner's eyes, in a Flatpak build: a file and a folder each added by the chooser,
  by a drop from Files and by a paste from Files, and a picture pasted from a browser,
  arrive in the Inbox (and in the collection shown) once ready; a folder chosen or
  dropped inside the sandbox is read through to its files (the design's "Folders
  through the sandbox" finding, written into gnome-screens.md's "Left to the slices"
  with what was seen).

## Out of scope

- Anything that shows progress, the upload list, toasts, notifications or the question
  before a quit: `gnome-add-progress`. Until then an add shows nothing until each item
  appears once ready.
- Add With Options and its menu item: `gnome-add-with-options`. New Collection… and
  Shift+Ctrl+N: `gnome-new-collection`.
- Showing a file the library refused, and any change to what the chooser offers beyond
  the design's two filters: `formats-clients` (decision 0071).
- A failure to add because there is no library (`AddError::NoLibrary`) is written to
  standard error only; the design shows nothing for it.
- Drags that start inside the app (no tile is a drag source in M2).

## Plan

1. **A new module `crates/hoard-gnome/src/adding.rs`**, which owns everything this
   slice draws and does, so `window.rs` (2,200 lines) only builds and wires it. Pattern:
   `item_actions.rs` (a struct made once the core is made, holding what it needs, with
   pure helpers tested below it).
   - Pure, tested functions with no GTK widgets:
     - `fn drop_label(entries: Option<&[Entry]>) -> String`, where `Entry` is
       `File` or `Folder` or `Unknown`: the count is known only when every entry is a
       file. (Folders are counted as unknown: their files are not read before the drop.)
     - `fn pasted_image_name(now: &glib::DateTime) -> String`: "Pasted Image
       %Y-%m-%d %H-%M-%S.png" from `strings`.
     - `fn joined_collections(place: &Place, kind: Option<ShellCollectionKind>,
       search_everywhere: bool) -> Vec<i64>`.
   - `pub struct Adding` made with the window, the upload list
     (`HoardCore::uploads()`), and a closure that returns the collections an add joins
     right now (Content answers it from the shown grid's `GridState` and the scope).
     It holds the last folder (`RefCell<Option<gio::File>>`) and whether the role can
     add (`Cell<bool>`), set from `Window::set_shell_state` where `can_add` is set
     today.
   - `pub fn add_files(&self)`, `pub fn add_folders(&self)`: the two `GtkFileDialog`s
     as the checks say, awaited with `glib::spawn_future_local`; a dismissed chooser
     adds nothing.
   - `fn add_paths(&self, files: Vec<gio::File>)`: keeps the first's parent as the last
     folder (choosers only), takes each `gio::File::path()` (one with no path is
     skipped and logged), and calls `UploadQueue::add(paths, AddOptions { collections,
     tags: vec![], time_zone })`, `time_zone` from `glib::TimeZone::local()
     .identifier()`. `AddError` is logged as `hoard-gnome: …`, the existing pattern.
   - `pub fn paste(&self)`: reads the window's `gdk::Clipboard`. If its formats
     contain `gdk::FileList`, read that and add the files; else if they contain a
     texture, read it, `save_to_png_bytes()`, and `UploadQueue::add_image(name, png,
     options)`; else nothing.
   - The drop target: `gtk::DropTarget::new(gdk::FileList::static_type(),
     gdk::DragAction::COPY)` with `preload` on, on the window. `enter` and
     `notify::value` set the overlay's label (stat each preloaded file with
     `gio::File::query_file_type` to tell a folder, which is fast for local paths;
     anything not yet loaded is unknown); `enter` refuses (returns empty actions) when
     the role cannot add or a dialog is open (`adw::ApplicationWindow::visible_dialog`);
     `leave` and `drop` hide the overlay; `drop` adds.
   - The overlay: a `gtk::Overlay` put between the `AdwToastOverlay` and the
     navigation view in `Window::new`, holding a custom box (an `AdwStatusPage`-like
     icon and title, `upload-symbolic`), hidden by default, `can-target` off so it does
     not take the drag from the target; style it in `resources/style.css` as a dimmed
     cover (`.drop-overlay`), following the existing CSS there.
2. **The header.** In `Window::new`, an `adw::SplitButton` after `sidebar_button`,
   whose click activates `win.add-files` and whose menu is a `gio::Menu` with
   "Add Files…" → `win.add-files` and "Add Folder…" → `win.add-folder`. Its visibility
   follows `can_add == Some(true)`.
3. **Actions and keys.** Window actions `add-files`, `add-folder` (enabled only while
   the role can add), with Ctrl+O on `add-files` registered beside the other accels in
   `application.rs`. Ctrl+V is **not** an application accel, which would take it from
   text fields: it is a `gtk::ShortcutController` on the window in the bubble phase
   (`gtk::PropagationPhase::Bubble`) with a `<Control>v` shortcut calling
   `Adding::paste`, so a focused text widget handles Ctrl+V first; the shortcut does
   nothing while a dialog is open or the role cannot add.
4. **The icon.** Fetch `icons/upload.svg` from the Icon Development Kit at commit
   `ec29596a6ed363cbad1f6b36ac64f76f30d41ea0`
   (`https://gitlab.gnome.org/Teams/Design/icon-development-kit/-/raw/<commit>/icons/upload.svg`),
   copy it unchanged as `resources/icons/scalable/actions/upload-symbolic.svg`, add it
   to `resources.gresource.xml` and to the README's list. If the file is not at that
   commit, stop and report.
5. **Strings** in `strings/catalog.toml`, in a new section for adding, with notes
   naming the GNOME place each is shown: `add_files` ("Add files", label; the tooltip,
   chooser title and menu item with `dialog = true` where the item opens a chooser —
   follow how existing entries pair a label and its `…` form), `more_ways_to_add`,
   `add_folder`, `add` (the accept label), `pictures_video_and_sound`, `all_files`,
   `drop_to_add_files` (plural, `count`), `drop_to_add`, `pasted_image` (args `date`,
   `time`), and the two shortcut descriptions. Run `cargo xtask strings` and commit the
   generated files.
6. **Keyboard Shortcuts** (`dialogs.rs`): Ctrl+O and Ctrl+V in the library section.
7. **Docs.** `docs/design/gnome.md`, "Adding media": a paragraph on what the app does
   as built. After the owner looks, gnome-screens.md's "Left to the slices" item
   "Folders through the sandbox" says what was seen.
8. **Checks to run locally**, one at a time with a time limit: `cargo test -p
   hoard-gnome adding`, `cargo clippy -p hoard-gnome --all-targets`, `cargo fmt`. No
   workspace-wide command. The Flatpak build is the orchestrator's, for the owner's
   look.

## Decisions made here

- The Add Files chooser's starting folder is kept while Hoard runs, not across restarts
  (owner, 2026-12-16; gnome-screens.md, The add button and its menu).
- A pasted picture is named for the local date and time as GNOME's Screenshot names its
  files, "Pasted Image 2026-12-16 14-03-22.png" (owner, 2026-12-16; gnome-screens.md,
  Drop and paste).

## State

Approved by the owner, 2026-12-16. Built in 778e506. Finish-slice: acceptance checks
read in code (GUI checks wait for the owner's Flatpak look); scope matches the plan
(the overlay wraps the window's content rather than sitting under the toast overlay:
kept); the as-built paragraph in gnome.md was compared. The independent review (Opus)
has run once; its findings are below, being fixed. CI on 778e506 was still running.

The owner decided on 2026-12-16 that a plural in the strings catalog may carry
`label = true` (decision record by the orchestrator).

## Next step

The implementer fixes the review's findings, in this slice's files, and returns a
report. These fixes are not reviewed again.

1. **Drop target accepts any drag.** `adding.rs` `connect_accept` replaces the class
   handler's format check (first-wins accumulator), so a text drag shows the cover.
   The handler must also require that the drop offers a `gdk::FileList` (check
   `drop.formats()` against the target's formats, e.g. `contain_type`) and the COPY
   action, or be removed so the class handler runs while `enter` refuses.
2. **The empty-library page's "Add Files…" button** (gnome-screens.md, A grid, States:
   "Add Files…, from `gnome-add`"). In `grid/view.rs`, the Empty library status page
   (not the one for a role that cannot add) gets a button "Add Files…" with the
   `pill` and `suggested-action` styles, action `win.add-files`, centred under the
   body. Reuse `add_files_item` for its label if the catalog's form fits, otherwise add
   a key. Acceptance: the button shows on an empty library for a role that can add and
   opens the chooser.
3. **Plurals may carry `label`.** Extend `xtask/src/strings` so a plural may have
   `label = true` (and only that of `label`/`dialog`/`gnome`/`android`; `dialog` stays
   text-only): GNOME raises both `one` and `other` to title case by the same rule as
   text; Android takes them as written. Update the check's rule and its tests, and
   `docs/design/strings.md` (the fields table and "Rules the check enforces"). Then
   write `drop_to_add_files` in sentence case ("Drop to add 1 file", "Drop to add
   {count} files") with `label = true`, regenerate with `cargo xtask strings`, and check
   the GNOME output is "Drop to Add 1 File" / "Drop to Add 12 Files" (the existing
   unit tests). Run the xtask's own tests (`cargo test -p xtask strings` or the
   narrowest name that covers it).
4. **Catalog notes.** `add_folder`'s note: only the folder chooser's title.
   `pasted_image`'s note: say it is the file name on every platform that pastes, kept
   in this form by the owner's choice.
5. **A browser's copied picture.** In `paste`, when the clipboard's file list has no
   entry with a local path and the clipboard also offers a texture, add the texture
   instead.
6. **Re-check the role after a chooser.** `chosen` adds nothing unless `open()` holds
   (role still can add) — but a chooser's own modal dialog is not an `AdwDialog`, so
   check only the role there.
7. **No blocking on the main thread.** `show_cover` stats every preloaded file on the
   main thread: read the types off it (`gio::spawn_blocking` on the paths, or
   `query_info_future`), show "Drop to Add" until they are read, and ignore an answer
   for a drag that has left. If `gdk::Texture` is `Send`, encode the pasted PNG in
   `gio::spawn_blocking` too; if not, leave it and say so.
8. **Adds dropped without a word.** In `Window::set_core`, give `Adding` the upload list
   before any early return (the `Thumbnails::new` failure path). `add_paths` and
   `add_picture` log `hoard-gnome: …` when there is no upload list yet.
