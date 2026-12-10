# Slice: gnome-background

- Track: gnome-background-and-sharing, milestone M2
- Design areas: [gnome.md](../design/gnome.md#the-bundled-servers-lifetime) (lifetime,
  background permission, settings), [gnome-screens.md](../design/gnome-screens.md#preferences)
  (Preferences, Background and quitting, the main menu),
  [decision 0010](../decisions/0010-quit-on-close-when-background-refused.md)
- Model: medium. The hardest part is the Background portal's request and response over
  gio's D-Bus (subscribing to the Request's `Response` before the call), which this
  plan spells out; the rest follows the app's existing patterns.

## Goal

Closing Hoard's window hides it, with the library still running and a line of status
in Background Apps, when Run in Background is on and the system allows it, and quits it
otherwise; Preferences shows Run in Background, Start at Login and the library's status
and location; and Hoard can be started windowless at login.

## Acceptance checks

- [ ] `cargo xtask check` passes.
- [ ] Unit tests show: the settings file's `background` keys, their defaults (Run in
  Background on, Start at Login off) and that writing one group keeps the other; what
  closing the window does for each of Run in Background on/off × the system allowing,
  refusing, or no portal; what Preferences' two switches and note show for the same
  cases; the portal's request path from a unique name and token; and reading the
  portal's `Response` (granted, refused, cancelled, autostart granted or not).
- [ ] Under Broadway in the container (no Background portal there, so background running
  counts as allowed): with Run in Background on, closing the window (its close button
  and Ctrl+W) leaves `hoard-gnome` and `hoard-server` running; launching `hoard-gnome`
  again shows the window where it was; Ctrl+Q then stops both. With Run in Background
  off, closing the window stops both.
- [ ] `hoard-gnome --background` starts the library with no window; launching
  `hoard-gnome` afterwards shows the window over the running library; `hoard-gnome
  --background` while it runs changes nothing.
- [ ] Preferences opens from the main menu's Preferences item and from Ctrl+comma, and
  shows the Background group (two switches, Start at Login unavailable while Run in
  Background is off, and unavailable with no portal) and the Library group (Status
  following the library: Starting, Running, Stopped with Start Again; Location with its
  copy button and toast). Screenshots of it are kept for the pull request.
