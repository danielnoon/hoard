# Slice: gnome-share-dialog

- Track: gnome-background-and-sharing, milestone M2
- Design areas: [gnome-screens.md](../design/gnome-screens.md#share-with-other-devices)
  (Share With Other Devices, the main menu, Preferences, Background and quitting),
  [gnome.md](../design/gnome.md#connecting) (Connecting, Async, Settings),
  [interaction.md](../design/interaction.md#sharing-and-adding-a-device),
  [server.md](../design/server.md#listening) (the listener and who remembers it),
  the core's sharing view-model (`hoard_core::sharing`)
- Model: medium. The hardest part is keeping three views of one state in step:
  the dialog watching the core's `SharingModel`, the app's remembered switch, and the
  Preferences row and Background Apps line. The plan names each update; the rest is
  widgets.

## Goal

An admin of the bundled library can open Share With Other Devices from the main menu
or Preferences, turn sharing on and off, see the addresses, and add a device from a QR
code or a link that counts down, renews itself and names the device that used it; and
Hoard remembers the switch across restarts and says "Shared on the network" in
Background Apps.

## Acceptance checks

- [ ] `cargo xtask check` passes.
- [ ] Unit tests show: the minutes left for a code from its expiry and the time now
  (rounded up, never below one while it has not run out) and the countdown text for 1
  and for 10 minutes; the address as shown (the base URL without its scheme); the
  Background Apps line for sharing on and off; Preferences' Share row subtitle ("Off"
  or the first address); the settings file's `sharing` key, default off, kept with the
  other groups; a QR module grid made from a pairing link (square, a version's width,
  with dark modules).
- [ ] Under Broadway, once the library is ready, the main menu shows Share With Other
  Devices before Preferences, and it opens the dialog: off, the switch and the "Only
  This Computer" status page.
- [ ] Turning the switch on shows a spinner and then one Address row per address the
  server reports, each with a Copy button and its toast; the Add a Device group with a
  QR code on a white card, "Works once, for the next 10 minutes", Copy Link (toast) and
  New Code (the QR changes). `ss -ltn` shows port 4673 listening.
- [ ] Pairing with the shown link (`hoard-dev pair` with a device name) shows the toast
  "“<name>” was added" in the dialog and a new QR code; the dialog stays open.
- [ ] With port 4673 already taken (for instance `python3 -m http.server 4673`),
  turning the switch on returns it to off with the row "Sharing could not be turned on"
  and "Port 4673 is being used by another app".
- [ ] Turning it off closes the listener (`ss -ltn`) and shows the status page.
- [ ] Quitting with sharing on and starting again opens the listener once the library
  is ready, with no window opened on the dialog (`ss -ltn`, and the settings file's
  `[sharing] on=true`).
- [ ] Preferences shows the Share With Other Devices row with "Off" or the first
  address as its subtitle, and activating it opens the dialog.
- [ ] Screenshots of the dialog off, on with a code, after a device was added, with the
  port in use, as a bottom sheet in a narrow window, and of Preferences with the row,
  kept for the pull request.
- [ ] Owner's desktop, from CI's Flatpak (listed under "Not verified" until done):
  Background Apps says "Shared on the network" while sharing is on and the window is
  closed; a phone's camera reads the QR code as the pairing link.

## Out of scope

- Pairing a phone by scanning the code: the Android app's scanner is
  `android-scanner`, in the `android-pairing` track.
- Inviting another person, the list of devices, revoking one: M3.
- Showing the server stopping or an address changing while the dialog is closed: the
  dialog reads the state when it opens.
- Choosing the interface or the port (issue #51).

## Plan

Follow the patterns the app already has: GTK-free logic with unit tests in small
modules (`background.rs`, `settings.rs`), thin widget modules (`preferences.rs`), the
core's listener crossing to the main loop over `futures_channel::mpsc::unbounded` as
`ShellStates` does in `application.rs`, and dialogs the app keeps while they are open
(`App::preferences`).

1. **Dependency.** `qrcode = { version = "0.15.0", default-features = false }` in
   `crates/hoard-gnome/Cargo.toml` (owner's choice, 2026-12-10). Record it in
   dependencies.md's GNOME table with today's date.

2. **`settings.rs`**: a third group, `sharing`, key `on` (bool, default false), with
   `Settings::sharing() -> bool` and `Settings::set_sharing(bool) -> io::Result<()>`,
   read and written like `background`. Tests as for `background`.

3. **`sharing.rs`** (new, no GTK): the rules and texts.
   - `pub fn minutes_left(expires_at_ms: i64, now_ms: i64) -> u32`: whole minutes
     rounded up, 0 once it has run out.
   - `pub fn address_shown(base_url: &str) -> &str`: without `http://` or `https://`
     (the mockup's `100.101.12.7:4673`); shown and copied in that form.
   - `pub fn row_subtitle(on: bool, addresses: &[String]) -> String`: "Off", or the
     first address shown, or "On" with none to report.
   - `pub fn failure_reason(failure: &SharingFailure) -> String`: `PortInUse` →
     `strings::sharing_port_in_use(4673)` (the port the app starts the server on,
     `hoard_api`'s or a constant beside `paths.rs`'s serve command); `Failed` →
     `strings::sharing_failed_other()`.
   - Tests for each.

4. **`qr.rs`** (new): `pub struct Modules { pub width: usize, dark: Vec<bool> }` with
   `pub fn dark(&self, x, y) -> bool`, and `pub fn modules(link: &str) -> Option<Modules>`
   from `qrcode::QrCode::new(link)` (default error correction) and `to_colors()`.
   `pub fn widget(modules: &Modules) -> gtk::DrawingArea`: 190 × 190 application
   pixels, drawn with cairo as a white square with the modules in black, a quiet zone
   of 4 modules, each module the same whole size where it fits, centred. Test
   `modules` on a pairing-shaped link.

5. **`background.rs`**: `status_line(shared: bool)`: "Shared on the network" when
   shared, else "Library running". Update its callers and its test.

6. **`share_dialog.rs`** (new): the `AdwDialog` of
   [Share With Other Devices](../design/gnome-screens.md#share-with-other-devices),
   per the [share](../design/mockups/gnome/share.png) mockup.
   - `content-width` 440; an `AdwToolbarView` with an `AdwHeaderBar` titled "Share With
     Other Devices"; a `GtkScrolledWindow` holding the groups, margins as an
     `AdwPreferencesPage` has (or the page itself).
   - First group: the `AdwSwitchRow` "Share on the Network" with its subtitle; one
     `property` `AdwActionRow` "Address" per address, the address as its subtitle, a flat
     `edit-copy-symbolic` button, tooltip "Copy", toast "Address copied to clipboard";
     while the switch is on and `changing` with no address yet, one Address row holding
     an `AdwSpinner` in the address's place; the failure row (`dialog-warning-symbolic`
     prefix, title "Sharing could not be turned on" with the `error` style, the reason
     as its subtitle) while a failure is shown.
   - Off: an `AdwStatusPage` with `phone-symbolic`, "Only This Computer" and its
     description. On: the group "Add a Device" with its description, then a white card
     (a `GtkBox` with the `card` style and white background through a CSS class the
     app's resource or a `GtkCssProvider` gives) holding, by `CodeView`: `Making` → an
     `AdwSpinner`; `Ready` → the QR widget, then "Works once, for the next N minutes"
     (`strings::code_expires(minutes)`, recomputed every second while open, redrawn
     when it changes), then a row of two buttons "Copy Link" (toast "Link copied to
     clipboard") and "New Code"; `Failed` → "Couldn't make a code", the reason
     `strings::code_failed_reason()`, and "Try Again" (calls `new_code`), with Copy Link
     unavailable; `None` → the spinner.
   - An `AdwToastOverlay` around the content for its toasts; "“<name>” was added" on
     `on_device_added`.
   - Focus starts on the switch. Escape closes; sharing stays as it is.
   - `ShareDialog::new(model: Arc<SharingModel>, on_change: impl Fn(&SharingState))`:
     `watch`es the model with a `SharingListener` that sends `Change(SharingState)` and
     `Added(String)` over an unbounded channel to a `glib::spawn_future_local` loop that
     redraws; `unwatch`es on `closed`. The switch's handler (quiet while the dialog sets
     it, as `preferences.rs` does) awaits `model.set_sharing(on)` in
     `glib::spawn_future_local`: the work runs on the core's runtime inside `Core::run`,
     only the wait is on the main loop. New Code and Try Again await `new_code()` the
     same way. A failure from these (`SharingError`) is shown as the failure row with
     `sharing_failed_other`. Each state the dialog draws is passed to `on_change`.

7. **`application.rs`**:
   - `App` keeps what it knows of sharing for the row and the status line:
     `sharing: RefCell<(bool, Vec<String>)>` (on, addresses), updated by every
     `SharingState` the dialog passes and every result of `set_sharing`; and the
     failure of a start-up reopen, `start_failure: RefCell<Option<SharingFailure>>`,
     which the dialog shows when it next opens and clears on its close or the switch's
     next use.
   - **Remembered switch.** When the person flips the switch, the result's `on` is
     stored (`Settings::set_sharing`): a failure that returns it to off stores off.
     When the library becomes ready (the supervisor's `Ready`, after each start and
     each restart: the server always starts `--local-only`) and the stored switch is
     on, call `set_sharing(true)`; a failure keeps the stored value, goes to
     `start_failure`, and is written to standard error. A start-up reopen does not
     change the stored value.
   - The `app.share` action opens the dialog over the window, or over Preferences when
     it is open (its row's activation). It is enabled only while the core is made and
     the shell's `abilities.administer` is true; the menu item uses `hidden-when`
     `action-disabled` so that others do not see it. The main menu is Share With Other
     Devices, Preferences, Keyboard Shortcuts, About Hoard.
   - Whenever the known sharing changes while the window is hidden, set the status
     line again (`portal::set_status(background::status_line(shared))`); hiding sets it
     from the known sharing.

8. **`preferences.rs`**: in the Library group, after Location, the row "Share With
   Other Devices" (`AdwActionRow`, activatable, `go-next-symbolic` suffix) with
   `row_subtitle` as its subtitle, `Preferences::show_sharing(on, &addresses)`, and an
   `on_share` callback that activates `app.share`; shown only while `app.share` is
   enabled.

9. **Strings** (`strings/catalog.toml`, `cargo xtask strings`), under a heading
   "Share With Other Devices (GNOME; docs/design/gnome-screens.md, Share With Other
   Devices)": `share_with_other_devices` "Share With Other Devices" (menu item,
   dialog's title, Preferences row), `share_on_network` "Share on the Network",
   `share_on_network_subtitle` "Other devices can reach this library while Hoard is
   running", `only_this_computer` "Only This Computer", `only_this_computer_description`
   "The library cannot be reached from the network. Turn sharing on to add a phone or
   another computer.", `address` "Address", `address_copied` "Address copied to
   clipboard", `sharing_failed` "Sharing could not be turned on",
   `sharing_port_in_use` "Port {port} is being used by another app",
   `sharing_failed_other` "The library could not be opened to the network",
   `add_a_device` "Add a Device", `add_a_device_description` "Scan this with Hoard on
   the device. It becomes one of your devices.", `code_expires` (count; one: "Works
   once, for the next minute", other: "Works once, for the next {count} minutes"),
   `copy_link` "Copy Link", `link_copied` "Link copied to clipboard", `new_code` "New
   Code", `code_failed` "Couldn't make a code", `code_failed_reason` "The library did
   not answer", `device_added` "“{name}” was added", `sharing_off` "Off", `sharing_on`
   "On", `background_shared` "Shared on the network". Reuse `copy` and `try_again`.
   `phone-symbolic` is from the system's theme; nothing is bundled.

10. **Docs**: server.md's Listening ("the app remembers its switch and starts the
    server the way it is told" becomes: the app always starts it `--local-only` and
    opens the listener through the API once the library answers, when it remembers the
    switch on; owner's choice, 2026-12-10); gnome.md's Connecting (what the app does
    now), Async (awaiting a core command's future on the main loop waits for work the
    core's runtime runs), Settings (the `sharing` group), and "Starting and watching
    the server" (no sharing line left unbuilt); dependencies.md (qrcode).

Checks while building: Broadway as in `gnome-background` (a private `dbus-run-session`
with its own `XDG_*_HOME`, `gtk4-broadwayd` on a free display, the keyboard and
`gdbus ... org.gtk.Actions.Activate` where clicks miss); never `pkill gtk4-broadwayd`,
other sessions use their own. `hoard-dev pair` with the link from Copy Link, against
the library's network address. Screenshots under a headless Weston
(`weston --backend=headless`, `weston-screenshooter`) or from Broadway, saved in
`/home/daitarou/.config/Claude/side-session-notes/local_fd40f66f-7b46-4f28-b99a-59732c9640b5/gnome-share-dialog/`.

## Decisions made here

- The QR code is encoded with `qrcode` 0.15.0, default features off (owner,
  2026-12-10): dependencies.md, with the implementation.
- The app always starts the bundled server `--local-only` and opens the listener
  through the API once the library answers, when it remembers the switch on; a port in
  use then leaves the library running locally (owner, 2026-12-10): server.md and
  gnome.md, in this commit.

## State

Approved by the owner, 2026-12-10. Steps 1 to 10 built (3fc08ed, 070b1dc); the
implementer's `cargo xtask check` passed.

finish-slice, by the orchestrator, 2026-12-10:

1. Acceptance checks. Under a headless Weston (`--renderer=pixman`; the default renderer
   never completes a screenshot) in a private session bus, driven by gdbus and the
   settings file, screenshots in this session's scratchpad `wl/shots/`:
   - dialog off from `app.share`;
   - with `[sharing] on=true`, a start opened 4673 once ready (`ss -ltn`) and the
     dialog showed two addresses, Tailscale's first, the QR on its card, "Works once,
     for the next 10 minutes", Copy Link and New Code;
   - Preferences with the Share row and the first address; the dialog over Preferences;
   - port 4673 held by `python3 -m http.server`: the start-up reopen failed, the
     dialog showed "Sharing could not be turned on" / "Port 4673 is being used by
     another app", and the stored switch stayed on;
   - a 360-wide window: the dialog as a bottom sheet;
   - pairing with `hoard-dev pair` and the shown link (read from a temporary eprintln,
     not committed): the toast "“Pixel 9” was added" and a second code drawn, with no
     crash (the Broadway crash on a code change is Broadway's).
   Under Broadway by keyboard: the main menu's order; Space on the focused switch
   opened 4673 and stored `on=true`, again closed it and stored `on=false`, showing
   the status page.
   Defect found: under Weston, the off page's status page is clipped inside the
   dialog (its description cut after "Turn"); AdwStatusPage scrolls inside its own
   scroller within the 440 px dialog.
   For "Not verified": a flip of the switch onto a port in use (only the start-up
   path was shown); Copy and Copy Link toasts here; New Code by button; the countdown
   ticking; everything in the owner's check.
2. Check: to rerun after fixes.
3. Scope: every file is the plan's.
4. Docs: gnome.md (Starting and watching, Async, Settings), server.md and
   dependencies.md match the code.
5. Review on Opus, sorted: the defects below go to the implementer. Issues to file at
   close: states drawn from a command's result can follow a newer listener state;
   address rows rebuilt on each change lose focus and selection; a link too long for a
   QR leaves a blank card; the reopen and flip rules in `application.rs` are untested
   GTK-bound logic.

## Next step

The implementer fixes these ten defects, with unit tests where the logic can be
moved out of GTK (into `sharing.rs`), reruns `cargo xtask check`, and checks 1, 8 and
10 under the headless Weston (`--renderer=pixman`, which screenshots; see State):

1. **The toast parses the device's name as markup** (`share_dialog.rs`, the "was
   added" toast): `AdwToast` uses markup by default, so a name such as "Tom & Jerry"
   breaks it. Escape the name (`glib::markup_escape_text`) or turn markup off.
2. **A start-up failure outlives a reopen that later works** (`application.rs`):
   clear `start_failure` when a reopen starts (and so when it succeeds).
3. **`app.share` with no window leaves the model watched for good**: find the parent
   (Preferences' dialog or the window) before making the dialog, and return without
   making one when there is none.
4. **The dialog ignores `SharingState.changing`**: while `changing` is true (a
   start-up reopen or a flip from anywhere), the switch is insensitive and, while no
   address is known, the spinner row shows, as for the dialog's own pending flip. This
   also keeps a person's flip from racing a start-up reopen.
5. **The spinner stays when sharing is on and the server reports no address**: show
   the spinner row only while changing (or the dialog's flip is pending) and no
   address is known; on and settled with no address shows no Address row.
6. **"Shared" is said while the library is down**: on any library state other than
   Ready, the app's known sharing becomes off with no addresses, the Preferences row
   is redrawn, and while windowless the status line is set again.
7. **A failed reopen leaves the known sharing on**: the server was started
   `--local-only`, so after any reopen failure the known sharing is off with no
   addresses, whatever the returned state says.
8. **A failed New Code shows the switch's failure row**: a `new_code` or Try Again
   that fails shows the card's failed state ("Couldn't make a code", the reason, Try
   Again) instead.
9. **Closing the window leaves the dialog open and watching**: the hidden dialog
   keeps the model watched and renews codes nobody sees. When the window is hidden
   (close or quit), close the Share dialog if it is open.
10. **The off page is clipped**: under Weston the "Only This Computer" description is
    cut after "Turn"; the `AdwStatusPage` scrolls inside its own scroller within the
    440 px dialog. Show the off page whole (for instance the status page's `compact`
    style, or a plain box of icon, title and description in place of the status
    page) and check it at the dialog's off height under Weston.
