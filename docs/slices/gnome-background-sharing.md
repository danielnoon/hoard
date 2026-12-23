# Slice: gnome-background-sharing

- Track: backlog-gnome, milestone M2
- Design areas: [gnome.md](../design/gnome.md#background-permission),
  [gnome-screens.md](../design/gnome-screens.md#share-with-other-devices),
  [tooling.md](../design/tooling.md#tests-and-time)
- Issues taken: #148, #149, #150, #151, #162, #163, #164, #165. Issue #8 stays open until
  the owner has seen Start at Login work (not tried yet, 2026-12-22); the pull request says
  what to look at.
- Model: medium; the plan settles each rule, and the hardest part left is a fake portal on
  a private bus

## Goal

What Hoard says and does about running in the background and about sharing follows the
library's present state, a portal that never answers or answers nonsense cannot hold it
up, and those rules are tested without a window.

## Acceptance checks

- [ ] #148: a portal that takes the request and never sends its `Response` is `NoPortal`
  once the limit (30 seconds) has passed, and a `Response` whose parameters are not
  `(ua{sv})` is `NoPortal` at once, with no panic. Tests against the fake portal.
- [ ] #151: tests against a fake `org.freedesktop.portal.Desktop` on a private bus: the
  `Response` on the path the token gives, before the call has returned; one on another path
  the call returns; granted with and without autostart; refused; the options sent
  (`autostart`, `commandline`, `handle_token`, `reason`, `dn-activatable`); `SetStatus`'s
  message, and its error.
- [ ] #149: closing the window while the library is stopped or could not start quits
  (asking first when files are unsent, as any close that quits does); without a window the
  Background Apps line is "Library stopped" then, "Starting the library" while it starts,
  and what it is today otherwise. Unit tests in `background.rs`.
- [ ] #150: opening Preferences asks the portal, and its answer redraws the switches. Read in
  the diff; the owner sees it with the switch in Settings › Apps.
- [ ] #162: the Share dialog draws only states its listener was told. A flip that has been
  answered keeps what the person asked for until a told state agrees with it, so the switch
  does not jump back. Unit tests in `sharing.rs`.
- [ ] #163: the Address rows are kept while the addresses are the same: a renewed code
  leaves them, and the focus in one, alone. Unit test of the rule in `sharing.rs`; focus
  seen by the orchestrator, headless.
- [ ] #164: a link that is too long for a QR code shows "This link is too long for a code.
  Copy it instead." where the code would be, with Copy Link and New Code under it. Unit
  test that such a link has no modules; the look seen by the orchestrator, headless.
- [ ] #165: what the app knows of sharing is a GTK-free state machine with tests of the
  sequences: ready with the switch remembered on and off; a reopen that fails; a reopen
  answered after the library went away, or after a newer state was told; a told state while
  the library is down; the start-up failure forgotten when the dialog closes.
- [ ] `cargo test -p hoard-gnome` and `cargo clippy -p hoard-gnome --all-targets` pass; CI is
  green on the pushed commit.

- [ ] Added 2026-12-23 (owner): when the library stops or cannot start, an open Share dialog
  closes, and it cannot be opened (its menu item and Preferences' row go) until the library
  is being started again; an automatic restart leaves it open. The rule has a unit test; the
  dialog is seen by the orchestrator, headless.

## Out of scope

- Following a change of sharing made by another device while the dialog is closed.
- Closing the portal's own dialog when the wait for it is given up.
- Seeing Start at Login work (#8): the owner's.

## Plan

No new dependency.

1. **`portal.rs`** (#148, #151).
   - `request(connection: &gio::DBusConnection, autostart: bool) -> Result<System,
     glib::Error>` and `status(connection: &gio::DBusConnection, message: &str) ->
     Result<(), glib::Error>` take the connection; `request_background` and `set_status`
     keep their signatures, the profile check and the session bus.
   - `const ANSWER_LIMIT: Duration = Duration::from_secs(30);` and `async fn within(limit:
     Duration, ask: impl Future<Output = System>) -> System`, `NoPortal` when `limit` passes
     first (`futures_util::future::select` with `glib::timeout_future`). It bounds the whole
     request, the bus and the call included.
   - The signal's callback checks that the parameters' type is `(ua{sv})` before it reads
     them; anything else is `NoPortal`. The returned handle is read the same way: not an
     object path, no second subscription.
   - The tests' fake: `dbus-daemon --session --nofork --print-address` run as a child of the
     test, killed when it is dropped; two connections to its address
     (`gio::DBusConnection::for_address_future`, authentication client and message bus
     connection), one owning `org.freedesktop.portal.Desktop` with the Background interface
     registered. No environment variable is changed. Each test's wait is bounded by
     `hoard_core::http::testing::HANG`; only the test of the limit itself uses a short one.
   - `.github/workflows`: add `dbus-daemon` to the packages the `check` job installs, and to
     the container's packages in `tooling.md`.
2. **`background.rs`** (#149).
   - `may_stay(run: bool, system: &System) -> bool` is today's rule. `on_close(run, system,
     library: &LibraryState) -> Close` is `Quit` for `Stopped` and `CouldNotStart(_)`, else
     by `may_stay`. The windowless start's check in `activate` uses `may_stay`, so a library
     that fails with no window leaves Hoard in Background Apps saying so.
   - `status_line(library: &LibraryState, shared: bool, uploads: Option<&UploadListState>)`:
     stopped or could not start, "Library stopped"; starting, "Starting the library"; else
     as today.
   - Strings, in `strings/catalog.toml` beside `background_library_running`:
     `background_library_stopped` "Library stopped", `background_library_starting`
     "Starting the library". Regenerate as `docs/design/strings.md` says.
3. **`application.rs`** (#149, #150).
   - `perform(Draw)` sets the status line while there is no window.
   - `set_status` keeps the line when it asks and forgets it again if the portal did not take
     it and no other line was asked meanwhile, so that A, B, A in quick succession ends at A.
   - `show_preferences` asks the portal once the dialog is up.
4. **`sharing.rs`** (#165, #162, #163, #164), all without GTK.
   - `Known`: what the app knows of sharing. `library_ready(&mut self, remembered: bool) ->
     Option<u64>` forgets everything and gives the ticket of a reopen to make;
     `library_gone(&mut self)`; `reopened(&mut self, ticket: u64, answer:
     Result<&SharingState, SharingFailure>)`, ignored unless `ticket` is the current one;
     `told(&mut self, state: &SharingState)`, ignored while the library is not ready, and a
     settled one (`!changing`) withdraws the ticket; `dialog_closed(&mut self)`; and readers
     for on, addresses and the start-up failure. `known_after_reopen` goes into it.
     `application.rs` keeps one in place of `sharing` and `start_failure`, and shows it after
     each change as `set_known_sharing` does.
   - `Flip`: what was asked of the switch. `ask(on)`, `answered(on)`, `failed()`,
     `told(&SharingState)` and `pending() -> Option<bool>`. It is over when it failed, or
     when it was answered and the last told state is settled and agrees with the answer, or
     when a settled state is told after the answer.
   - `Rows`: what the Address rows are (`None`, `Spinner`, `Addresses(Vec<String>)`), made from
     the layout and the state; the dialog rebuilds them only when it differs from what stands.
5. **`share_dialog.rs`**.
   - `flip` and `new_code` use a command's result only for `on_flipped`, `Flip` and
     the errors; `apply` is called by the listener's states alone. The focus goes back to the
     switch once the flip is over.
   - The failure row stays after the address rows when only one of them changes.
   - The code's square is in a `gtk::Stack` (homogeneous, so the card keeps its height) with a
     wrapped, centred label for a link with no modules; string `code_too_long`.
6. **Design files**: `gnome.md` ("Starting and watching the server", "Background
   permission"), `gnome-screens.md` (already edited with this plan; check), `tooling.md`.

## Decisions made here

- Closing the window while the library is stopped or could not start quits Hoard; with no
  window Background Apps says "Library stopped" (owner, 2026-12-22;
  [gnome-screens.md](../design/gnome-screens.md#background-and-quitting)).
- A link too long for a code shows a sentence, and Copy Link stays (owner, 2026-12-22;
  [gnome-screens.md](../design/gnome-screens.md#share-with-other-devices)).
- The Share dialog closes when the library stops or cannot start (owner, 2026-12-23;
  [gnome-screens.md](../design/gnome-screens.md#share-with-other-devices)).

## State

Approved by the owner, 2026-12-22. Built, steps 1 to 6 (2026-12-23). The crate's tests and
clippy pass locally; CI has not run.

Two points for the review:

- The dialog's first draw is from `model.state()` as it opens, so that it does not show
  off before the first told state.
- A flip answered after the dialog closed reaches `Known` from the command's result
  (`on_flipped`), since no more states are told.

## Next step

The review (Opus) and the orchestrator's look at the running app, 2026-12-23. Fix these:

1. **The sentence for a link too long for a code** is squeezed into a column one word wide in
   the running app. It takes the card's width, or the code's at least (the stack's page is
   not to be narrower than the code), wrapped and centred.
2. **The Share dialog and a library that is not there**, the added acceptance check above.
   `gnome-screens.md` already says it; `share_enabled` and `perform(Draw)` are the places.
3. **Portal answers out of order**: requests are numbered, and only the latest one's answer is
   applied; an earlier one that times out later changes nothing. The rule is GTK-free and
   tested. What waits on its own request (`then` in `ask_portal`, `close_window`) still goes on
   with the answer it got.
4. **`Flip`** can stay pending: `ask(true)`, told on settled, told off settled, `answered(true)`.
   A settled state that agrees with what was asked, told since `ask`, ends the flip at the
   answer. That sequence is a test.
5. **The status line while quitting**: none is set in `Quitting`, so a library that never ran
   is not said to run. `status_line` gives an `Option`, or the caller skips it; the unit test
   that asserts "Library running" for it changes.
6. **`Known` and the dialog's end**: when the dialog closes, `Known` is told the model's present
   state (`model.state()`), so that a state queued but not yet handled is not lost; and a
   reopen's answer that comes after its ticket was withdrawn has `Known` told the model's
   present state in place of being dropped, while the library is still the one it was made for.
   Tests for the sequences in `Known`.
7. **Portal tests**: the fake bus's start, its connections and `RequestName` are bounded by
   `HANG` too, and the limit test asserts that the fake got the request.
8. **`set_status`**: move the rule for the line asked, taken or refused into a small GTK-free
   type with tests of A, B, A and of a refusal with and without another line asked meanwhile.
9. `gnome.md`: a library that fails after the window was closed but before the portal answered
   quits, rather than staying; and whatever the points above change.

Seen by the orchestrator, headless, on a7f497d9: the Address rows are the same objects after New
Code; the switch goes off and on without jumping back; after four kills Preferences says
"Stopped" and sharing "Off".
