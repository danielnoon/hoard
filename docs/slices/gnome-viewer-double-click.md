# Slice: gnome-viewer-double-click

- Track: gnome-viewer-wheel, milestone M2
- Design areas: [gnome-screens.md](../design/gnome-screens.md) (The viewer › Pointer
  and keys, and its paragraphs on zoom; Keyboard Shortcuts),
  [interaction.md](../design/interaction.md#viewing) (Viewing, GNOME's table),
  [strings.md](../design/strings.md),
  [decision 0067](../decisions/0067-a-double-click-in-the-viewer-is-fullscreen.md)
- Issues taken: none (the owner's request of 2026-12-15, made while trying #251)
- Model: medium. Every part is a small change beside an established pattern: the video's
  double-click, the viewer's key handler, the shortcuts list. No new state.

## Goal

In the GNOME viewer, a double-click on the media goes fullscreen on a picture, a video
and a sound alike, in place of the picture's fit and 100 % toggle, and Ctrl+1 shows a
picture at 100 % about the pointer.

## Acceptance checks

- [ ] `cargo test -p hoard-gnome zoom` passes. `Zoom::toggle_fit_full` is gone, and the
  tests that went through it now check `set_full_size` and `fit` directly, so that no
  behaviour they covered loses its test: a small picture's full size, full size below
  fit for a picture that fills the room at more than its own pixels, and fit again
  from any level.
- [ ] `cargo clippy -p hoard-gnome --all-targets` has no warnings (no dead code left by
  the removed toggle); `cargo xtask strings` leaves the generated files unchanged after
  the commit.
- [ ] By reading the code: a double-click (`presses == 2`) on the media stack toggles
  fullscreen whatever it shows; on a video each press still plays or pauses; the
  picture has no click gesture of its own left; Ctrl+1 (and Ctrl with keypad 1) shows
  the picture at 100 % only while the zoom buttons are shown (`zoom_buttons()`), as
  Ctrl+0 does; Keyboard Shortcuts' Viewer section lists Ctrl+1 after Best Fit.
- [ ] The design files and decision 0067 describe what was built (written ahead in the
  `Plan slice` commit; the implementer corrects any line the code does not match).

## Out of scope

- A double-tap on a touch screen: GTK sends it as the same two presses, so it follows;
  nothing else is done for touch.
- Any change to what a single click does.
- Android: unchanged.

## Plan

1. **`viewer/zoom.rs`**: remove `toggle_fit_full`. Keep `set_full_size` and `fit`.
   Rewrite the tests that called `toggle_fit_full`
   (`a_double_click_on_a_small_picture_goes_down_to_full_size_and_back_to_fit`,
   `a_double_click_switches_between_fit_and_full_size`,
   `a_double_click_from_a_level_that_is_neither_fit_nor_full_fits`) to call
   `set_full_size` and `fit`, renamed for what they now show; keep their assertions.
   Update comments that speak of a double-click.
2. **`viewer/picture.rs`**: remove the double-click `GestureClick` and its comment;
   update the module doc. Add `pub fn full_size(&self)`, beside `fit`, that calls
   `self.with_zoom(|zoom, pointer| zoom.set_full_size(pointer))` (the pointer's last
   position over the picture, or its centre).
3. **`viewer/mod.rs`**:
   - `media_pressed`: on a video each press plays or pauses as now; then, whatever is
     shown, `presses == 2` calls `toggle_fullscreen`. Update its doc comment and the
     comment above `play_click` ("A click on a video plays or pauses it; a
     double-click on any item is fullscreen").
   - `key`: `gdk::Key::_1 | gdk::Key::KP_1 if ctrl && !alt` calls
     `self.picture.full_size()` when `self.zoom_buttons()`, beside the Ctrl+0 arm.
4. **`dialogs.rs`**: in the Viewer section, after Best Fit, `(strings::shortcut_full_size(),
   "<Control>1")`.
5. **Strings** (`strings/catalog.toml` beside `shortcut_best_fit`, then `cargo xtask
   strings`, committed together): `shortcut_full_size`, text "Full size",
   `label = true`, note "GNOME Keyboard Shortcuts dialog, what Ctrl+1 does in the
   viewer: show a picture at 100 %, its pixels one for one".
6. **Design files**: already written in the `Plan slice` commit. Correct any line the
   code does not match.

## Decisions made here

The owner's, 2026-12-15, while trying #251:

- A double-click on the media is fullscreen on every item, replacing the picture's fit
  and 100 % toggle ([decision 0067](../decisions/0067-a-double-click-in-the-viewer-is-fullscreen.md),
  [gnome-screens.md](../design/gnome-screens.md#pointer-and-keys),
  [interaction.md](../design/interaction.md#viewing)).
- Ctrl+1 shows a picture at 100 % (ibid.).
- It is a second slice of this track and pull request, medium (ROADMAP.md).

## State

Approved by the owner, 2026-12-15. Built: plan steps 1 to 5; zoom tests, clippy and
`cargo xtask strings` run locally.

## Next step

The orchestrator checks and reviews the diff.
