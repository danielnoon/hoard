# Slice: gnome-add-with-options

- Track: gnome-adding, milestone M2
- Design areas: [gnome-screens.md, Add With Options](../design/gnome-screens.md#add-with-options),
  Drop and paste (a dialog takes neither, except this one), Suggestions (the popover's
  pattern); [core.md](../design/core.md) (the upload list's `AddOptions`, `TagToAdd`,
  `collection_tree`); the query editor's `suggest_tags`
- Issues taken: none
- Model: medium. The hardest decision left is the tag entry's keyboard handling (Up,
  Down, Tab, Enter, comma, Backspace) between an entry and a popover that does not take
  focus; the design names every key, and gnome-editing reuses the widget.

## Goal

Add With Options opens a dialog that gathers files and folders by its choosers, a drop
and a paste, takes tags (new ones included) and regular collections, and adds with them.

## Acceptance checks

- [ ] The add menu has Add With Options… (Shift+Ctrl+O) after Add Folder…; both open an
  `AdwDialog` 460 px wide (a bottom sheet in a narrow window, as `AdwDialog` does by
  itself), absent for a role that cannot add. Keyboard Shortcuts lists Shift+Ctrl+O.
- [ ] Header: "Cancel" (Escape) closes without asking; title "Add With Options";
  suggested "Add" (Ctrl+Enter), insensitive until something is gathered. Add calls
  `UploadQueue::add` once with every gathered path and the chosen tags and
  collections, and closes the dialog.
- [ ] What to add: "No Files Chosen" / "Choose them, or drop or paste them here" until
  something is gathered, then up to three thumbnails (left out in the sheet), "12
  files" and their size. "Files…" and "Folder…" open the same choosers as the add
  menu; a drop onto the dialog and Ctrl+V outside its text fields add to what is
  gathered. Focus starts on "Files…".
- [ ] A click on that row pushes "Files to Add" inside the dialog (`AdwNavigationView`):
  a row per file or folder gathered, its name, its size or "Folder, 31 files", and a
  flat `window-close-symbolic` "Remove" that takes it out (the counts follow).
- [ ] Tags: the tag entry, a reusable widget (`tag_entry.rs`). Chips in an
  `AdwWrapBox` then a text entry, placeholder "Add tags" while there is no chip.
  Typing asks `QueryEditor::suggest_tags` (eight at most), shown in a popover hung from
  the field at its start edge and width, not taking focus, rows as in search's
  Suggestions (tags only); a last row "New tag “gestur”" for a name no suggestion
  equals. Up and Down move through the rows; Enter or a comma makes a chip of the row
  chosen, or of the text typed; Tab completes like Enter while the popover is open.
  A new tag's chip carries a plus. A chip's `window-close-symbolic` "Remove" removes
  it; Backspace in an empty entry removes the last chip. A name already chipped makes
  no second chip. The entry takes 128 characters.
- [ ] Tags reach the add as `TagToAdd::Existing { id }` for a suggestion and
  `TagToAdd::New { name }` for a new name; cancelling makes nothing.
- [ ] Collections: chips of the chosen regular collections, each with its path, and a
  plus opening a popover: a "Search collections" field narrowing by name over
  `UploadQueue::collection_tree()`, loaded as the popover opens (an `AdwSpinner` after
  a second; "Couldn't load the collections" with "Try Again" on failure); a click
  ticks or unticks. Opened while a regular collection is shown, it starts chosen and
  can be taken out.
- [ ] Under them, dimmed: "New items arrive in the Inbox".
- [ ] Unit tests in GTK-free code: the gathered row's text for none, files and folders;
  the size and folder lines; the tag entry's model (chips from suggestions and typed
  names, duplicates, the new-tag offer, Backspace, removal) and the `TagToAdd` list it
  gives; the collections filter by name.
- [ ] The core's folder measure: a `hoard-core` function that counts a list of paths'
  files and bytes by the walk the upload list uses (same rule for dot names and
  symlinked folders), exported to bindings, with a test beside `walk.rs`'s.
- [ ] Strings in the catalog; generated files regenerated.
- [ ] Owner's eyes: the dialog, its sheet, the second page, the chips, the suggestions'
  keys, the collections popover, drop and paste onto it, and items arriving tagged and
  filed.

## Out of scope

