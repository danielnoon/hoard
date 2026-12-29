# Slice: design-gnome-search-building

- Track: design-gnome-organising, milestone M3
- Design areas: [interaction.md](../design/interaction.md#search),
  [gnome-screens.md](../design/gnome-screens.md#search),
  [search-and-viewing.md](../design/search-and-viewing.md#at-the-cursor),
  [mockups](../design/mockups/README.md), [server.md](../design/server.md#search),
  [core.md](../design/core.md), [README.md](../design/README.md)
- Issues taken: #101 (suggested values: designed here), #84 (searching inside a smart
  collection, and `in:` naming one: decided, 0157)
- Model: extra large, a design slice: no implementer. The review is on the
  extra-large model.

## Goal

The design files say, with mockups the owner has approved, how the GNOME app suggests
a key's values, saves a search as a smart collection, changes a saved search, and
searches the Trash, and the roadmap holds the slices that build it. The chips builder
is not scheduled (decision 0154).

## Acceptance checks

- [ ] `interaction.md`, "Search", has the shared rules: values are suggested for the
  keys with a known set; a search is saved as a smart collection, with what is saved;
  a saved search is changed with live results; the Trash is searched as a place; a
  search inside a smart collection and `in:` stay as built; and "Every area of v1"
  agrees (done by the pivot's commit for the chips).
- [ ] `search-and-viewing.md`, "At the cursor", says which keys have suggested values,
  from where, how they match and rank, and what a completion writes; "the Trash is
  not searched" is gone from it.
- [ ] `gnome-screens.md` has: suggested values in the suggestions popover (headings,
  rows, second parts); Save as Collection… in the line above the results and its
  dialog, with every state and its copy; Edit Search… in a smart collection's menu and
  the editing state of the line above the results, with Save, Cancel, leaving and
  failures; the Trash's search (entry, no scope switch, the line above the results,
  its actions and empty state); every width from 360 sp; and the Trash's section, the
  collection's menu and the keyboard table agree.
- [ ] Mockups exist as `docs/design/mockups/gnome/search-values.html`,
  `search-save.html` and `search-trash.html` with their `.png`, every part the text
  cites has a callout, and `index.html` is regenerated.
- [ ] `server.md` names what is asked, marked designed and not built (the Trash as a
  search's scope; suggestions of users and of collection paths if the built
  operations do not answer them); `core.md` names the state and commands as
  signatures (suggested values in `QueryEditor::suggest`; saving and changing a
  smart collection; a search in the Trash).
- [ ] The open question on searching the Trash is gone from `docs/design/README.md`.
- [ ] Decisions 0154 to 0158 are indexed, and each later answer is a record after them.
- [ ] `gnome-screens.md`, "Not confirmed", lists what this leans on unseen.
- [ ] `docs/ROADMAP.md` holds the build slices, and the owner has approved the design
  (date in `docs/design/README.md`).
- [ ] `docs/design/mockups/options/` is absent at close.

## Out of scope

- The chips builder: issue #400 (decision 0154).
- `in:` naming a smart collection, and a scope for one on the server (decision 0157).
- Relative dates and other new words in the query language.
- Stored queries following a rename (issue #212).
- Android and Windows: M4's design slices, from the shared rules.
- Any code.

## Plan

1. Questions to the owner. (Done 2026-12-28: five answers, 0154 to 0158.)
2. The pivot's documents. (Done: commit "Pivot: the chips builder is not scheduled".)
3. Write the shared rules, `search-and-viewing.md`, the screens, the server's and the
   core's asks; remove the open question.
4. Put to the owner each choice the writing turns up.
5. Draw the three mockups.
6. Cut the build slices into the roadmap.
7. Update the review page (merged index, as `mockups-gallery-shared.md` in the shared
   notes says), get the design approved, record it.
8. `finish-slice`, review on the extra-large model.

## Decisions made here

1. The chips builder is not scheduled, for every app (0154, a pivot; issue #400).
2. A search is saved from the row above its results; the app then shows the new
   collection (0155).
3. The Trash is searched as a place, with no switch and no new query word (0156).
4. `in:` names regular collections only; searching inside a smart collection stays as
   built (0157; settles #84).
5. A saved search is changed in the search entry, with live results (0158).

The pivot's sweep (2026-12-28): no code implements chips; open pull requests 389 to
392 and their branches do not mention them: keep all. Issues: #400 filed; #84 and
#101 are this slice's. Open questions: the Trash's is this slice's to remove.

## State

Approved by the owner, 2026-12-28.

Steps 1 to 4 and 6 are done: `interaction.md` ("Search", "Search (M3)"),
`search-and-viewing.md` ("Values that are suggested"), `gnome-screens.md` ("Suggested
values", "Saving a search", "Changing a saved search", "Searching the Trash", the
Trash's grid, a collection's menu, "Not confirmed"), `server.md` ("The Trash's
search, and what M3's search asks"), `core.md` ("Search (M3)"), the README's open
question removed, the roadmap's tracks `search-saving` and `gnome-search-saving`.
Step 4 turned up no further choice of the owner's.

Step 5 is done: `search-values`, `search-save` and `search-trash`, drawn by a
subagent and checked; the review page is updated.

The owner approved the design on 2026-12-28 (written into `docs/design/README.md`).
The review has not run yet.

The review ran on 2026-12-28 (extra-large model, one pass). Findings, all open:
1 core.md's saving and editing stand on a `SearchState` and a shell history the core
has not (the search is the grid's, history the app's); 2 Delete Permanently over a
Trash search is refused by `POST /api/trash/delete`'s rule, and its progress has no
row; 3 a completed value with `,`, `..` or quotes in a list writes a wrong query,
`to_save` too; 4 data-model.md still offers "Regular Collection" on saving (owner's
choice); 5 emptying the entry while editing answered two ways; 6 core.md names
`users_changed`, fields the shell holds, a user field type, `SuggestionKind` as
built, none of which exist, and auth.md lacks the users' names; 7 the kept order of
a place against a saved order, and seedless random named only in server.md (owner's
choice); 8 pivot leftovers: overview.md:53, core.md:99, decisions 0024 and 0052 not
marked; 9 copy and placement contradictions in gnome-screens.md; 10 stale lines in
search-and-viewing.md and interaction.md; 11 Save Search's states; 12 an edit's open
sequences; 13 narrow widths; 14 ranking: exact match first, `in:` after a slash.

## Next step

`finish-slice`: the review on the extra-large model with the diff from the pivot's
commit's parent and this file; sort its findings; close.
