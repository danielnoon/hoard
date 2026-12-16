# Slice: gnome-viewer-wheel

- Track: gnome-viewer-wheel, milestone M2
- Design areas: [gnome-screens.md](../design/gnome-screens.md) (The viewer › Pointer
  and keys; Preferences), [gnome.md](../design/gnome.md#settings) (Settings),
  [interaction.md](../design/interaction.md#viewing) (Viewing, GNOME's table),
  [strings.md](../design/strings.md)
- Issues taken: #250
- Model: medium. Every part follows a pattern already in the crate (a key file value
  like `TileSize`, a Preferences row, a scroll controller like the picture's); the
  hardest call left is how the picture's and the media's scroll controllers share an
  event, which the plan settles.

## Goal

In the GNOME viewer, the plain scroll wheel goes to the previous or next item, or zooms
a picture, as a new Scroll Wheel row in Preferences chooses, Previous and Next Item
being the default.

## Acceptance checks

- [ ] `viewer::wheel`'s unit tests pass (`cargo test -p hoard-gnome wheel`) and show:
  one wheel notch (`dy` ±1, wheel unit) is one item, down next and up previous; a
  `dy` of 2 in one event is two items; high-resolution fractions (four of 0.25) add up
  to one item; a touchpad step needs `TOUCHPAD_STEP` of travel, under it nothing; a
  long touchpad scroll steps once per `TOUCHPAD_STEP`, counted from nothing after each
  step; turning back counts from nothing; `end()` (fingers lifted) counts from nothing;
  changing between wheel and touchpad counts from nothing.
- [ ] `wheel_action`'s unit tests cover every row of the table in Plan step 1.
- [ ] `settings`' unit tests show: a new install's `scroll_wheel()` is
  `ScrollWheel::Items`; `set_scroll_wheel(Zoom)` writes `[viewer] scroll-wheel=zoom`
  and a fresh `load` reads it back; a missing or unknown value is `Items`; other keys in
  the file are kept.
- [ ] `cargo clippy -p hoard-gnome --all-targets` has no warnings; `cargo xtask
  strings` leaves the generated files unchanged after the commit.
- [ ] Under headless Weston, driven by the implementer with synthetic scroll events or
  by hand, and written down in **State** with how: in the default mode, a wheel notch
  down over a fitted picture shows the next item and up the previous; over a playing
  video it steps; Ctrl+wheel zooms; a zoomed-in picture pans and does not step; with
  Zoom chosen in Preferences while the viewer is open, the next wheel notch zooms the
  picture at the pointer, a second notch zooms further, and a notch over a video does
  nothing. What could not be driven goes under "Not verified" in the report.
- [ ] The design files named above describe what was built (they were written ahead in
  the `Plan slice` commit; the implementer corrects any line the code does not match).

## Out of scope

- Scrolling over the side buttons, the zoom buttons, the header or the control bar: the
  wheel there keeps doing what it does now (gnome-screens.md says so). Not an issue
  unless the owner asks after trying it.
- Kinetic (momentum) touchpad scrolling stepping on after the fingers lift: the
  controller is made without `KINETIC`, so there is none.
- Tuning `TOUCHPAD_STEP` on the owner's touchpad: the owner tries the build; a change
  is a one-line follow-up.
- The Preferences mockup is not redrawn; gnome-screens.md says it predates the group.
- The Android viewer: unchanged.

## Plan

1. **`crates/hoard-gnome/src/viewer/wheel.rs`** (new, no GTK, `mod wheel;` in
   `viewer/mod.rs`, `pub(crate)` what `settings.rs` needs), test-first:
   - `pub enum ScrollWheel { Items, Zoom }`, `Default` = `Items`, with
     `name(self) -> &'static str` (`"items"`, `"zoom"`) and
     `from_name(&str) -> Option<ScrollWheel>`, as `grid::layout::TileSize` does.
   - `pub const TOUCHPAD_STEP: f64 = 100.0;` — the smooth-scroll distance, in the
     scroll's surface units, that steps one item; a doc comment says it is a starting
     value for the owner to tune.
   - `pub struct Stepper` (Default): `pub fn scroll(&mut self, dy: f64, wheel: bool) ->
     i32` returns the signed number of items to move (positive is next). It adds `dy`
     to what it has counted, counting from nothing first when the sign of `dy` differs
     from the count's or `wheel` differs from the last call's; the threshold is 1.0 for
     a wheel and `TOUCHPAD_STEP` otherwise; it returns `trunc(count / threshold)` and,
     when that is not 0, counts from nothing again. `pub fn end(&mut self)` counts from
     nothing. `dy` of 0 returns 0 and changes nothing.
   - `pub enum WheelAction { Zoom, Pan, Pass }` and `pub fn wheel_action(mode:
     ScrollWheel, ctrl: bool, wheel: bool, fits: bool) -> WheelAction`, for a picture
     that has its file decoded (a zoom):

     | ctrl | mode | wheel unit | fits | Action |
     |---|---|---|---|---|
     | yes | any | any | any | `Zoom` |
     | no | Zoom | wheel | any | `Zoom` |
     | no | any | any | no | `Pan` |
     | no | any | any | yes | `Pass` |

2. **`viewer/picture.rs`**: the picture holds `scroll_wheel: RefCell<Rc<Cell<ScrollWheel>>>`
   (default its own cell), set by `pub fn set_scroll_wheel(&self, mode:
   Rc<Cell<ScrollWheel>>)`. Its scroll handler keeps its first `return Proceed` when
   there is no zoom, then asks `wheel_action(mode, ctrl, unit == Wheel, zoom.fits())`:
   `Zoom` runs today's Ctrl branch (`scroll_factor(dy, wheel)` at the event's position);
   `Pan` runs today's pan; `Pass` returns `Proceed`. The comment above the controller
   says what each mode does.
3. **`viewer/mod.rs`** (`ViewerPage`): `new` takes `scroll_wheel:
   Rc<Cell<ScrollWheel>>` (after `repeat`), passes it to `picture.set_scroll_wheel` and
   keeps it with a `RefCell<Stepper>`. In `connect`, a
   `gtk::EventControllerScroll::new(VERTICAL)` on `self.stack` (bubble phase, so the
   picture's controller, deeper, runs first and only a `Pass` reaches it):
   - `connect_scroll`: if the mode is `Items` and neither Ctrl, Shift nor Alt is held,
     `n = stepper.scroll(dy, unit == Wheel)`; `n > 0` calls `self.viewer.next()` n
     times, `n < 0` `self.viewer.previous()` |n| times; call `self.activity()`; return
     `Stop`. Otherwise, or when `dy` is 0, return `Proceed` and leave the stepper alone.
   - `connect_scroll_end`: `stepper.end()`.
   - Check under Weston that a sound page whose scrolled window has nothing to scroll
     lets the wheel through to the stack; if the scrolled window swallows it, say so in
     the report rather than changing the sound page.
4. **`settings.rs`**: field `scroll_wheel: ScrollWheel`, read in `load` from `VIEWER`,
   `"scroll-wheel"` through `ScrollWheel::from_name` (missing or unknown is the default,
   as `read_tile_size`); `pub fn scroll_wheel(&self) -> ScrollWheel` and `pub fn
   set_scroll_wheel(&mut self, mode: ScrollWheel) -> std::io::Result<()>`, as
   `set_tile_size`. Tests beside the existing ones, in their style.
5. **`application.rs`**: one `scroll_wheel: Rc<Cell<ScrollWheel>>` on the application,
   made from the settings at start. `Window::new` takes it (one more argument, after
   `on_viewer_repeat`; the struct keeps it and passes a clone to `ViewerPage::new`).
   `show_preferences` passes `Preferences::new` the current mode and an `on_scroll_wheel`
   that sets the cell and calls `settings.set_scroll_wheel`, printing the same
   "could not keep the settings" line on an error as the others. An open viewer reads
   the cell at each scroll, so a change applies at once.
6. **`preferences.rs`**: a "Viewer" `AdwPreferencesGroup` between Background and
   Library, with one `AdwComboRow` titled "Scroll Wheel" over a `gtk::StringList` of
   "Previous and Next Item" and "Zoom", selected from the mode passed in;
   `connect_selected_notify` calls `on_scroll_wheel` with the mode of the selected
   index. `Preferences::new` gains `scroll_wheel: ScrollWheel, on_scroll_wheel: impl
   Fn(ScrollWheel) + 'static`; update its doc comment and the module's.
7. **Strings** (`strings/catalog.toml`, then `cargo xtask strings`, committed
   together): `preferences_viewer` ("Viewer", the group's title), `scroll_wheel` ("Scroll
   wheel", `label = true`), `scroll_wheel_items` ("Previous and next item",
   `label = true`), `scroll_wheel_zoom` ("Zoom", `label = true`), each with a `note`
   in the style of the Preferences notes; follow strings.md's rules for `label`.
8. **Design files**: already written in the `Plan slice` commit. Correct any line the
   built code does not match.

## Decisions made here

All the owner's, 2026-12-15, in #250 and in this slice's planning:

- A Preferences choice, Previous and Next Item (default) or Zoom; in both, Ctrl+wheel
  zooms and a two-finger scroll pans a zoomed-in picture
  ([gnome-screens.md](../design/gnome-screens.md#pointer-and-keys)).
- In Zoom mode a mouse wheel always zooms, fitted or zoomed in; a touchpad's
  two-finger scroll pans a zoomed-in picture (ibid.).
- A touchpad steps one item per deliberate distance, counted from nothing after each
  step, on turning back and when the fingers lift (ibid.).
- The row: a "Viewer" group with a "Scroll Wheel" combo row
  ([gnome-screens.md](../design/gnome-screens.md#preferences)); the key
  `[viewer] scroll-wheel` = `items` | `zoom` ([gnome.md](../design/gnome.md#settings)).
- The track and slice on the roadmap, medium.

## State

Approved by the owner, 2026-12-15. Plan steps 1 to 7 built and committed (e604658).
finish-slice, by the orchestrator:

- Step 1: the wheel tests (12) and settings tests (17) pass on the orchestrator's run;
  clippy and strings per the implementer. The Weston check of real wheel events was not
  done: there is no way to inject scroll events into headless Weston here. It goes to
  "Not verified", for the owner's build. A Preferences screenshot under headless Weston
  shows the Viewer group with Scroll Wheel set to Previous and Next Item.
- Step 3: every changed file is accounted for by the plan.
- Step 4: the design files match; decision 0066 records the default (6007221).
- Step 5: an Opus review found no defects. Its four hardening findings in this slice's
  own files are being fixed (Next step). They are not reviewed again: "Not verified".
- Step 2: CI on 6fbe29b is running; it runs again after the fixes.

## Next step

The implementer fixes these four review findings, test-first where there is logic, then
runs the wheel tests, clippy and fmt for `hoard-gnome`:

1. `viewer/wheel.rs`, `Stepper::scroll`: a wheel's fractions are summed as f64, so ten
   events of 0.1 add up to 0.9999999999999999 and do not step. Count a wheel in 120ths
   of a notch (`(dy * 120.0).round()` as an integer count; the threshold is 120), or
   compare with a small epsilon. Add a test: ten 0.1 events make one item, and so do
   fifteen of 1/15.
2. `viewer/mod.rs`: a partial count stays across item changes made another way (keys,
   buttons), so a later small scroll steps. Count from nothing (`Stepper::end`) whenever
   a new item is shown (`new_item`).
3. `viewer/mod.rs`, the stack's controller: a mostly sideways two-finger scroll with
   some vertical part is stopped, and can step. Make it `BOTH_AXES`, and return
   `Proceed` without counting when `|dx| > |dy|`, so that sideways scrolling never
   steps (gnome-screens.md: "Sideways scrolling does not step").
4. `viewer/wheel.rs` and `viewer/picture.rs`: in Zoom mode a tilt wheel (dy 0) on a
   zoomed-in picture now goes to `Zoom` (a no-op that stops the event); before this
   slice it panned sideways. Give `wheel_action` a `vertical: bool` (`dy != 0.0`) and
   send only a vertical plain wheel to `Zoom` in Zoom mode; otherwise the table is
   unchanged. Add the rows to `each_row_of_the_table`.