- [ ] Keyboard Shortcuts lists Preferences, Ctrl+comma.
- [ ] Owner's desktop, from CI's Flatpak bundle (listed under "Not verified" until
  done): closing the window puts Hoard in Background Apps with "Library running", and
  its close button there stops the app and the server; with the permission refused
  (`flatpak permission-set background background dev.beaw.Hoard no`) Preferences shows
  the note and closing the window quits; Start at Login on, then logging out and in,
  starts Hoard windowless with its server answering, and turning it off removes
  `~/.config/autostart/dev.beaw.Hoard.desktop` (issue #8).

## Out of scope

- "Adding 5 files" in Background Apps, and asking before closing while files are being
  added: `gnome-add-progress`, with the upload queue.
- "Shared on the network" in Background Apps and Preferences' Share With Other Devices
  row: `gnome-share-dialog`, the next slice.
- Stopping playback on close: nothing plays until `gnome-playback`.
- A notification sent while Hoard has no window, and showing anything when the library
  stops while windowless: no design yet; noted in gnome-screens.md's left-to-the-slices
  list.
- A test against a real or fake Background portal in CI: the portal's GNOME backend is
  not in the container. Becomes an issue.

## Plan

Follow the existing split: logic without GTK in small modules with unit tests
(`supervisor.rs`, `settings.rs`), the GTK parts thin (`window.rs`, `dialogs.rs`), and
`application.rs` wiring them on the main loop. Async work runs with
`glib::spawn_future_local`; nothing here touches the core's runtime.

1. **`settings.rs`**: a second group, `background`, with `run-in-background` (bool,
   default true) and `start-at-login` (bool, default false), read once like `window`
   (a missing or unparsable key gives its default, independently of the other group).
   `Settings::background() -> Background { run: bool, at_login: bool }` and
   `Settings::set_background(Background) -> io::Result<()>`. Writing builds the whole
   file from both groups (one private `write` used by both setters). Tests: defaults,
   round trip, and that `set_window` keeps the background keys and `set_background` the
   window's.

2. **`portal.rs`** (new): the Background portal over gio's D-Bus, no new dependency
   (owner's choice, 2026-12-10).
   - `pub enum System { Allowed { autostart: bool }, Refused, NoPortal }`: what the
     system says. A request that errors (no session bus, no `org.freedesktop.portal.Desktop`,
     a D-Bus error) or answers with a response other than 0 or 1 is `NoPortal`;
     response 1 (cancelled) or `background: false` is `Refused`.
   - `pub async fn request_background(autostart: bool) -> System`: on the session bus
     (`gio::bus_get_future(gio::BusType::Session)`), make a token (`hoard` plus a
     counter), compute the request path
     `/org/freedesktop/portal/desktop/request/<sender>/<token>` where `<sender>` is the
     connection's unique name without its leading `:` and with each `.` as `_`;
     subscribe to `org.freedesktop.portal.Request`'s `Response` signal on that path
     (`signal_subscribe`) **before** calling; then call
     `org.freedesktop.portal.Background.RequestBackground` on
     `org.freedesktop.portal.Desktop` at `/org/freedesktop/portal/desktop` with
     `("", {handle_token: s, reason: s, autostart: b, commandline: as ["hoard-gnome",
     "--background"], dn-activatable: b false})`. If the returned handle differs from
     the computed path (an old portal), subscribe on the returned one too. Wait for the
     first `Response (u, a{sv})` through a oneshot, unsubscribe, and read `background`
     and `autostart` from the results. The reason is the catalog's
     `background_reason`.
   - `pub async fn set_status(message: &str)`: `SetStatus({message: s})` on the same
     interface; an error is written to standard error and otherwise ignored (the portal
     refuses it for apps outside a sandbox).
   - Pure helpers with tests: `request_path(unique_name, token) -> String` and
     `read_response(code: u32, results: &glib::VariantDict) -> System`.

3. **`background.rs`** (new, no GTK): the rules.
   - `pub enum Close { Hide, Quit }` and `pub fn on_close(run: bool, system: &System) ->
     Close`: Hide only when `run` and the system is `Allowed` or `NoPortal`.
   - `pub struct Switches { run: Switch, at_login: Switch, refused_note: bool }` with
     `Switch { active: bool, sensitive: bool }`, and `pub fn switches(settings:
     Background, system: &System) -> Switches`: refused → both off and insensitive,
     note shown; no portal → Run as set and sensitive, Start at Login off and
     insensitive, no note; allowed → Run as set, Start at Login as set and sensitive
     only while Run is on. The stored settings are not changed by a refusal.
   - `pub fn status_line() -> &'static str`: `strings::background_library_running()`;
     the share slice adds its case.
   - Tests for each table above.

4. **`preferences.rs`** (new): the `AdwPreferencesDialog` of one page, no search
   (`search-enabled` false), per [Preferences](../design/gnome-screens.md#preferences).
   - Group "Background": two `AdwSwitchRow`s with their subtitles, and the refusal note
     as the group's description, shown only when refused.
   - Group "Library": Status, an `AdwActionRow` with the `property` style whose
     subtitle is "Starting", "Running" or "Stopped"; while stopped, a suffix button
     "Start Again" (valign center) that calls the same `try_again` the window's pages
     use. `LibraryState::Starting {..}` → Starting; `Ready` → Running; `Stopped` and
     `CouldNotStart(_)` → Stopped with Start Again (owner's choice, 2026-12-10);
     `Quitting` leaves the row as it is. Location, a `property` row with the library's
     directory and a flat `edit-copy-symbolic` button, tooltip "Copy", that puts the
     path on the clipboard and adds the toast "Location copied to clipboard" to the
     dialog (`AdwPreferencesDialog::add_toast`).
   - `Preferences::new(on_run: impl Fn(bool), on_at_login: impl Fn(bool), try_again,
     location: &Path)`, `Preferences::show_switches(&Switches)` (sets the rows without
     calling the handlers back: block the handlers or compare before acting),
     `Preferences::draw(&LibraryState)`, and `Preferences::dialog()`.
   - The App keeps the open dialog (a weak reference or an `Option` cleared on
     `closed`) so that state changes and portal answers redraw it while open.

5. **`application.rs`**:
   - New state: `system: RefCell<System>` (starts `NoPortal` until the first answer
     comes), `windowless: Cell<bool>` set by `--background`, `background_hold:
     RefCell<Option<gio::ApplicationHoldGuard>>` held while there is no visible window,
     and the open preferences.
   - At startup (first activation, windowed or not) ask the portal with the setting's
     `at_login` and keep the answer.
   - Split `activate` into starting the library (once) and showing the window (build it
     on the first windowed activation, drawing the supervisor's current state, then
     present). With `windowless` set on the first activation, start the library, take
     the background hold, set the status line, and build no window; a later activation
     builds and presents it and drops the hold.
   - **Closing** (`Window::new` gets an `on_close` callback in place of activating
     `app.quit`; Ctrl+W goes through it too): keep the window's size, hide the window,
     take the background hold, then ask the portal with `at_login`; keep the answer;
     if `on_close(run, &system)` is Quit, and the window has not been shown again
     meanwhile, do what `quit` does; if Hide, set the status line. Activating while
     hidden presents the window and drops the hold.
   - The `app.preferences` action on Ctrl+comma opens Preferences over the window.
     Its switch handlers store the setting, ask the portal again with the new
     `at_login` (turning Run in Background off also turns Start at Login off first, so
     the request carries `autostart: false`), and redraw the switches from the answer;
     Start at Login is stored as on only when the answer is `Allowed { autostart: true }`.
   - `Action::Draw` also redraws an open Preferences.
   - The main menu gains Preferences (`app.preferences`) before Keyboard Shortcuts.

6. **`main.rs`**: `application.add_main_option("background", …, OptionFlags::NONE,
   OptionArg::None, <description>, None)`; in `connect_handle_local_options`, when it
   is set, `register` the application; if it `is_remote`, return exit code 0 (a
   running Hoard is left as it is); otherwise mark the app windowless and return -1 to
   carry on to `activate`.

7. **`dialogs.rs`**: Keyboard Shortcuts adds Preferences, `<Control>comma`, after Main
   Menu.

8. **Strings** (`strings/catalog.toml`, then `cargo xtask strings`), under a heading
   "Preferences and background running (GNOME; docs/design/gnome-screens.md,
   Preferences)": `preferences` "Preferences", `shortcut_preferences` "Preferences",
   `preferences_background` "Background", `run_in_background` "Run in Background",
   `run_in_background_subtitle` "Keep the library reachable and finish adding files
   when the window is closed", `start_at_login` "Start at Login",
   `start_at_login_subtitle` "Start Hoard without a window when you log in",
   `background_refused` (the design's note, verbatim), `preferences_library`
   "Library", `library_status` "Status", `status_starting` "Starting",
   `status_running` "Running", `status_stopped` "Stopped", `library_location`
   "Location", `copy` "Copy", `location_copied` "Location copied to clipboard",
   `background_library_running` "Library running", `background_reason` "Keep the
   library reachable while the window is closed", and the `--background` option's
   description "Start without a window". Reuse `start_again`.

9. **Docs**, in this slice's commits: gnome.md's "Starting and watching the server"
   (what the app does today, no longer "closing the window quits"), "Background
   permission" (the no-portal rule, the commandline `hoard-gnome --background`, gio by
   hand), and the Settings table (the two keys); dependencies.md's "Background portal"
   row becomes the owner's choice of gio D-Bus by hand over ashpd 0.14.3.

Checks while building: run the app under Broadway as the `gnome-app` track did
(`gtk4-broadwayd :<n>`, `GDK_BACKEND=broadway BROADWAY_DISPLAY=:<n>`, the pane at
`http://localhost:808<n>`), use `ps` to see the processes, and `gdbus call --session
--dest dev.beaw.Hoard --object-path /dev/beaw/Hoard --method org.gtk.Actions.Activate
quit [] {}` or Ctrl+Q to quit. Screenshots for the pull request under a headless Weston
(`weston --backend=headless`, `weston-screenshooter`), saved outside the repository in
the shared notes folder.

## Decisions made here

- The Background portal is called over gio's D-Bus by hand, not through ashpd 0.14.3
  (owner, 2026-12-10): dependencies.md.
- With no portal to answer, background running counts as allowed, and Start at Login
  is unavailable (owner, 2026-12-10): gnome.md, Background permission.
- Preferences' Status shows "Stopped" with Start Again when the library could not start
  as well as when it stopped (owner, 2026-12-10): gnome-screens.md, Preferences.

## State

Approved by the owner, 2026-12-10. Steps 1 to 9 built and committed (4e34faf, 65659ba).

finish-slice, by the orchestrator, 2026-12-10:

1. Acceptance checks, observed under Broadway :12 in a private session bus (whose
   portal has no Background interface, so "no portal"): Ctrl+W with Run on left
   `hoard-gnome` and `hoard-server` running; a second launch reused the instance and
   showed the window; Ctrl+Q stopped both; Run off (switched in Preferences by
   keyboard, stored as `run-in-background=false`), Ctrl+W stopped both; `--background`
   started the library with no window (socket present), a second `--background` exited
   0 with nothing changed, a plain launch showed the window; Preferences from the main
   menu as designed; the menu shows Preferences Ctrl+, and Keyboard Shortcuts lists it.
   For "Not verified": the window's close button by pointer (Broadway clicks did not
   land at the pane's scale; it is the same close-request handler as Ctrl+W); Ctrl+,
   by keypress (Broadway delivers neither Ctrl+, nor the existing Ctrl+?); the refused
   note, Starting and Stopped rows beyond unit tests; everything in check 7.
2. `cargo xtask check`: first run failed on hoard-core
   `events::tests::the_stream_resumes_after_the_body_ends_and_after_it_is_lost`
   (flaky, issue #125; no core change here); the rerun passed (`check: passed`).
3. Scope: every changed file is one the plan names.
4. Docs: gnome.md matches the code; dependencies.md and gnome-screens.md were written
   with the plan.
5. Review on Opus, sorted. Three defects, sent back to the implementer (below). The
   rest are issues to file at close: no timeout on the portal's `Response`; a
   malformed `Response` aborts in the GLib callback (check `(ua{sv})` first); "Library
   running" set while the library is stopped or could not start; the refusal note
   stays stale until the next request (ask again when Preferences opens); a test
   against a fake portal. Closing with Run off quits without asking the portal: kept,
   since Start at Login is off then and the answer could change nothing; said in the
   pull request.

## Next step

The implementer fixes these three review defects, each with a unit test where the
logic allows, then reruns `cargo xtask check`:

1. **A windowless start ignores the answer.** In `application.rs`, the first
   windowless activation (`--background`) must apply the startup answer the way a
   close does: when `background::on_close(run, &system)` is `Quit`, and no window has
   been shown meanwhile (the `shown` counter), call `quit()`. This covers the portal
   refusing (decision 0010: stop cleanly rather than be killed 5 to 10 seconds later)
   and Run in Background being off (gnome.md: with the preference off the app behaves
   as if the system had refused). A windowed first activation is unchanged. Update
   gnome.md's "Starting windowless" to say so.
2. **The Settings table disagrees with the code.** The plan says the stored settings
   are not changed by a refusal, and the code follows it. Reword gnome.md's Settings
   row for `start-at-login`: "Start at Login, off in a new install. Turned off when it
   is switched on and the portal does not grant autostart, and when Run in Background
   is turned off; a later refusal leaves it as stored."
3. **A stale answer can override a newer flip of Start at Login.** In
   `start_at_login_changed`, an answer from an earlier request must not change the
   setting once a later flip has been made: number the Start at Login requests (a
   counter on `App`) and act on an answer only if it is the latest; and turn the
   setting off only when the stored value is still on.
