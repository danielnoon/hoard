# Slice: gnome-grid-points

- Track: backlog-gnome, milestone M3
- Design areas: [gnome-screens.md](../design/gnome-screens.md) (View options, Search in a
  narrow window, An item's state: In a grid)
- Issues taken: #222, #310, #328, #329
- Model: medium; the hardest decision left is when the entry can take the focus as the
  search bar opens (step 2), which is seen under headless Weston

## Goal

The GNOME grid keeps its place through tile sizes and shows what is on its way out on
every page, the search entry keeps the cursor as the window narrows, and a name in a toast
reads as it is written.

## Acceptance checks

- [ ] #222: from tile 49, larger, larger, smaller, smaller ends with tile 49 in the first
  row shown, and any run of sizes ending at the first one ends at the first place. Once the
  person scrolls, the next step keeps the tile then at the top. A test of the rule; the
  issue's own steps seen under headless Weston.
- [ ] #310: with the cursor in the entry at 640 px, narrowing to 400 px leaves the focus in
  the entry, its text and cursor position kept, and typing goes on there, with the
  suggestions open and closed; widening again keeps it too. Seen under headless Weston.
- [ ] #328: no toast that names something parses markup:
  `grep -rn 'Toast::new(' crates/hoard-gnome/src` shows only toasts of fixed or counted
  text, and those followed by `set_use_markup(false)`. An edit's failure toast with a tag
  named `A & <b>B</b>` shows it as written (seen, or a test of the toast's property).
- [ ] #329: a page made while a move to the Trash or a mark as triaged is on its way, by
  going away and back or by beginning a search, shows the item's tile dimmed and taking no
  click, key or menu, until the answer's reload takes it away; when the change fails the
  tile is as it was. Tests of the record.

## Out of scope

- Selecting, and dimming a whole selection: `gnome-selection`, M3.
- The share dialog's toast, which #328 names: it is right already.
- Keeping the place through a change of the window's width.

## Plan

1. **Drift (#222).** `grid/view.rs`: the page keeps, once a change of size has scrolled to
   its tile (the end of `try_scroll`), that tile's position with the adjustment's value
   there. `set_size` starts from that position while the value is still the same, else from
   `first_shown()`. A pure function in `grid/layout.rs` decides it and is tested. A new
   order, and a restore of a kept place, forget it.
2. **Focus (#310).** `window.rs`, `focus_entry`: when the entry cannot take the focus yet,
   it takes it once it is mapped (a `map` handler that disconnects itself), in place of
   the one idle; asked for again meanwhile there is still one handler, and closing the
   search drops it. Find by watching what gives the focus to the search button
   as the entry is moved, and say it in the code's comment.
3. **Toasts (#328).** `viewer/editing.rs`: `set_use_markup(false)` on both toasts, as
   `share_dialog.rs` has it.
4. **Dimming (#329).** `window.rs`'s `Content` keeps the commands on their way in a
   `Leaving` of its own beside `ItemStates`: `Begun` adds one, `Done` and `Failed` take it
   out (a method on `Leaving` with a test). A `GridPage` is made with a copy of it in its
   `Dimming`. The grid of a search just begun (`waiting`) hears each stage too, as the shown
   grid does.
5. **Design files:** gnome-screens.md, View options (the words on drifting by a row), Search
   in a narrow window, An item's state (In a grid).

## Decisions made here

None: each issue says what is right.

## State

Approved by the owner, 2026-12-29. Built, and every check seen or tested.

Step 2 is not the `map` handler. The focus was lost because the narrowest breakpoint's
setter took the entry out of the header before `Content::set_width` ran; the app now
sets the header's title itself, in `arrange`. The entry then takes the focus at once, so
`focus_entry` is unchanged. Seen under headless Weston (scratch hooks, not committed).

Finishing (`finish-slice`), on e729af11:

- Step 1, the orchestrator's own: hoard-gnome 641 passed; the toasts' grep holds; the diff
  read against each check. The Weston observations are the implementer's.
- Step 3: every changed file is the plan's; the departure in step 2 is accepted.
- Step 4: gnome-screens.md's three places match the code.
- Step 5: the review of e729af11 has run. It found the departure in step 2 sound. Two
  defects and three missing tests were for the implementer; a page made between an answer and
  its reload is #422, being past the plan's rule.
- For "Not verified": no real keyboard or pointer was used (#310's typing was text put in
  by the program); a dimmed tile's refusal of clicks, keys and menu on a page made
  meanwhile, a mark as triaged there and a change that fails were not tried in the app.
- The findings are fixed in 9e4fc945 and fe061697, read by the orchestrator; hoard-gnome
  644 passed by the implementer's run. For "Not verified": the fixes were not reviewed
  again; letting go of the held tile on a search change has no test; the early answer was
  not reproduced in the app; no test of markup being off on the two toasts, which need a
  display (seen under Weston).

## Next step

CI on the pushed head, then the close-out. The next slice's implementer was started while
it ran.