- Adding several files as one item: M3.
- The tag entry's behaviour in the details pane (saving each change, Backspace moving
  to a chip, Left and Right through chips, Ctrl+T): `gnome-details-tags`, which reuses
  the widget.
- A thumbnail made by Hoard: the dialog shows what GIO's `thumbnail::path` already has,
  else the kind icon.

## Plan

1. **The core's folder measure** (`crates/hoard-core/src/upload_queue/`). A
   `#[uniffi::export] pub fn measure_paths(paths: Vec<String>) -> Vec<Measured>` (a
   free function, or a method on `UploadQueue` if a free export does not fit the
   crate's pattern), where `Measured { path: String, files: u64, bytes: u64, folder:
   bool }` is a `uniffi::Record` in `records.rs`: one per path given, counted by
   `walk::walk` on that path alone, so the rule for dot names and symlinked folders is
   the upload list's own. It blocks: the app calls it on `gio::spawn_blocking`. A test
   beside `walk.rs`'s tests (a folder with a hidden file and a subfolder, a file, a
   missing path counting 1 file of 0 bytes as the walk does). Document it in
   `docs/design/core.md` where the upload list's calls are listed.
2. **The choosers return what was chosen** (`adding.rs`). Split `add_files` and
   `add_folders` so the choosing is `pub async fn choose_files(&self, parent:
   &impl IsA<gtk::Widget>) -> Vec<gio::File>` and `choose_folders` (same filters,
   titles and last folder), used both by the add menu (which then adds) and by the
   dialog (which gathers). `Adding` gets `pub fn add_with(&self, paths, tags:
   Vec<TagToAdd>, collections: Vec<i64>)`, the same `add_paths` with given options and
   the time zone. The action `add-with-options` (Shift+Ctrl+O, beside Ctrl+O in
   `application.rs`) opens the dialog, guarded by `open()`; the menu item follows Add
   Folder….
3. **The tag entry, reusable: `crates/hoard-gnome/src/tag_entry.rs`.**
   - A GTK-free model, `pub struct TagChips`, tested in the file: `chips()`; `pub fn
     choose(&mut self, s: &Suggestion)` (an existing tag, by id; no duplicate by id);
     `pub fn enter_text(&mut self, text: &str, suggestions: &[Suggestion], may_make:
     bool) -> bool` (Enter or comma with no row chosen: a suggestion whose tag name
     equals the text, compared case-insensitively after trimming, becomes that tag;
     otherwise a new tag when `may_make`, else nothing; empty or only spaces nothing;
     a name already chipped nothing); `remove(index)`, `remove_last()`; `pub fn
     to_add(&self) -> Vec<TagToAdd>`; and `pub fn offers_new(text, suggestions,
     may_make) -> bool` for the last row.
   - The widget, `pub struct TagEntry`: a custom box (`hoard-tag-entry` CSS class,
     styled like an entry in `style.css`) holding an `AdwWrapBox` of chips and a
     `gtk::Text` (max length 128, placeholder "Add tags" while there is no chip).
     Built with `TagEntry::new(editor: Arc<QueryEditor>, may_make: bool)`, it asks
     `suggest_tags(text, 8)` as the text changes (dropping an answer for an older text),
     and shows a `gtk::Popover` with `autohide` off, no arrow, parented to the field and
     sized to its width (`set_pointing_to` its start edge, width from the field's
     allocation), rows of a `gtk::ListBox`: `tag-symbolic`, the shown name with the
     `bold` run in bold (Pango markup, escaped), dimmed "in anatomy" for a parent or
     "also called sketchbook" for an alias match (the search design's copy), the item
     count at the end; then, when `offers_new`, the row "New tag “gestur”". A
     `gtk::EventControllerKey` on the text, in the capture phase: Up and Down move the
     selected row; Enter, comma, and Tab while the popover is open commit (the row
     chosen, else the text); Backspace with an empty text removes the last chip;
     Escape closes the popover. A chip: a `hoard-chip` pill (the details' chip class)
     with `tag-symbolic`, the name, a plus glyph (`list-add-symbolic`) for a new tag,
     and a small flat `window-close-symbolic` "Remove". `pub fn to_add(&self) ->
     Vec<TagToAdd>` and a `connect_changed` callback for the dialog.
   - Keep anything only the details pane needs out (no saving, no chip focus moves):
     `gnome-details-tags` adds those.
4. **The dialog: `crates/hoard-gnome/src/add_dialog.rs`.** An `adw::Dialog`
   (`content_width` 460, title "Add With Options") holding an `adw::NavigationView` of
   two `adw::NavigationPage`s, each an `adw::ToolbarView` with its header.
   - First page header: "Cancel" at the start (`dialog.close()`; Escape closes an
     `AdwDialog` by itself), a suggested "Add" at the end, insensitive until something
     is gathered; Ctrl+Enter activates Add (a `ShortcutController` on the dialog).
   - "What to add": an `adw::PreferencesGroup` with one activatable `adw::ActionRow`:
     "No Files Chosen" / "Choose them, or drop or paste them here", then the title "12
     files" (plural) and subtitle the total size (`glib::format_size`), with up to
     three 32 px thumbnails as a prefix (GIO's `thumbnail::path` read on
     `gio::spawn_blocking` for the first three files; none when absent; the prefix
     hidden while the dialog is a sheet: `adw::Dialog`'s `current-breakpoint` or the
     width under 450). Its suffix: flat "Files…" and "Folder…" buttons; focus starts on
     "Files…" (`dialog.set_focus`).
   - Activating the row pushes "Files to Add": an `adw::PreferencesGroup` with a row per
     gathered path (its name; subtitle its size, or "Folder, 31 files" for a folder),
     each with a flat `window-close-symbolic` "Remove"; removing the last pops back.
   - Gathered paths are measured with `measure_paths` off the main thread as they
     arrive; the counts show "…" until measured (the row reads "Counting…" for its
     subtitle until then). Adding a path already gathered does nothing.
   - A `gtk::DropTarget` for `gdk::FileList` on the dialog's child, and a bubble-phase
     Ctrl+V shortcut on the dialog that reads files from the clipboard (pictures are
     not gathered: a copied picture has no path; it does nothing here), both adding to
     what is gathered.
   - "Tags": a `PreferencesGroup` titled "Tags" holding the `TagEntry`, `may_make` from
     `abilities.make_collection` (`create_tags_and_collections`).
   - "Collections": a group titled "Collections" with chips (`hoard-chip`, the path as
     "Reference › Anatomy" and a Remove button) in an `AdwWrapBox`, ending in a flat
     `list-add-symbolic` button, tooltip "Choose Collections", opening a popover: a
     `gtk::SearchEntry` "Search collections" and a list of `gtk::CheckButton` rows
     (indented by depth, the name, its path dimmed) from
     `UploadQueue::collection_tree()`, loaded each time the popover opens: an
     `adw::Spinner` after a second, or "Couldn't load the collections" and "Try Again"
     on failure; the entry filters by name, case-insensitively, keeping a match's
     ancestors visible. Opened while a regular collection is shown, its chip is there
     at the start (its id from the window's joined collections; its label from the
     shown grid's path and name).
   - Under the groups, a dimmed label: "New items arrive in the Inbox".
   - Add calls `Adding::add_with(paths, tags.to_add(), collections)` and closes.
5. **The window** passes what the dialog needs (the core's `QueryEditor` with
   `TextUnits::Chars`, the upload list, the shell's abilities, the shown regular
   collection's id, name and path) through `Adding`, which presents the dialog over
   the window.
6. **Strings** for every label above (plurals with `label` where a heading); `cargo
   xtask strings`. Keyboard Shortcuts: Shift+Ctrl+O.
7. **Docs.** gnome-screens.md's Add With Options: the decision on new tags, and how the
   gathered row counts a folder (by the walk, off the main thread); "Left to the
   slices" item on `AdwNavigationView` inside `AdwDialog`: what was built (the owner's
   look confirms it). gnome.md "Adding media": an as-built paragraph. core.md: the
   measure call.
8. **Local checks**, one at a time with a time limit: `cargo test -p hoard-core
   walk` (or the measure test's name), `cargo test -p hoard-gnome tag_entry`, `cargo
   test -p hoard-gnome add_dialog`, `cargo clippy -p hoard-core -p hoard-gnome
   --all-targets`, `cargo fmt --all`, `cargo xtask strings`. If the uniffi export
   changes generated bindings that are checked in (Kotlin), regenerate them with the
   xtask that does (look in `xtask/src/android.rs`), only for the Android bindings.

## Decisions made here

- For a role that may not make tags, the tag entry offers no "New tag" row, and a typed
  name that matches no tag makes no chip (owner, 2026-12-16; to write into
  gnome-screens.md, Add With Options, with the plan).

## State

Approved by the owner, 2026-12-17. Built by the implementer, 2026-12-17: every step of the plan, with the tests and lints of step 8 passing; waits for the orchestrator's review and the owner's eyes.

Detour (2026-12-17, owner's request): the flaky test
`originals::tests::a_cancelled_fetch_leaves_no_file_and_closes_the_stream` (#266) failed
CI twice; fixed on this branch before this slice starts (the disk thread of a cancelled
fetch removes its temporary file after its queued jobs; the test polls for that within
its limit). Carry into this slice's close-out commit.

Built in 19bb5a3 and 80bd345. Finish-slice: scope matches the plan; the independent
review (Opus) ran once and its findings below are being fixed (not reviewed again).
Dropped: a folder and a file inside it both gathered add that file twice (the person
chose both; rare); a chip name pasted with commas in it; the popover's width on a
resize while open.

## Next step

The implementer fixes these, in this slice's files, and returns a report.

1. **Nothing keeps the dialog alive.** `add_dialog::present` drops the only `Rc<Dialog>`;
   every handler holds a weak one, so Files…, Folder…, Add, the drop, the paste, Remove,
   the collections and the whole `TagEntry` stop working once the first future ends.
   Give the dialog one strong owner that lives until the `AdwDialog`'s `closed` signal
   and is released there (e.g. an `Rc<Dialog>` moved into the `closed` handler, taken
   out of an `Option` cell when it runs), with no cycle; futures it starts hold it weakly.
2. **Cancel's handler captures the `adw::Dialog` strongly**, a cycle that leaks every
   dialog: capture it weakly. Check every other closure in `add_dialog.rs` and
   `tag_entry.rs` for a strong capture of a widget that owns it.
3. **Late suggestions** open the popover only while the text has the focus; losing the
   focus closes it.
4. **Stale rows.** A change of the text clears the shown rows, the suggestions and the
   selection at once (before the new answer); Escape and losing the focus clear the
   selection; Enter or comma commits a selected row only while the popover is shown.
   With no fresh answer for the text, `enter_text` treats it as unknown to the list
   (so a name may still become a new tag; the core resolves an existing name).
5. **Aliases.** `enter_text` and `offers_new` also match a suggestion whose `shown` is
   an alias (`SuggestionKind::Tag { alias: true }`) equal to the text: it is that tag, and
   no "New tag" row is offered for it. Tests for both.
6. **Tab stuck.** Tab commits only when a row is selected or the text makes a chip;
   otherwise it closes the popover and lets the focus move (`Proceed`).
7. **Thumbnails in a short sheet.** Hide them whenever the dialog is presented as a
   bottom sheet, not only under 450 px wide: also under 360 px high (a second
   breakpoint condition, `max-height: 360px`, or `adw::Dialog`'s presentation mode if
   the binding exposes it).
8. **Role while open.** `Adding::add_with` checks `can_add` as the other adds do; the
   tag entry's `may_make` follows the shell's abilities while the dialog is open (a
   setter the window calls from `shell_changed` through `Adding`), not only at opening.
9. **The starting chip while the grid loads.** When the shown regular collection's name
   is not read yet, the chip still starts with its id (labelled by the sidebar's row
   name, or by the collection tree's entry once loaded); never an empty start where a
   plain add would join.
10. **Strings.** Use `search_tag_parent` and `search_tag_alias` (extend their notes) in
    place of the duplicate `tag_in_parent` and `tag_also_called`, removed. Escape the
    template text too when building markup (format the plain string, then escape the
    pieces, or build the bold run with Pango attributes). Notes: `try_again` and
    `place_tags` name their new uses; `files_gathered` counts files.
11. **The second page** keeps a row per path across measure answers (update its
    subtitle in place), so focus on a Remove button survives; thumbnails are re-read
    only when the first three paths change.
12. **Tests:** the commit rule that the text stays unless it makes a chip; alias
    matches; a symlinked folder in the measure test (not followed) — skip on a system
    where a symlink cannot be made; `shown_collection`.
