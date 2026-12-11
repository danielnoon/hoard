# Slice: gnome-share-dialog-fit

- Track: gnome-background-and-sharing, milestone M2
- Design areas: [gnome-screens.md](../design/gnome-screens.md#share-with-other-devices)
  (Share With Other Devices)
- Model: medium. The one thing to find with the real widget is how `AdwDialog` takes
  its height from its content when the content changes between off and on; the rest
  is constants and cairo.

## Goal

The owner's review of pull request #169 (2026-12-10): Share With Other Devices fits its
content without a scrollbar while the window is tall enough, its QR code is larger, and
in a dark style the card is dark with the code on a white rounded square of its own.

## Acceptance checks

- [ ] `cargo xtask check` passes.
- [ ] Under the headless Weston, light style: the dialog off and on (sharing remembered
  on) shows all its content with no scrollbar, 520 px wide; the drawn QR code, quiet
  zone included, is at least 240 px across (measured on the screenshot).
- [ ] The same in the dark style (`ADW_DEBUG_COLOR_SCHEME=prefer-dark` or the
  portal-less equivalent the implementer finds): the card is the dark style's card
  colour, its text and buttons follow the dark style, and the only white is a rounded
  square under the code (the code and its 4-module quiet zone).
- [ ] With the window too short for the content (settings height 500), the dialog
  scrolls instead of being cut off.
- [ ] The dialog changes height when it turns on and off: shown under Broadway by
  keyboard (Space on the focused switch), or else by reasoning in the report.
- [ ] A unit test for the square's size from a module count and the space given (whole
  pixels per module, the quiet zone inside the square).
- [ ] Screenshots replaced in the shared notes folder's `pr-screenshots/`: share-off,
  share-on, share-on-dark, share-narrow; and the PR's description updated by the
  orchestrator.

## Out of scope

- The mockup `docs/design/mockups/gnome/share.png`: a mockup's pixels are not a
  specification ([gnome-screens.md](../design/gnome-screens.md), Reading this file).
- An inverted code: the owner chose the white square.

## Plan

1. **`share_dialog.rs`**: `WIDTH` 520. Remove `HEIGHT_OFF`, `HEIGHT_ON` and the
   `set_content_height` per state; the dialog's height follows its content: try
   `content-height` -1 (the content's natural height) with the scrolled window's
   `propagate-natural-height`, and confirm under Weston that the off and on states
   each get their own height; if libadwaita keeps the first height, re-measure on each
   state change (`queue_resize` on the dialog, or set `content-height` from the
   content's measured natural height). `follows-content-size` stays off (with it the
   width is the content's, and a `width_request` of 520 would break the bottom sheet).
   Remove `.share-card`'s `background: white; color: black`: the card is a plain
   `card`, following the style.
2. **`qr.rs`**: `SIZE` 260. The drawing area draws a white rounded square (radius
   about 12 px, or the card's own radius) holding the modules and a quiet zone of 4
   modules, in whole pixels per module, centred; nothing is drawn outside the square,
   so the card shows around it. Move the sizing into a pure function
   `square(modules: usize, space: i32) -> (module_px: f64, side: f64)` and test it.
3. **`gnome-screens.md`**, Share With Other Devices: "440 sp wide" becomes "520 wide,
   as tall as its content, scrolling only in a window too short for it"; "the code as
   a QR code on a white card, 190 sp across" becomes "the code as a QR code on a white
   rounded square about 260 across, in a card that follows the light or dark style"
   (owner, 2026-12-10, reviewing #169). Leave "Findings this rests on" as it is.

Screenshots under the headless Weston as before (`/tmp/claude-1000/s/463959277789/scratchpad/wl/`:
`session.sh` starts it with the pixman renderer; `app.sh`, `act.sh`, `shot.sh`; the
settings file `wl/config/hoard/settings.ini`; quit with `act.sh quit` before each
restart). Start `session.sh` in the background first; it was stopped.

## Decisions made here

- The dialog is 520 wide and as tall as its content; the code is about 260 across on a
  white rounded square, in a card that follows the light or dark style (owner,
  2026-12-10, reviewing #169): gnome-screens.md, with the implementation.
- The change lands in #169 as this slice, not as a pivot (owner, 2026-12-10).

## State

Built, 2026-12-10. The implementer was stopped by a harness crash after steps 1 and 2;
the orchestrator finished it. Departures from the plan:

- `content-height` -1 alone was not enough: `AdwDialog` measures its content once, when
  it is presented, and keeps that height (libadwaita 1.10, `adw_dialog_root`), which
  was the spinner card's. `draw` now calls `set_content_height(-1)` after each layout,
  which measures again at the dialog's width.
- The card's stack is homogeneous in height, so the card keeps the code's height while
  it holds the spinner or a failure.
- The owner set a new process on 2026-12-10: no local `cargo xtask check`; CI is the
  check. `cargo fmt --check` and `cargo clippy -p hoard-gnome --all-targets -D
  warnings` passed; `qr` tests pass.

Checked under the headless Weston (1100 x 1000, pixman), screenshots in the shared
notes folder's `pr-screenshots/`: on and off in the light style fit with no
scrollbar; the code with its quiet zone is 259 px (37 modules of 7 px); dark style
(`ADW_DEBUG_COLOR_SCHEME=prefer-dark`) shows a dark card and the white rounded square
only; a 500-tall window scrolls the dialog; a 380-wide window gives the bottom sheet.
Not shown: the dialog growing as sharing turns on while it is open (no keyboard input
under Weston; Broadway crashes on a QR redraw; the API's switch is not seen by the
app's model). It follows from `draw` running on every state change.

## Next step

Independent review of the diff, then close.
