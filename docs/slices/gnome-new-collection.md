# Slice: gnome-new-collection

- Track: gnome-adding, milestone M2
- Design areas: [gnome-screens.md, Making a collection](../design/gnome-screens.md#making-a-collection),
  The sidebar (the plus in the Collections heading), The add button and its menu;
  [decision 0031](../decisions/0031-gnome-design-changes-three-points.md)
- Issues taken: #142 (keep New Collection reachable with no collections)
- Model: medium. Follows a known shape: a small dialog over a core command
  (`ShellModel::make_collection`), then navigation the window already does.

## Goal

A regular collection is made from the sidebar's plus, the add menu and Shift+Ctrl+N,
and then shown.

## Acceptance checks

- [ ] The Collections section's heading has a flat `list-add-symbolic` suffix, tooltip
  "New Collection", for a role that can make one (`abilities.make_collection`); it is
  absent otherwise. With no collections, the plus stays reachable (#142) as the owner
  chose: while there are none, the section holds one row, "New Collection" with
  `list-add-symbolic`, which opens the dialog; it goes when the first collection exists.
- [ ] The add menu has, under a separator, New Collection… (Shift+Ctrl+N), absent for a
  role that cannot make one. Keyboard Shortcuts lists Shift+Ctrl+N.
- [ ] The sidebar's plus makes a top-level collection; the menu and Shift+Ctrl+N make
  one inside the regular collection shown, at the top level from anywhere else.
- [ ] The dialog: an `AdwDialog` laid out as an alert, heading "New Collection", under
  it "In Reference › Anatomy" (the shown collection's path and name) or "At the top
  level", an `AdwEntryRow` "Name" with the focus, "Cancel" (Escape) and suggested
  "Create" (Enter), insensitive while the name is empty or only spaces.
- [ ] Create shows an `AdwSpinner` while `make_collection` runs. A refusal keeps the
  dialog open with the reason under the field, one sentence per
  `MakeCollectionError` in the catalog.
- [ ] Then the new collection is shown: one at the top level is in the sidebar,
  selected; one inside another is opened as a child of the place shown, and the
  sidebar keeps its top-level row selected. Its empty page reads "Drop files here, or
  add them, to put them in <name>".
- [ ] Unit tests in GTK-free code: the "In … / At the top level" line; whether Create
  is available for a name; where the collection goes for each place shown; each
  refusal's sentence.
- [ ] Strings in the catalog; generated files regenerated.
- [ ] Owner's eyes: both ways in, a refusal (a duplicate name), the new collection shown.

## Out of scope

- Renaming, moving, deleting, reordering and smart collections: M3 (decision 0031).

## Plan

1. **Text and rules, with no GTK: `crates/hoard-gnome/src/new_collection.rs`**, tested
   in the file (pattern: `progress.rs`).
   - `pub enum Where { Top, Inside { id: i64, path: Vec<String> } }` — `path` the names
     from the top down to and including the collection itself.
   - `pub fn where_line(at: &Where) -> String`: "At the top level", or "In Reference ›
     Anatomy" (the names joined by " › ", the catalog's placeholder `{path}`).
   - `pub fn can_create(name: &str) -> bool`: not empty after trimming whitespace.
   - `pub fn where_from(location: &Location, kind: Option<ShellCollectionKind>,
     search_everywhere: bool) -> Where`: Inside the regular collection shown (the same
     rule as `adding::joined_collections`; the path from `location.path` names plus
     `location.name`), else Top.
   - `pub fn reason(error: &MakeCollectionError) -> String`: one sentence each, to the
     pattern of Reasons in words: InvalidName by `NameProblem` (Empty "Give the collection
     a name"; TooLong "The name is too long"; ControlCharacter "The name has a character
     that can't be used"; Slash "A name can't contain a slash"); NameTaken "There is
     already a collection called {name} here"; ParentGone "The collection it was to go
     in is no longer in the library"; NotAllowed "This library does not let you make
     collections"; NoLibrary and NoAnswer "The library did not answer"; Failed
     "Something went wrong in the library". Reuse a catalog key whose text and note fit.
2. **The dialog: `crates/hoard-gnome/src/new_collection_dialog.rs`.** An `adw::Dialog`
   with no header bar, laid out as an alert (pattern: `share_dialog.rs` for an
   `AdwDialog` built in code; the HIG alert's spacing and the `title-2` heading): the
   heading "New Collection"; under it `where_line` dimmed; an `adw::PreferencesGroup`
   with one `adw::EntryRow` "Name" (the focus starts there); under it a label for the
   reason, hidden until a refusal, styled `error`; a row of two buttons, "Cancel"
   and the suggested "Create", which is insensitive while `!can_create(text)` and holds
   an `adw::Spinner` in place of its label while asked. Escape closes (as `AdwDialog`
   does by itself); Enter in the entry row activates Create when it can
   (`entry-activated`). Create calls `ShellModel::make_collection(name, parent)` and
   awaits it on the main loop (`glib::spawn_future_local`, as the Share dialog awaits
   the core): Ok closes the dialog and calls a `made(ShellCollection, Where)` callback;
   Err shows `reason` and keeps the dialog open and the name as typed; typing hides
   the reason again. A second Create while one is asked does nothing.
3. **Ways in.**
   - The window action `new-collection` (Shift+Ctrl+N, beside the others in
     `application.rs`) opens it with `where_from` the shown place; `new-collection-top`
     opens it at the top level. Both are enabled only while
     `abilities.make_collection` is true (set where `can_add` is set, from
     `Window::shell_changed`), and do nothing while another dialog is open
     (`visible_dialog`).
   - The add menu (`window.rs`): a second section after a separator, "New Collection…"
     → `win.new-collection`, its item hidden when the action is disabled
     (`hidden-when` = `action-disabled`, as the main menu's Share does).
   - The sidebar (`sidebar.rs`): the Collections section's `suffix`, a flat
     `gtk::Button` with `list-add-symbolic`, tooltip "New Collection", action
     `win.new-collection-top`, visible only while the role can make one. While the
     collections are read, there are none, and the role can make one, the section holds
     a single placeholder item, "New Collection" with `list-add-symbolic`, which is not
     a place: `places` holds a marker for it (e.g. an `Option<Place>` per index, or a
     separate index), and activating it activates `win.new-collection-top` and leaves
     the selected row as it was. The placeholder goes when the first collection exists.
     `rows()` gains the placeholder so it is tested with the rest.
4. **Then it is shown** (window): `made` with Top → `Sidebar::choose(Place::Collection {
   id, name })`, which selects its row (the shell state already holds it: the core
   appends a top-level collection before it answers). With Inside → the content goes to
   the child as a folder tile would (`child_location` from the place shown, built from
   the new collection's id and name), so the sidebar keeps the top-level row selected.
5. **Keyboard Shortcuts**: Shift+Ctrl+N in the library section.
6. **Strings** for everything above; `cargo xtask strings`.
7. **Docs.** gnome-screens.md, The sidebar: replace the note that today a library with
   no collections shows no heading with the placeholder row (the owner's choice for
   #142); Making a collection: anything learned building it. gnome.md: an as-built line
   where it fits (Navigation or Adding media).
8. **Local checks**, one at a time with a time limit: `cargo test -p hoard-gnome
   new_collection`, `cargo test -p hoard-gnome sidebar`, `cargo clippy -p hoard-gnome
   --all-targets`, `cargo fmt --all`, `cargo xtask strings`.

## Decisions made here

- #142: a placeholder row "New Collection" in the empty Collections section, which
  makes the heading and its plus draw (owner, 2026-12-16; to write into gnome-screens.md,
  The sidebar, with the plan).

## State

Built: steps 1 to 7 done; local checks pass (new_collection, sidebar, clippy). Owner's eyes pending.

Built in b4c319c; main merged in (82f2f67). Finish-slice: scope matches the plan; the
independent review (Opus) ran once, its findings below are being fixed (not reviewed
again). Dropped: the active library changing while the dialog is open (a modal dialog
blocks the ways to switch). The runtime's libadwaita (GNOME 51) has
`adw_sidebar_section_set_suffix`, checked on the owner's machine, 2026-12-17.

## Next step

The implementer fixes these, in this slice's files, and returns a report.

1. **Shift+Ctrl+N under the viewer.** Add `new-collection` and `new-collection-top` to
   the window's library actions that the viewer turns off (`window_actions` in
   `Window::new`), so the grid under the viewer never changes place (gnome-screens.md,
   the viewer's States). Enabled again on leaving the viewer only if the role can make
   one.
2. **A new top-level collection stays chosen.** When the answer arrives before the
   shell's state lists the collection (a queued older state, or collections not yet
   read), choose it once it is listed: use the sidebar's `pending` mechanism (a
   `Sidebar::choose_when_listed(id)`, or `choose` setting `pending` when the row is not
   there yet), so `update` does not fall back to All.
3. **Copy.** "There is already a collection called “{name}” here" (curly quotes, as the
   catalog's other names are quoted). `cancel`'s note names GNOME New Collection.
4. **The index-to-place mapping** as a pure `places(&Rows) -> Vec<Option<Place>>` beside
   `rows()`, used by the widget, with a test (placeholder present and absent, the
   selection offset after it).
5. **The same rule as adding.** `new_collection_at` gives `where_from` the shown grid
   state's `place` (as `add_collections` does), not `self.location.place`.
6. **While asked** the name row is insensitive, so a refusal names the text shown.
7. **Guard the suffix.** Set `suffix` only if `AdwSidebarSection` has the property
   (`ObjectExt::find_property`); without it, log once and leave the plus out (the
   placeholder and the menu still make collections).
