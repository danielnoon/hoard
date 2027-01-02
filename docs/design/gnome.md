# GNOME app

Written in Rust with GTK4 and libadwaita, linking `hoard-core` directly. Follows the
GNOME Human Interface Guidelines. Application ID `dev.beaw.Hoard`; the
[development copy](#development-copy) is `dev.beaw.Hoard.Devel`.
Its text comes from the `strings` module, generated from the strings catalog
([strings.md](strings.md)).

This file is the engineering. What a person sees, screen by screen, is in
[gnome-screens.md](gnome-screens.md).

## Packaging

One Flatpak contains the app and the `hoard-server` binary. Nothing is installed on the
host, which matters on an immutable system like Bazzite. The Flatpak needs network
access so the server can listen for other devices. It is built in CI
([tooling.md](tooling.md#flatpak)), and CI publishes `main`'s build to a remote that an
install updates from ([below](#installing-and-updating)).

The manifest is `flatpak/dev.beaw.Hoard.yml`, app id `dev.beaw.Hoard`, on the GNOME 51
platform and SDK, with the pinned Rust in a build-only module and the crates from a sources
file generated before the build. It installs `hoard-gnome` and `hoard-server` to
`/app/bin`, a desktop file, a placeholder icon (issue #46), and the file that says which
version the build is ([tooling.md](tooling.md#the-version-a-build-shows)). It grants
network access (the server's listener), IPC, Wayland with an X11 fallback, DRI, and the PulseAudio
socket for playback's sound (PipeWire serves it on GNOME); nothing else yet. The
bundled library is in the app's own data directory, which needs no filesystem
permission ([below](#the-bundled-servers-lifetime)). Not yet in it: AppStream metainfo
(issue #126), without which a software centre shows little of the app though `flatpak
update` works, and an aarch64 build (issue #127).

The server runs `ffmpeg` and `ffprobe` from the runtime. Read in freedesktop-sdk
26.08.6, which GNOME 51 is built on, on 2026-12-09: its `ffmpeg` element builds the
programs as well as the libraries, but with the H.264, HEVC, VC-1 and VVC decoders
disabled. Observed in the installed Flatpak on the owner's desktop on 2026-12-10, with
the runtime's extensions as Flatpak installed them by itself: `ffmpeg` and `ffprobe` are
`/usr/bin/ffmpeg` and `/usr/bin/ffprobe`, and `ffmpeg -decoders` lists `h264` and `hevc`.
VC-1 and VVC were not checked.

The server [converts](server.md#converting) with the same `ffmpeg`. Observed in the
installed Flatpak on 2026-12-16 (ffmpeg 8.1.4): the encoders `libsvtav1` (SVT-AV1
4.2.0), `libopus` (1.6.1), `flac`, and `libwebp_anim` (libwebp 1.6.0) are in the base
runtime, with the `mp4`, `ogg`, `flac` and `webp` muxers; `libx264` and `libx265` are
listed too, but only from the `codecs-extra` extension, which is GPL, and Hoard uses
neither. The decoders `h264` and `hevc` come from that extension as well, for ffmpeg
and for GStreamer (`avdec_h264`, `avdec_h265`): a system without it makes no poster
frame of such a video, converts none, and plays none.

### Installing and updating

The app is installed from Hoard's Flatpak remote, which CI publishes
([decision 0099](../decisions/0099-ci-publishes-the-flatpak-to-a-signed-remote.md),
[tooling.md](tooling.md#the-flatpak-remote)). It is added from its `.flatpakrepo` file,
and `flatpak update` or the system's unattended updates keep the app current. About and
Copy Details show the release's number, or `dev-<commit>` (`dev` from a computer) for a build that is not one
([tooling.md](tooling.md#the-version-a-build-shows)). The remote has two branches of the
app:

| Branch | Is | For |
|---|---|---|
| `stable` | The build of the newest `v*` tag | An install that holds a library somebody keeps. The owner's follows it |
| `main` | The build of the newest commit on `main` | Trying what merged. It migrates a library as soon as a migration merges |

- Both branches are one app, `dev.beaw.Hoard`, with one set of folders
  (`~/.var/app/dev.beaw.Hoard`): installing the other branch opens the same library,
  and a library `main` has migrated cannot be opened by an older `stable`
  ([server.md](server.md#migrations)). An install that keeps a library stays on
  `stable`.
- An update takes effect when the app next starts. An app left running in the
  background keeps the build it started with until it is quit.
- On Bazzite's desktop images `uupd.timer` updates the user's Flatpaks daily, from
  every remote (read in ublue-os/uupd on 2026-12-24; not observed on the owner's
  desktop).
- An update's first start migrates the library, after the server has copied its
  database ([server.md](server.md#migrations)).

**A new install:**

    flatpak remote-add --user --if-not-exists hoard https://danielnoon.github.io/hoard/hoard.flatpakrepo
    flatpak install --user hoard dev.beaw.Hoard//stable

**Moving an install that came from a bundle or a local build** onto the remote, with its
library kept: quit Hoard, also from Background Apps, then

    cp -a ~/.var/app/dev.beaw.Hoard ~/hoard-backup-$(date +%F-%H%M%S) &&
    flatpak remote-add --user --if-not-exists hoard https://danielnoon.github.io/hoard/hoard.flatpakrepo &&
    flatpak install --user hoard dev.beaw.Hoard//stable &&
    flatpak uninstall --user dev.beaw.Hoard//master

- Such an install's branch is `master`, so it stands beside `stable` until it is removed.
  `stable` is installed first, and `&&` stops the move at the first command that fails: a
  copy or a download that fails leaves the old app.
- The copy's name holds the time, so that a second try never lands inside an older copy.
- Uninstalling keeps the app's folders unless Flatpak is told to delete the data, so the
  uninstall is **never given `--delete-data`**. The copy made first is there if something
  else goes wrong.
- The runtime comes from Flathub. A `--user` install uses a runtime that is already
  installed, system-wide too, but does not fetch one through a system-wide Flathub (seen
  with flatpak 1.16.6, 2026-12-24). Where it says the runtime was not found, add Flathub
  for the user and run the install again:

      flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo

- The builds are a developer's own, with no promise that they work.

CI's `flatpak-remote` job makes the move in a client of its own
([tooling.md](tooling.md#the-script-and-its-test)). The owner moved their install to
`stable` from the public remote on 2026-12-25 and their library was there afterwards. An
update arriving through the remote has not been seen yet. The owner's install is theirs:
no session touches it, its remotes or its library.

## The bundled server's lifetime

The user never manages the server.

- Opening the app makes sure the server is running.
- When background running is allowed, closing the window hides the app. The app process
  stays alive without a window and supervises the server as its child. Allowed means
  both that the system grants it ([below](#background-permission)) and that the app's
  own Run in Background preference is on, as it is in a new install
  ([gnome-screens.md](gnome-screens.md#preferences)). With the preference off the app
  behaves as if the system had refused: closing the window stops the server and quits.
- While windowless, the app appears in GNOME's Background Apps list. Its close button
  activates the app's `quit` action, so the app must export one; it stops the server
  cleanly and exits. Without that action the Shell falls back to killing the instance.
- Reopening the app reattaches to the running instance.
- The library is `hoard/library` in the app's own data directory (GLib's user data
  directory; inside the Flatpak `~/.var/app/dev.beaw.Hoard/data/hoard/library`), which
  needs no filesystem permission and is removed with the app's data (owner's choice,
  2026-12-09).
- When the server cannot start, its exit status names the reason the app puts into words
  ([server.md](server.md), owner's choice, 2026-12-09).
- The server is started with a parent-death signal, so it stops if the app dies.
- An optional setting starts the app windowless at login. It needs Run in Background:
  turning Run in Background off turns it off too, and the app asks the portal again
  with `autostart` off so that no entry is left behind.
- Server status is also shown in the app's preferences.
- While windowless, the app sets one line of status through the Background portal
  (`SetStatus`), which Background Apps shows under its name
  ([gnome-screens.md](gnome-screens.md#background-and-quitting)).
- If the server exits unexpectedly the app starts it again, up to three times in a
  row, before it says the library stopped
  ([gnome-screens.md](gnome-screens.md#starting)).

The server must remain a child of the process Flatpak launched. A detached server would
keep running but be invisible to Background Apps and unstoppable from it. See
[decision 0002](../decisions/0002-app-supervises-bundled-server.md).

### Starting and watching the server

What the app does today. The Background Apps line, set while the app has no window, is
"Library stopped" when the library stopped or could not start, "Starting the library"
while it starts, else "Adding 5 files" while the upload list is busy, else "Shared on the
network" while sharing is on, else "Library running"; none is set while quitting. It is
given to the portal only when it differs from the last one given; one the portal does not
take is forgotten, unless another was given meanwhile, so that the next change tries again
(`StatusLine` in `background.rs`).

- **Where things are** (`paths.rs`). The library is `hoard/library` in GLib's user data
  directory; the core's store (the paired libraries and what the device keeps) is
  `hoard` in GLib's user state directory; the socket is the server's default,
  `server.sock` in the library. The server program is `hoard-server` beside the app's
  own executable: `/app/bin` in the Flatpak, `target/<profile>` under cargo, so
  `cargo run -p hoard-gnome` needs `cargo build -p hoard-server` first.
- **The process** (`server_process.rs`; the splitting and keeping of lines are
  `hoard-supervisor`'s, shared with the Windows app). A `gio::Subprocess` running `hoard-server serve
  --library <dir> --local-only`, with standard error piped. A child setup sets
  `PR_SET_PDEATHSIG` to SIGTERM (rustix), so the server stops if the app dies, even by
  SIGKILL; the main thread spawns it, which is the thread the signal follows. A line
  longer than 4096 bytes is cut there, on a character boundary, with "…" after it; no more
  of a line is held. Each line the server writes is passed on to the app's own standard error and the last 50 are
  kept, across restarts, for Copy Details, which copies the app's version, the server's
  (`hoard-server --version`, run each time), why the last start failed when the app
  knows more than the server said (a program that would not run, a core that could not
  be made, a server that was not ready in time), and those lines; About's Troubleshooting page
  shows the same. The pipe is read when it is ready, while the exit is waited for beside
  it. Its exit is reported as soon as it is seen, once what the pipe then holds is read
  (64 KiB at most, a pipe's capacity), with its status (none when a signal killed it) and
  how long it ran: a child of the server's that holds standard error open is not waited
  for.
- **The supervisor** (the crate `hoard-supervisor`, shared with the
  [Windows app](windows.md#starting-and-watching-the-server)). A state machine with no GTK
  and no processes:
  the app feeds it what happened and does what it answers. Its states are what the
  window draws: starting (the page shown once a second has passed), ready, could not
  start (with the reason), stopped, quitting. Its rules:
  - The first start, Try Again and Start Again are fresh starts: the count of exits in
    a row is zero.
  - On a fresh start, a server that exits, or cannot be run, before it answers could
    not start; the reason is its exit status's ([server.md](server.md)), and anything
    else is "Hoard's server could not start".
  - A server that exits after it answered, or while it is being started again, is an
    exit in a row: it is started again while the count is at most 3, and the fourth
    is "The Library Stopped". A run of 60 seconds before the exit resets the count.
  - A core that cannot be made (below) could not start too: the server is sent
    SIGTERM, and killed if it has not gone in 15 seconds. Try Again meanwhile is a
    fresh start drawn as starting at once, whose server runs once that one has exited.
  - A server whose core is not made five minutes after it was run (`ANSWER_DEADLINE`) is
    stopped in the same way, on a first start and on a restart, and the library could not
    start with "Hoard's server could not start"; Copy Details says the server was not
    ready. A restarted server stopped so is not an exit in a row.
  - No time limit runs while the server upgrades the library's database, which it says
    by two lines of its log ([server.md](server.md#migrations)): the wait in progress
    loses its deadline at the first, and five minutes run anew from the second (owner,
    2026-12-29). An upgrade has no limit of its own; the person can quit.
  - A starting page on screen stays when the server exits and is started again.
  - Quitting sends a running server SIGTERM and quits once it has exited; one still
    running after 15 seconds (it drains for up to 10, and 3 more for a job's step) is killed and the app quits. One
    still being run is told once it runs. With no server running it quits at once. An
    exit while quitting is not a failure. Before the server is told, an edit to an
    item's details that is on its way is waited for, two seconds at most
    ([gnome-screens.md](gnome-screens.md#saving); `pending.rs`, waited for in
    `quit_now`).
  - Try Again while a server runs does nothing. A result for an earlier server than
    the current one, which each start numbers, is ignored.
- **Making the core.** Once the server runs, a plain thread waits, every 100 ms, on a
  small runtime of its own (the core's `Core`), and gives up when that server exits. It
  first connects to the socket until the process that listens on it is the app's own
  server (`answers_as`: the peer's pid, `SO_PEERCRED` through gio, is the server's), so
  that another server holding the library is never asked and never taken for this one;
  from then it asks for `server_info` over the socket. The first time it answers, the
  same thread makes `HoardCore` with the reqwest client, `MemorySecretStore` (issue
  #72), the store directory and a client bound to the socket; the result crosses to the
  main loop over a oneshot channel, and the app logs the library's name and starts
  watching the core's shell: its states cross to the main loop over an unbounded channel
  and the window gives the sidebar the Inbox count and the collections. The core is
  made once: the threads share a locked slot for it, and the one holding the lock makes
  it if the slot is empty, so one `HoardCore` is made at a time on the store
  directory. After a restart only the wait runs, and the core's own connections come
  back by themselves ([core.md](core.md)). A core made after its server exited is kept;
  one that could not be made leaves the next start to try. A failure is kept for Copy
  Details only while its server is the one running.
- **Closing and quitting** (`application.rs`, `background.rs`, `progress.rs`). The
  window's close request, from its close button and Ctrl+W, first asks the question
  below when closing would quit (`on_close`: the library stopped or could not start, Run
  in Background off, or the system last said it refuses) and files are waiting or
  uploading; the window stays up under the question. Otherwise it keeps the window's
  size, hides the window and holds the application. With Run in Background off, or the
  library stopped or not started, it quits at once. Otherwise it asks the portal
  ([below](#background-permission)) with the stored Start at Login and then does what
  `on_close` says: hide (set the status line through `SetStatus`) when the system allows
  it or there is no portal, quit when it refuses. It goes by the library's state when
  the answer comes, so a library that fails after the window was closed and before the
  portal answered quits rather than stays. A launch that shows the window while the portal
  is being asked cancels the quit.
  Ctrl+W is the `win.close` action: with a dialog open it closes the top one with
  `AdwDialog::close`, as its close button does (an alert dialog gives its close
  response), not as Escape, which first leaves a subpage or a list of suggestions; with
  none it closes the window. Keys pressed in a dialog do not come up to the window (seen
  with libadwaita 1.10.0, 2026-12-23), so the application's accelerators do nothing
  there: the window gives each dialog it shows a shortcut controller with Ctrl+W, and
  Ctrl+Q, Ctrl+? and the others do nothing over a dialog. Keyboard Shortcuts and About
  each open once.
  The `app.quit` action, on Ctrl+Q and from Background Apps, is `quit`: with files
  waiting or uploading (`progress::quit_body`) it brings the window up if it is hidden
  and presents an `AdwAlertDialog` "Stop Adding Files?", "Keep Open" (default, and what
  closing it does) or the destructive "Stop and Close"; while it is open, closing the
  window does nothing and a second quit presents the window again. Stop and Close, or
  nothing unsent, runs `quit_now`: it hides the window, holds the application and lets
  the supervisor stop the server; the app quits when it says so. A launch while it stops
  does nothing: the window stays hidden. Once `quit_now` has begun, a further quit does
  nothing either: it asks no question, shows no window and writes nothing. Launching while the app is windowless presents
  the window and drops the hold.
- **Starting windowless.** `hoard-gnome --background` (the command the portal is given
  for starting at login) registers the application first. If another instance holds the
  name it exits 0 and changes nothing; otherwise it starts the library with no window,
  holds the application and sets the status line, and asks the portal. When the answer
  does not let it stay (`may_stay`: the system refuses, or Run in Background is off)
  and no window was shown meanwhile, it quits as a close would, stopping the library
  cleanly. A library that stops or cannot start with no window leaves Hoard in Background
  Apps, saying so. A later launch builds the window over the running library.
- **Preferences** (`preferences.rs`). An `AdwPreferencesDialog` the app keeps while it
  is open, so that the library's state (`Action::Draw`) and the portal's answers redraw
  it. Opening it asks the portal, so that a permission changed in Settings shows. Show
  Sensitive Items is the core's (`ShellModel::show_sensitive`) and is drawn from its
  state, unavailable from a press until a state says the value asked for; the app holds
  that, not the dialog. Flipping Run in Background stores it (turning it off also turns Start at Login
  off) and asks the portal again; flipping Start at Login stores it and asks, and turns it
  off again if the answer to that latest flip does not grant `autostart` and it is still
  on; an answer to an earlier flip changes nothing.

### Background permission

The app asks the Background portal (`RequestBackground`) at startup, again each time
its window is about to close, and each time Preferences opens. If background running is refused, closing the window stops
the server cleanly and quits the app instead of hiding it, and the preferences say that
background running is off
([decision 0010](../decisions/0010-quit-on-close-when-background-refused.md)).

- **Called over gio's D-Bus by hand** (`portal.rs`), not through ashpd (owner's choice,
  2026-12-10, [dependencies.md](dependencies.md)). The Request's `Response` signal is
  subscribed on its path (`/org/freedesktop/portal/desktop/request/<sender>/<token>`,
  the connection's unique name with `.` as `_`) before `RequestBackground` is called,
  so that a quick answer is not missed; the returned handle is subscribed too if it
  differs. The request carries a reason, `commandline` `hoard-gnome --background` and
  `autostart`; response 0 with `background` true is allowed, `background` false or
  response 1 is refused, and an error, any other response, or a `Response` that is not
  `(ua{sv})` is "no portal". So is a request not answered within 30 seconds, the bus and
  the call included; the portal's own dialog is left open. Requests are numbered, and
  only the latest one's answer is kept and shown (`Heard` in `background.rs`): an earlier
  one answered or given up on later changes nothing, though what waits on it, the
  windowless start or a close, goes on with the answer it got. `SetStatus` is called the same
  way and its errors only logged. The calls are tested against a fake portal on a private
  bus ([tooling.md](tooling.md#build-environment)).
- Every request passes the current "start windowless at login" setting as `autostart`.
  The portal rewrites the app's autostart entry on every granted request, so a request
  without it turns the setting off.
- While background running is refused, starting at login cannot work: the portal
  refuses autostart too.
- With no portal to answer (outside the Flatpak, a desktop without one, or a request
  that fails), background running counts as allowed, so Run in Background alone decides
  what closing the window does, and Start at Login is unavailable: only the portal
  writes the autostart entry (owner's choice, 2026-12-10, with `gnome-background`).
- The portal checks windowless instances 5 and 10 seconds after any change and kills
  any whose permission is off, with SIGKILL. Asking at close covers the usual case; if
  the user turns the permission off while the app is already windowless, the server is
  still killed, so it must tolerate an unexpected kill.

On GNOME the portal grants the permission without a prompt when it has never been set,
and stores the grant; it shows a dialog only when the stored permission is "ask". The
user turns it off with the app's background switch in Settings → Apps.

The kill and the timings come from xdg-desktop-portal's `background.c`, read on
2026-12-06; the refusal itself was observed (below).

### Observed on the owner's desktop

On 2026-12-06 a throwaway Flatpak (a GTK4/libadwaita app in Python supervising a child
HTTP listener, `org.gnome.Platform//51`) was run on Bazzite 45 with GNOME Shell 51.1:

| Question | Observed |
|---|---|
| Does a windowless app supervising a child appear in Background Apps? | Yes, once its window was closed |
| Does the close button there stop the app and the child? | Yes. The Shell activated the app's `quit` action (not a kill); the app sent SIGTERM to the child, which exited; no instance or listener remained |
| Does launching again while windowless reattach? | Yes. The launch was handed to the running instance, which logged a second `activate` and showed its window again; no second primary instance started |
| Can another device reach the child's port over Tailscale? | Yes. A phone on the tailnet reached port 47800 while the app was windowless. `tailscale0` has no firewall zone of its own and falls to Bazzite's default `FedoraWorkstation` zone, which admits TCP 1025–65535 on every interface in it |
| What happens when the permission is refused? | No prompt in either run. With the permission never set, the portal replied `response=0, background: true` at once and stored "yes"; with it set to "no" (by `flatpak permission-set`), it replied `response=1, background: false`. In the refused run the instance never appeared in Background Apps: after its window closed, app and child were both gone, and neither logged the SIGTERM or SIGINT it handles. By the portal source this is the SIGKILL of the check 5–10 seconds after the window closed |

On 2026-12-23 the owner saw Start at Login work in Hoard's own Flatpak (issue #8).

Not observed: the exact time of the kill, what the Settings switch writes, and changing
the permission while the app runs.

## Sharing in the app

`sharing.rs` holds the rules without GTK. `Known` is what the app knows of sharing, for
Preferences' row, the Background Apps line and the dialog: whether it is on, the
addresses, and why it could not be turned on again at start. It changes with the library
becoming ready or going away, with the answer to the reopen at start, with the states the
dialog's listener is told while the library is ready, and with the dialog closing, which
takes the model's present state (a state told but not yet handled is not lost) and forgets
the start-up failure. A reopen answered after a newer settled state was told takes the
model's present state instead; one of a library that has gone changes nothing. A flip
answered after the dialog closed is taken from the command's result, since no more states
are told.

While the library is stopped or could not start (`sharing::available`), an open dialog is
closed and the `app.share` action is disabled, which takes away the menu's item and
Preferences' row. A restart is a start, so an automatic one leaves the dialog open.

The dialog (`share_dialog.rs`) draws the states its listener is told, after the model's
state at the moment it opens. A command's result only stores the switch and ends the
flip: `Flip` keeps what the person asked for until a settled told state agrees with the
answer, one is told after it, or one told since the flip already had what was asked, so
the switch does not jump back and does not stay waiting. The Address rows are
rebuilt only when they differ (`Rows`), which keeps the focus in one while a code is
renewed.

## Connecting

- The app talks to its bundled server over a local socket and is trusted as owner.
- "Share With Other Devices" opens the server to the network and shows the pairing QR
  ([interaction.md](interaction.md#sharing-and-adding-a-device)). The server is always
  started `--local-only`; the app remembers the switch and, when it is on, opens the
  listener through the API each time the library becomes ready, so that a port in use
  leaves the library running locally (owner's choice, 2026-12-10, with
  `gnome-share-dialog`; [server.md](server.md#listening)).
- From M3 the app also pairs with other libraries, over HTTP as a device
  ([gnome-screens.md](gnome-screens.md#libraries), designed and not built). The
  bundled library is always the first in its list and is never forgotten. The core
  is then made when the app starts, not when the bundled server first answers
  ([core.md](core.md#libraries-on-gnome)), so paired libraries do not wait for it;
  [The bundled server's lifetime](#the-bundled-servers-lifetime) describes M2's order,
  which `vm-libraries-desktop` changes. Their
  [tokens](#tokens) and [the links that pair them](#pairing-links) are below.

## Tokens

Designed by `design-gnome-libraries` on 2026-12-30, and **not built** (issue #72). A
paired library's device token is kept with **libsecret**, through the `libsecret`
crate's bindings to the library the GNOME runtime ships (owner's choice, 2026-12-30,
[decision 0210](../decisions/0210-the-gnome-app-keeps-device-tokens-with-libsecret.md),
[dependencies.md](dependencies.md)). `KeyringSecretStore` in `hoard-gnome` implements
the core's `SecretStore` ([core.md](core.md#platform-seams)).

- **One item per paired library**, under a schema named for the application ID, with
  one attribute, `key`, holding the core's key for that library
  (`pairing::token_key(id)`), and the label "Hoard device token". The library on this
  computer has none: it is reached over the local socket.
- **Inside the Flatpak** libsecret keeps the items in a file of the app's own, which
  it encrypts with a secret the Secret portal gives it; the manifest gains no
  permission, and no other sandboxed app reads the file. Outside a sandbox it uses
  the session's Secret Service, where any program of the user's can read an item.
  **This is what libsecret's documentation says and nobody has run it here**:
  `gnome-token-store` shows first that a token written in the installed Flatpak is
  read back after the app and the session are started again, and brings the result to
  the owner if it is not (oo7's maintainers report the opposite of an older
  libsecret).
- **The calls block**, so the store is called on the core's threads and never on the
  main loop. The core never calls a store with the libraries' state locked, and
  reads it only after the core is made ([core.md](core.md#libraries-on-gnome)), so a
  keyring that is slow holds up nothing else. A read never raises a prompt of the
  keyring's by itself at start: a locked keyring is the store's failure, and Try
  Again on [its page](gnome-screens.md#a-paired-librarys-states) is what may prompt.
- **A store that cannot be read is not a token that is missing.** A locked keyring, a
  portal that does not answer and a refused prompt are told to the core as the
  store's failure, and the library shows
  [Unlock Your Keyring](gnome-screens.md#a-paired-librarys-states); only a store that
  answers with no item makes a library need pairing again
  ([core.md](core.md#libraries-on-gnome)). **Whether libsecret tells the two apart
  is not confirmed**: a lookup in a locked keyring may answer as if there were no
  item. `gnome-token-store` shows which, and `KeyringSecretStore` tells "there, and
  locked" from "no item" by whatever that takes (searching for the item before
  reading its secret, say).
- **The tokens stay on this computer.** They are in no backup the app makes and no
  setting. Uninstalling the Flatpak with its data removes them; the libraries still
  list the device until someone removes it there.
- **The development copy** has its own application ID, so its schema and its items
  are its own: it never reads or replaces the installed app's tokens. Where it runs
  with no Secret Service in reach (the session's container), a paired library there
  shows Unlock Your Keyring; whether it reaches one is seen when it is built.
- **Building and testing.** The crate needs libsecret's development files where the
  workspace is built (`libsecret-1-dev` in CI's check job and in the development
  container; the Flatpak SDK has them). `KeyringSecretStore`'s tests run against a
  stand-in Secret Service on a private session bus, as the Background portal's do
  against a fake portal, and need no keyring of the machine's.

## Pairing links

Designed by `design-gnome-libraries` on 2026-12-30, and **not built**. A pairing link
is `hoard://pair?…`
([decision 0036](../decisions/0036-pairing-links-use-the-apps-own-scheme.md)).

- **The desktop file claims the scheme**: `MimeType=x-scheme-handler/hoard;` and
  `Exec=hoard-gnome %u`. Flatpak exports the file, so the desktop offers Hoard for
  such a link with no permission added.
- **The application takes it as a file to open** (`G_APPLICATION_HANDLES_OPEN`). A
  second launch hands the link to the instance that runs, as GApplication does for
  any launch, and that instance shows its window
  ([The bundled server's lifetime](#the-bundled-servers-lifetime)) and opens
  [pairing](gnome-screens.md#pairing-with-a-library).
- **Only `hoard://pair` is taken.** Any other address of the scheme, and more than one
  at once, shows the window and does nothing else. The address is handed to the core
  as text; the app reads none of it, and one the core cannot read is said in the
  pairing dialog.
- The player's own `hoard://N` addresses ([Video and audio](#video-and-audio)) never
  leave the process and never reach this handler.
- Another program can claim the scheme too, and the desktop then asks which to use;
  the decision above accepts that for a code that works once.
- **The network changing** (`GNetworkMonitor::network-changed`) is told to the core
  (`network_changed()`), which chooses each paired library's address again. A desktop
  holds no address back: there is no permission to wait for.
- A link that starts Hoard does not wait for the library on this computer: pairing
  needs only the core.

## Async

The core owns a tokio runtime off the main thread. Results and state updates cross to
the GLib main loop over channels. Core futures are never spawned on the GLib context.
Awaiting a core command's future on the main loop (`glib::spawn_future_local`, as the
Share dialog does with `SharingModel::set_sharing`) only waits: the work runs on the
core's runtime inside `Core::run`. A listener the core calls on its own thread sends over
an unbounded channel to a loop on the main loop.

## Settings

The app's own settings are a GLib key file, `hoard/settings.ini` in GLib's user config
directory (inside the Flatpak `~/.var/app/dev.beaw.Hoard/config/hoard/settings.ini`),
not GSettings: no schema to install or compile, and the same file under cargo, in tests
and in the Flatpak (owner's choice, 2026-12-10, with `gnome-window`). The window's size
is written when the window closes or the app quits (Ctrl+Q, the close button, Ctrl+W); a width or height
under the window's minimum (360 × 294) in the file is taken as the default. It is read
once at start, at most 64 KiB of it and only if it is a regular file; a file that cannot be read or parsed, or is over 64 KiB, gives the
defaults, and a width or height over 32768 is taken as the default. It is written at
each change through `glib::KeyFile::save_to_file`: a temporary file, its data synced (except the
very first write, when no file existed), renamed over the old one. Each write starts from the key file as loaded, so a group or
key this build does not know is kept (issue #139, owner, 2026-12-11). What the core keeps per
library (`kept.json`, [core.md](core.md)) is the core's, not here.

| Group | Key | Is |
|---|---|---|
| `window` | `width`, `height` | The window's last unmaximised size, in application pixels |
| `window` | `maximized` | Whether it was maximised |
| `background` | `run-in-background` | Run in Background, on in a new install |
| `background` | `start-at-login` | Start at Login, off in a new install. Turned off when it is switched on and the portal does not grant autostart, and when Run in Background is turned off; a later refusal leaves it as stored |
| `view` | `tile-size` | The tile size of every grid: `small`, `medium`, `large` or `extra-large`; a missing or unknown value is `medium`. Written at each change, read at start |
| `selection` | `details` | Whether the details of a selection are shown while items are selected, as the pane or the sheet: off in a new install; written at each change (the action bar's Details button, F9, Ctrl+T, the sheet dragged down), read when the app starts |
| `viewer` | `details` | Whether the viewer's details are open, as the pane or the sheet: off in a new install; written at each change (the header's button, F9, the sheet dragged down, Escape, Alt+Enter on a tile), read when the app starts |
| `viewer` | `scroll-wheel` | What the scroll wheel does in the viewer, Preferences' Scroll Wheel: `items` (Previous and Next) or `zoom`; a missing or unknown value is `items`. Written at each change, read when the app starts |
| `playback` | `repeat` | The playback menu's Repeat: off in a new install; written at each change, read when the app starts |
| `slideshow` | `interval`, `shuffle`, `repeat`, `transition`, `item-sound`, `longest` | Designed by `design-gnome-slideshow-playing`, not built: what [Slideshow Options](gnome-screens.md#slideshow-options) holds for an unsaved slideshow, but its soundtrack, which the core keeps for each library ([core.md](core.md#a-slideshow)). `interval` in seconds, 1 to 600, default 5; `shuffle`, off; `repeat`, on; `transition`, `none`, `crossfade` or `slide`, default `crossfade`; `item-sound`, on; `longest` in seconds, 0 for no limit, 30, 60 or 300, default 0. A missing, unknown or out-of-range value is its default. Written at each change, read when a show starts |
| `devel` | `item` | The development copy's only: the id of the item open in the viewer when it quit, removed when none was; it reopens that item when the library is ready |
| `sharing` | `on` | Whether Share on the Network was left on: the app opens the listener when the library is ready. Off in a new install; set to the result of each flip of the switch, so a port in use stores off; a failed reopen at start leaves it as stored |

Each group is read on its own: a missing or unparsable key gives its default whatever
the other groups hold. Writing one group keeps the others.

## Resources

What the app bundles (its icons and `style.css`, which libadwaita loads by itself from
the base path) is one GResource, compiled by `build.rs` with
glib-build-tools from `crates/hoard-gnome/resources/resources.gresource.xml` and
registered at start. Its base path is the application's, `/dev/beaw/Hoard`, so the
icons under `/dev/beaw/Hoard/icons/scalable/actions/` are found by the icon theme with
no code (owner's choice, 2026-12-10, with `gnome-window`). `glib-compile-resources` is
in the dev container, CI's image and the GNOME SDK.

## Development copy

A second build of the app that runs beside the owner's installed Flatpak, holds only
test libraries, and shows a session's change on the owner's desktop within about a
minute ([decision 0078](../decisions/0078-a-development-copy-of-the-gnome-app.md)). It
is for quick iterations and the owner's feedback. **It is never evidence that something
works: CI's Flatpak is the check.** How a session runs it is in
[tooling.md](tooling.md#the-development-copy).

**The dev profile** (`profile.rs`). A cargo feature `devel` on `hoard-gnome`
chooses it at build time (owner's choice, 2026-12-17). The code reads it with
`cfg!(feature = "devel")`, not `#[cfg]`, so CI compiles both profiles. Built without
the feature, the app is unchanged. With it:

- The app id is `dev.beaw.Hoard.Devel`, so it runs beside the Flatpak instead of raising
  the Flatpak's window.
- Its folders are `hoard-devel` where the app's are `hoard`: the library, the store, the
  settings and the originals' cache, in the same GLib user directories.
- The resource base path stays `/dev/beaw/Hoard`, set by hand: libadwaita derives it
  from the app id, and under `/dev/beaw/Hoard/Devel` it would find neither the icons nor
  `style.css`.
- The window has libadwaita's `devel` style class, the striped header bar GNOME uses for
  development builds.
- It never runs in the background (owner's choice, 2026-12-17): it never calls the
  Background portal, closing its window stops its server and quits, and Preferences
  shows Run in Background and Start at Login off and insensitive. It has no
  `--background` option. Outside the Flatpak the code would still ask the portal, and
  an autostart entry for a cargo build is not wanted, whether or not a portal answers.
- It has no icon or desktop file of its own. Its About dialog names the app's icon,
  `dev.beaw.Hoard`, which shows where the app's Flatpak is installed (the session
  container's `XDG_DATA_DIRS` includes the Flatpak exports); the shell shows no icon
  for its window.

**The seed** (`crates/hoard-dev/src/seed.rs`). `hoard-dev seed --socket
<library>/server.sock` fills the library behind a running server with generated media:
36 pictures (PNG and JPEG, eight sizes and shapes from a 64 × 64 one to a 4000 × 3000
one and a 3000 × 1000 panorama) and 6 videos (three H.264 in MP4, three VP9 in WebM),
made with `ffmpeg`, each with tags by what it is (`Landscape`, `Portrait`, `Square`,
`Panorama`, `Tiny`, `Large`, `Video`, `Favourite`, `Café au lait`, `Night sky`) and in
the collections `Trips` (with `Summer` in it), `Studies` and `Videos`, plus an empty one,
`Empty`. They are added through the server's API as any client adds them. The seed is
always the same set: no seed number, no counts. A library that is not empty (an item
seen or in the Trash or still processing, a tag, a collection) is refused; `--reset`
first empties it through the API. It turns on the owner's right to see sensitive items
and this device's opt-in, and puts both back as they were when it ends, errors and Ctrl-C
included (a panic is not covered), each put back on its own so that one failing does
not skip the other. It waits for the event stream to connect, then for every item still
processing to be ready, reading `GET /api/items/processing` again after every update the
stream gives; then it moves every item to the Trash, empties it and
waits for the `purge` job's `Succeeded` event, then deletes every collection and tag.
So that it cannot touch the owner's own library, `seed` takes only `--socket`, never
`--server`, and refuses a socket that does not exist (no server is running) and one
whose resolved path (symbolic links and `..` followed, the file's name included) has no
`hoard-devel` folder above the file. That guard stops mistakes, not a link or hard link
made to fool it. The seed prints `{"items", "tags", "collections"}` when done, counting
only the items its commits made or matched in view, and does not wait for thumbnails.

**The run command** (`xtask/src/gnome_dev.rs`). `cargo xtask gnome-dev` builds `hoard-gnome`
with `devel` and `hoard-server`, asks the running development copy to quit through its
`quit` action, so it stops its server cleanly and saves where it was, waits until the
copy has exited and its app id has left the session bus, and only then starts the new
build, detached from the session, its output going to a log file in its state folder.
A build started earlier would find the old copy still on the bus, hand it the launch
and exit, and the owner would see the old code. When the copy does not exit within the
command's time limit (it asks "Stop Adding Files?" while files are on their way, and
Keep Open is its default), the command says so and starts nothing. A session runs it
after each change it wants the owner to see; nothing watches the source for changes.
The build is cargo's `dev` profile: an incremental build of `hoard-gnome` took about
10 s, inside the loop's minute.

- `--fresh` removes the `hoard-devel` folders while no copy runs, before the start.
  Worktrees differ in their migrations, so a server older than the library's database
  cannot open it, and `seed --reset`, which needs a running server, cannot help; a
  fresh library is the way out, seeded again.
- It reopens where it was. Like the app, it keeps the window's size and the place and
  first tile shown ([Last shown](#grid)); the development copy also reopens the item
  that was open in the viewer.
- It loads `style.css` from the source folder (`crates/hoard-gnome/resources/`, a path
  compiled in) over the bundled one, and loads it again when a file monitor says it
  changed, so a rule added or changed shows without a rebuild. A rule removed from the
  file stays until the next build, because libadwaita still loads the bundled copy
  under it (`live_style.rs`). Nothing else reloads: the interface is built in Rust, and moving it into
  layout files is a rewrite nobody asked for.

## Images

- Full-size pictures in the viewer and thumbnails in the grid are both decoded with
  `gdk::Texture::from_bytes`, off the main thread (owner's choice, 2026-12-13, with
  `gnome-viewer`). Inside the GNOME 51 Flatpak, GTK decodes PNG, JPEG and TIFF itself
  and hands the other formats to gdk-pixbuf, which decodes through glycin's sandboxed
  loaders. Every picture format of the [set](server.md#formats) shows: the runtime's
  glycin 2.2.6 has loaders for JPEG, PNG, GIF, WebP and AVIF, and for HEIF, JPEG XL,
  TIFF, BMP and SVG besides (listed in the installed Flatpak, 2026-12-16), which the
  app is never sent, since the library converts them. Measured on 2026-12-10 for a 256 × 192 AVIF in
  the installed app: 167 ms for the first, which spawns the loader, 2.6 ms for each
  after it. Under cargo in the dev container, only the formats the container's
  gdk-pixbuf has loaders for show.
- The viewer fetches the file with the loader's own HTTP client and runtime
  (`Thumbnails::fetch`: over the library's socket, the core's 30 s timeout, cancelled by
  dropping the task), and decodes it on `gio::spawn_blocking` (`viewer/file.rs`). An
  answer for an item no longer shown is dropped by a counter. A sound's cover is fetched
  and decoded the same way, and its task is aborted when the item is left; it is drawn
  through a paintable of the size shown, which the `GtkPicture` takes as its own.
- Copy and the two Open in Another App entries need the file itself, on disk:
  `originals.rs` streams the shown file to
  `<user cache dir>/hoard/originals/<item id>/<file name>`, and a converted item's
  original to `<item id>/original/<file name>`, with `HttpClient::open` on the same client
  and runtime (`Thumbnails::download`), through a `.part-<n>` name of its own, renamed
  when complete and the size the file has, once per file a session; the directory is removed when the app quits and
  when it starts. In the Flatpak that is the app's own cache, which needs no permission.
  The clipboard takes a `GdkTexture` (decoded off the main thread) and a `GdkFileList`,
  and Open in Another App is `gtk::FileLauncher` with `always-ask`, which is the OpenURI
  portal's app chooser ([gnome-screens.md](gnome-screens.md#the-tiles-menu)).
- An animation (the set's GIF and animated WebP) plays in the viewer through `libglycin`,
  glycin's own C library, and its GTK 4 half, by their Rust bindings (`viewer/animation.rs`;
  owner's choice, 2026-12-24, [dependencies.md](dependencies.md)). glycin decodes a frame at
  a time in its sandboxed loader process and goes back to the first after the last by
  itself, so every animation repeats for as long as it is shown, whatever its own count of
  loops says. The next frame is asked for while one is showing, and a frame's time counts
  from when it was shown, so a late one does not make those after it race. A delay of 10 ms
  or less is 100 ms, as in browsers. A new frame keeps the zoom and pan.
- With the desktop's Reduced Motion on (`gtk-interface-reduced-motion`), the frame task
  starts paused on the first frame. It is read when the animation is opened, not followed
  while it is open. The play glyph over a paused animation is a `GtkImage` in the
  media's overlay that takes no pointer
  ([gnome-screens.md](gnome-screens.md#the-viewer)).
- The frame task runs on the main loop and holds the page weakly. It is aborted, and the
  loader process with it, when the item is left, the viewer closed, the item trashed or the
  window hidden, and in all four a fetch still on its way is dropped; while the window is
  hidden an animation's file is not fetched, and a window shown again fetches it and plays
  it anew.
- Where the first frame cannot be had, the file is decoded as a still picture, and where
  that fails too the page is Can't Show This Image. A later frame that fails leaves the last
  one on screen.
- Some lossy animated WebPs ghost, where one frame shows through the next: the runtime's
  WebP loader uses image-webp 0.2.4, and 0.2.5 fixes it.
- Seen on 2026-12-24 in the dev container (glycin 2.2.1): a GIF and an animated WebP
  playing under headless Weston; after stepping through a dozen animations and closing the
  viewer, no more loader processes than the still pictures' own.

## Video and audio

GStreamer's GstPlay, through the gstreamer-play crate, with the runtime's
`gtk4paintablesink` as the video sink. The media come from a source element of the
app's own, registered in the process for `hoard://` addresses. It reads the file through
the core's HTTP client (the thumbnails' client, over the library's socket for the
bundled library and, from M3, over TCP for a paired one), with Range requests that carry the
device token when there is one
([decision 0065](../decisions/0065-gnome-playback-reads-through-the-apps-own-source.md)).
Player controls are built in the app. Codecs come from the GNOME runtime and its
automatically installed codecs extension, which between them decode every video and
sound of the [set](server.md#formats) (`dav1ddec`, `vp8dec`, `vp9dec`, `avdec_h264`,
`avdec_h265`, `opusdec`, `vorbisdec`, `flacdec`, `avdec_aac`, `mpg123audiodec`, listed
in the installed Flatpak with GStreamer 1.28.6, 2026-12-16). Under cargo, the dev container needs
GStreamer's development packages and `gstreamer1.0-gtk4` for the sink.

Built (`crates/hoard-gnome/src/viewer/`, with `gnome-playback`, 2026-12-15):

- **The source** (`source.rs`): `HoardSrc`, a `BaseSrc` and the `hoard` URI handler,
  registered as `hoardsrc` at rank primary in `main`, after `gst::init`. A `hoard://N`
  address is a key into a registry of what to read (the request, the size, the
  thumbnails' `HttpClient` and the core's runtime, from `Thumbnails::source`); the
  player's `Registered` removes it when dropped. `fill` runs on GStreamer's streaming
  thread and waits on a condition variable fed by a task on the core's runtime, which
  holds the shared state weakly (the state holds the task), and the element's dispose
  drops a response left open. One response (`Range: bytes=N-`) serves the reads, read
  at most one chunk past what was asked for: a read of bytes already arrived, or up to
  256 KiB ahead of them, is served from it, reading forward and discarding the skipped
  bytes; a read behind it or further ahead drops it and opens one there. `unlock` and
  `stop` end a wait; a status other than 206 (or 200 from offset 0), a 206 whose
  `Content-Range` starts elsewhere than asked, a body that ends short or a failed read
  is a `ResourceError::Read` with the reason, its details named `hoard-read-failed`, with
  a field `reason` naming which of the viewer's failures it is (`shown::FileFailure`). A
  response that has served reads and then fails is opened again once at the same
  offset, since a server may drop one left idle while paused; one that fails before
  serving anything is not.
- **The player** (`player.rs`): GstPlay with `gtk4paintablesink` made by name, its
  `paintable` in a `GtkPicture`. The adapter's signals cross to the page over a
  channel. GstPlay gives every error its own domain, so a read failure is told apart
  by the details GstPlay passes on, and a missing decoder by the `missing-plugin`
  element message on the pipeline's bus (playbin3 only warns, and plays any stream it
  can). Tracks are chosen by stream id (`set_audio_track_id`, GStreamer 1.26), since
  GstPlay's indices count all the file's streams. Subtitles start off. The first
  frame is the paintable's first `invalidate-contents`. Dropping the player sets the
  pipeline to `Null` and drops GstPlay on a `gio::spawn_blocking` thread, not the main
  one: the sink's state change from Null to Ready, which GstPlay's thread may be in,
  waits for the main thread (`invoke_on_main_thread` in gst-plugins-rs's
  `video/gtk4`), and setting the state or GstPlay's dispose, which joins its thread,
  would wait for that in turn; its changes towards Null do not wait (read from its
  source, 2026-12-15). Stepping through items as fast as the keys come neither hangs
  nor leaves a GstPlay thread behind (seen under Weston, 2026-12-15). The codec a
  Can't Play page names comes from the stream's caps through a table
  (`playback::codec_name`: `video/x-av1` is AV1, `audio/mpeg` version 1 is MP3, …);
  GStreamer's descriptions are translated and are not used. A video file whose streams
  turn out to hold no video is shown with the sound's page.
- **Stopping:** moving to another item drops the player before the next starts;
  leaving the viewer drops the page and its player; `Window::hide`, which closing the
  window reaches whether or not the app stays in the background, stops it. A window
  shown again plays the item from the start; a player starts only while the window is
  visible.
- **Without a sound device:** a debug build plays to the sink that `HOARD_AUDIO_SINK`
  describes (`fakesink sync=true` under headless Weston). GstPlay does not read
  `GST_AUDIO_SINK`.

### In a slideshow

Designed by `design-gnome-slideshow-playing` on 2026-12-29 and **not built**
([gnome-screens.md](gnome-screens.md#the-slideshows-page)); what has not been seen
is listed [there](gnome-screens.md#not-confirmed).

- **Two players.** A slide that is a video or a sound has a player as the viewer's
  is made (`player.rs`), one at a time. The soundtrack has a second GstPlay of its
  own with no video sink, reading through the same `hoard://` source. Each track of
  the soundtrack is a new address on that player; the player is kept for the life of
  the page and dropped as the viewer's is.
- **One volume.** The page holds the volume and the mute, and sets each player's
  from them: the slide's at the volume, the soundtrack's at the volume times its
  level, which is 1, or 0.2 while a slide's own sound is heard. A fade moves the
  level in steps of a GLib timeout. Whether a slide has sound is the player's
  report of its audio streams.
- **The stack.** A `GtkStack` of two children, each a `GtkPicture` or the sound's
  page. The incoming child is filled while hidden (a picture decoded as the viewer
  decodes, [Images](#images); a video opened and paused; an animation at its first
  frame, its frame task not yet started), then made the visible child, which runs
  the transition.
- **An animation's loop.** The frame task that plays it ([Images](#images)) reports
  each return to the first frame; the page ends the slide at the first such return
  after the interval.
- **The viewer beneath.** A show pushed over the viewer stops the viewer's player
  and its animation's task as moving to another item does; the viewer plays its item
  from the start when it is shown again.
- **Awake.** `GtkApplication::inhibit` with `IDLE` and the window, while the show
  plays; the cookie is given back on pause, on a state page and with the page.
- **What is tested without GTK:** the rule for what the Escape key, a click and F5
  do on each page, and the level's arithmetic, as files of their own beside
  `chrome.rs`. The sequence and the timing rule are the core's
  ([core.md](core.md#a-slideshow)).

### In a layout

Designed by `design-gnome-slideshow-layouts` on 2026-12-29 and **not built**
([gnome-screens.md](gnome-screens.md#layouts)); what has not been seen is listed
[there](gnome-screens.md#not-confirmed).

- **One widget lays the views out.** The page's content is a widget of the app's
  own that holds a child for each view and gives each its rectangle from the
  layout's tree and the page's size: tiles first, then overlays over their tile or
  the whole, in order. Nested `GtkPaned` are not used: an overlay has no place in
  them, and their handles are wanted in Edit Layout alone. The dividers and the
  frames of Edit Layout are children of the same widget, there only in the mode.
- **A view is the stack of one view**, as [In a slideshow](#in-a-slideshow) says:
  two children and the transition. An overlay's has the widget `opacity` of its
  view. Fit and Fill are `GtkPicture`'s `content-fit`, contain and cover, in a show of
  several views; one view keeps the rule of one.
- **A player for each view that plays.** A view makes a GstPlay when its slide is a
  video or a sound and drops it when the slide after is neither, so a layout of
  pictures holds none. A turn from one video to another holds two for its length, as with one view.
- **One volume.** Each view's player is at the page's volume, or muted while its
  view's Play Item Sound is off. The soundtrack's level is 0.2 while any view's
  player that is not muted reports sound, and 1 otherwise.
- **The screen is kept awake** while any view plays, as for one.
- **Edit Layout** changes the core's layout through its commands and draws what the
  core answers; a divider's drag is drawn at once and told to the core when it
  ends.

## Grid

A `GtkGridView` over a sparse list model. Measured in a spike to hold at 100k and 1M
items with 256 px textures at scale 1; 512 px textures cost frames when scrolling fast,
and HiDPI was not measured ([below](#grid-measured-on-the-owners-desktop)). Built by
`gnome-grid` for All and the Inbox and by `gnome-places` for collections, tags and the
Tags top level (`crates/hoard-gnome/src/grid/`).

- **Model** (`grid/model.rs`). `GridListModel`, a `gio::ListModel` whose size is the
  grid's tile count, the children and the items once both are counted, 0 before
  ([decision 0014](../decisions/0014-grid-fetched-by-position.md)). `item(position)`
  makes a small `TileObject` holding its core position and the core's `Tile`, read with
  `GridModel::tiles(position, 1)`; the model keeps only weak references, by list
  position, so
  a position gives the same object while GTK holds it and nothing otherwise. The table
  is pruned of dead references when it has doubled since the last prune (64 at the
  least), which keeps its cost amortised however many objects are made. The grid's
  states cross from the core's listener to the main loop over an unbounded channel; on
  each, a changed count of items is told as `items-changed` at the end, a changed count
  of children as one `items-changed` of the whole list (the table cleared), and a risen
  `tiles_version` reads the live objects' tiles again, in runs of positions no more than
  64 apart, and an object whose tile differs says `changed` to the tile bound to it.
- **Places, folder tiles and fillers.** Every place but the collections' top level is a
  grid over `HoardCore::grid(place, ..)`, which the window makes and
  keeps (a visit holds its model). A child comes first as a folder tile: the same
  square, its icon, its name on one line and "86 items" in the well
  (`grid/tile.rs`, `layout::folder_icon`, `folder_count`). The items begin on a new
  row because the list holds filler positions after the children, up to the end of
  their row: `model::Spaced { children, pad, items }` with `pad = (k − C mod k) mod
  k`, whose `slot`, `to_list` and `core_range` map the list's positions to the core's
  one space and back. The core's positions are what the shell keeps, what
  `GridModel::show`, the thumbnails and the tile objects use; the list's are GTK's and
  the weak table's keys. `set_columns` changes only the pad, as one `items-changed`
  at the children's end, forgetting the fillers' keys and shifting those past them
  (`WeakTable::shift`), so a resize keeps the items on their row and the tile at the
  top in view. A filler hides its well, takes no pointer (`can-target` off) and its
  `GtkListItem` is not focusable, activatable or selectable. GTK 4.24.1 leaves the
  focus where it is when an arrow's, Page Up's or Page Down's step lands on one: the
  view's capture-phase key controller takes those steps over the fillers
  (`Spaced::across_filler`: along a row to the first item or the last folder; down or
  up by the same step again, to the tile below or above them). With no items there are
  no fillers. A click of the primary or the middle button (the tile's
  `GtkGestureClick`, on release, one press) and the view's `activate`
  (Enter) both call `GridPage::open`, which opens a folder through the window and
  an item as the viewer (`GridModel::open`, handed to the window by `PageEvents::open_item`,
  which pushes `viewer::ViewerPage`); a page ignores both for `gtk-double-click-time`
  after it was made, so a double-click on a folder goes one level deeper, not two.
- **No blank frame between grids.** A page made to replace another is given that page's
  width (`GridPage::new`'s `width`, from `GridPage::width`) and lays itself out from it
  at once (`lay_out_at`), so its first frame is drawn at opacity 1; the real width
  follows and corrects it. A page made with no width (the first at start) stays at
  opacity 0 until `lay_out` has the real one.
- **The row above the grid** (`grid/place_row.rs`). In a collection, a tag and at
  Tags, once the place is read (its name known), a `PlaceRow` 44 px high holds the
  path bar and the count, and in the Trash, which has no path, the count at its start
  (`navigation::count_leads`); it stays over the place's status pages. The path bar is a
  widget of the app's own that places its children by hand: a flat button per part
  with `go-next-symbolic` between, the place shown as a bold label, and when the
  path is wider than its room the leading parts folded into a "…" `GtkMenuButton`
  (`navigation::fold`; its menu's items are `win.go-to-path` with the part's index,
  made as the menu opens, `GtkMenuButton`'s create-popup function, not during the
  allocation). The row is laid out from the right in a right-to-left language.
  The count (`navigation::count_text`) leaves when it and the path do not both fit
  (`fits`); under 700 sp, the window's breakpoint, it gives the items alone.
- **Showing.** The page (`grid/view.rs`, `GridPage`) works out the tiles on screen from
  the vertical adjustment, the columns and a row's height, and calls
  `GridModel::show(first, count)` whenever that range changes, with the core's
  positions (fillers left out), so the core reads their pages first; the thumbnails'
  loader is given the same range.
- **Selection** (`grid/selection.rs`). The view's model is `GridSelection`, a
  `GtkSelectionModel` of the app's own over the `GridListModel`, which never asks it for
  items and holds no selection itself: it answers GTK from the selection the core's grid
  holds ([decision 0109](../decisions/0109-the-cores-grid-holds-the-selection.md)),
  positions mapped by `Spaced`. Not `GtkMultiSelection`, which fetches and keeps every
  item whose selection changes
  ([decision 0015](../decisions/0015-grid-own-selection-model.md)). GTK changes the
  selection through it by the rubber band alone, which adds whatever the
  modifier: every `GtkListItem` has `selectable` off, and the tile's clicks
  (`tile::click`) and the page's key handler (`view::selection_key`) call the core's
  grid themselves. `GridPage::follow_selection` is the one place that shows a change: at
  each state of the grid, and at once after a call of the page's own. It says
  `selection-changed` when the selection's version or, while selecting, the tiles' has
  changed, and sets the class `selecting` on the view, by which the CSS shows the marks.
  The rubber band (`enable-rubberband`) is on only for someone who may select, where
  there can be items; a `GtkGestureDrag` on each tile claims a pointer's drag begun on it, so that
  none begins there. What GTK swept is narrowed by `selection::takes`, a function of the
  band's rectangle, one tile's place and a position, to the tiles the band covers a fifth
  of on each axis ([gnome-screens.md](gnome-screens.md#pointer-and-keys-while-selecting)).
  The same function tints them as the band goes, in a tick callback that runs from
  the pointer's first movement with the button down until the band is gone. The window's `Content::refresh_selecting` swaps the content header
  for `selection_header.rs`'s.
- **Columns.** `max-columns` is kept at what fits, recomputed on resize: the fewest
  columns that keep a tile at or under the chosen size
  ([gnome-screens.md](gnome-screens.md#tiles), `grid/layout.rs`), and `min-columns` is 1.
  The width is read in an idle after the horizontal adjustment's page size changes, so
  the property is not set during an allocation. Beside the details of a selection the
  columns and the margin are those of the width without them, the details'
  `AdwOverlaySplitView`'s, and only the tiles' side is of the width that is left
  (`layout::fit`, [decision
  0216](../decisions/0216-the-details-of-a-selection-shrink-the-grid-and-move-no-tile.md)).
  While the page is shown a handler after the frame clock's `layout` phase lays it out
  again in the same frame when the grid's width changed, and when only the details did
  that it sets the scroll so that the row at the top stays by the same part of it
  (`keep_anchor`), or so that a
  tile the focus was put on meanwhile is in view, and it stops a fling as the details
  begin to slide. The grid's margin is CSS padding on the
  grid view, 12 px under a 500 px wide content and 18 px otherwise, and the gaps are its
  `border-spacing`, 12 px everywhere. They are not a margin of the tiles', which a rubber
  band begun in a gap would touch; the breakpoint
  is 500 × the text scale (`gtk-xft-dpi` / 98304, as libadwaita reads it; the page
  lays out again when it changes: `layout::margin`, `view::text_scale`); the vertical
  adjustment does not count it. GTK keeps
  `max-columns × 32` tile widgets alive however many fit on screen
  (`GTK_GRID_VIEW_MAX_VISIBLE_ROWS` is 30, plus a row above and below; `gtkgridview.c`,
  GTK 4.24.1). With the default of 7 a wide window gets 7 stretched columns; a generous
  value wastes widgets: at 64, 2,050 widgets instead of 418.
- **Tiles** (`grid/tile.rs`). A `SignalListItemFactory` of `TileWidget`s, a widget of
  the app's own that asks height-for-width and is as high as the column is wide, so
  every tile is square. Setup builds the tile once: an overlay in a well (CSS
  `hoard-tile-well`, 9 px corners) holding a `GtkPicture` that fits the thumbnail whole,
  the kind's icon, the badge, and at the top end the mark of a sensitive item, which the
  viewer's header repeats (an image after Back). Bind follows the `TileObject`, shows a cached texture
  if there is one, otherwise the empty well, and asks for the thumbnail with the tile's
  position; unbind drops the texture from the tile and withdraws the request. A bound
  tile asks again only for another URL (its item's thumbnail changed, or the size did)
  or for one that failed, other than a 404, in an earlier generation of the loader. The tooltip is the title. The app's CSS is
  `resources/style.css`, which `AdwApplication` loads from the GResource by itself.
- **Thumbnails** (`grid/thumbnails.rs`). A loader the window owns and its grids share,
  made when the core is: the app's own reqwest client bound to the library's socket, and
  a `hoard_core::runtime::Core` of its own that it sends on. Its queue serves the
  requests of tiles in the grid's shown range first, then the rest, each newest first,
  at most 6 at a time. Not by mapping: GTK maps every bound tile, and after a jump binds
  the rows below the screen last, which newest-first alone would serve first. Two tiles
  wanting the same URL share one request, and a request whose tile was unbound before
  it ran is dropped. The answer waits on the main loop (it only waits: the work runs on
  the loader's runtime), is decoded on GIO's blocking pool, and goes to the tiles still
  waiting for it. A 404 is final: every item a grid shows has its thumbnail made or has
  none ([server.md](server.md#media)), so the tile shows its kind's icon and the
  thumbnail is not asked for again, not even at a reload. Any other failure shows
  `image-missing-symbolic` and is remembered for the loader's generation, which starts
  anew when the grid is reloaded (F5 until M3, Ctrl+R, Try Again, and the reload a change at the grid's
  top makes) and when the library is back after a restart; the bound tiles are then
  filled again and ask for what failed. Reading tiles again on a new `tiles_version` does not: a page read, an
  eviction or a refresh would otherwise fetch every failure again. Served in no
  particular order, the spike's visible tiles filled in 0.5–1.9 s while all bound tiles
  took 1.9 s; that is why the shown ones go first.
  The [list of files being added](gnome-screens.md#progress) uses the loader too, for
  the small thumbnail of each row's item. It asks with no position in the grid, so the
  tiles on screen go first, and it asks again for a failure the loader remembers, which it
  does once each time the list is opened. A row keeps a copy of its own, no larger than
  it shows (32 px times the widget's scale factor, cropped to fill), and lets it go with
  the row.
- **Decoding.** A thumbnail's bytes (AVIF) become a texture through
  `gdk::Texture::from_bytes` on a worker thread: in GNOME 51, gdk-pixbuf 2.44 has no
  loader modules and hands AVIF to glycin's sandboxed `glycin-heif` loader. Measured in
  the installed Flatpak on 2026-12-10: 2.6 ms per 256 px AVIF after 167 ms for the first,
  which starts the loader. Run from the bare SDK, with no app id, the load fails, since
  glycin starts its loader with `flatpak-spawn --sandbox` (owner's choice, 2026-12-10,
  with `gnome-grid`, over the glycin crate and an in-process dav1d).
- **Texture size.** 256 px textures for grid tiles; 512 px only where tiles are drawn
  larger than 256 device pixels (extra large tiles, or HiDPI), chosen from the tile's
  side without the details of a selection beside it and the widget's scale, so that
  opening them asks for no thumbnail. When a resize or a change of scale changes
  the choice, the bound tiles are filled again and ask for the other size.
- **Cache.** Decoded textures are kept by URL in a cache bounded by bytes of decoded
  pixels (width × height × 4), 192 MiB: about 770 textures of 256 px, the least recently
  used evicted first. The spike reached 150 MB of pixels with 600 cached 256 px textures.
- **Reload and changes.** `win.reload` (F5, Ctrl+R; from M3 Ctrl+R alone, [decision 0191](../decisions/0191-f5-plays-a-slideshow-and-reload-keeps-ctrl-r.md)) calls `GridModel::reload`, as Try
  Again does (`GridPage::reload_asked`, which also forgets the answered items on their
  way out, as the pill's click does), and starts a generation of the thumbnails' failures. A state with
  `may_have_changed` reloads at once when the grid is at its top, once: the states
  queued before the reload still carry the flag, and the next reload waits for a state
  without it (`view::Changes`). Scrolled down, or with a kept position still to be
  scrolled to, it shows the New Items pill instead: a suggested pill button in a
  `GtkOverlay` over the top of the grid. A click reloads, scrolls to the top and hides
  it; scrolling back to the top with it shown reloads quietly and hides it; a state
  without the flag (the grid was read again) or leaving the place hides it. Under an
  open viewer a grid does not reload itself, even at its top: it shows the pill, and on
  the viewer's closing, at its top, reloads quietly (`GridPage::set_covered`).
- **Tiles on their way out.** A tile whose item is being moved to the Trash or marked
  triaged out of the grid, or restored out of the Trash's, is dimmed and takes no click,
  key or menu
  ([gnome-screens.md](gnome-screens.md#an-items-state)). A state that shortens the list
  past the tile with the focus moves the focus to the last tile.
- **States.** The page is a `GtkStack` of the grid and its state pages
  ([gnome-screens.md](gnome-screens.md#states)); `view::page_for` maps the core's
  `GridStatus` and the kind of place (`PageKind`, from the state's place, name and
  collection kind) to one, including the pages of an empty collection, a smart one, a
  tag and no tags. While the status is `Loading` a one-second timer runs, and the
  spinner shows once it fires. The empty library's page depends on whether the role can
  add, which is unknown until the shell has read the user: until then the empty grid
  stays. The library's banner (restarting, stopped) is an `AdwBanner` under the content
  header, shown with a grid on screen (`window.rs`, `library_view`); "Starting it
  again…" only for a library that was ready in this run, not while the first start
  makes the grid. A fresh start that fails shows its page whether or not a grid is. A
  window built after the core (the app started without one) is given the shell's
  current state at once.
- **Last shown.** When the window closes or the app quits, where the window's size is
  written, the app has the shell keep the place and the first tile shown
  (`keep_last_shown`, called on the main thread: a small write, as the settings file
  is), in the core's positions, not the list's with fillers. When the core is made,
  `last_shown` chooses the place to show (see Navigation), unless the person has chosen
  one while the library started, and the grid scrolls to the position once its count
  is known and the view's height is that of its columns (`view::restore`, the
  position mapped through `Spaced::to_list`). A grid that fits in the view drops the
  position; an empty one too; one loading or failed keeps it, so that Try Again still
  restores, and until it is scrolled to it is the position kept again. The scroll is
  set in an idle: set from the adjustment's `changed`, which comes during the view's
  allocation, it is put back.
- **View options** (`grid/order.rs`, `grid/view_options.rs`; the actions in
  `window.rs`). `order.rs` has no GTK: from a `GridState` its `options` gives the sort
  rows (the core's `sortable` as it lists them, Collection Order first where
  `own_order`, then Random), the target of the order in force (its key matched to a
  `sortable` key ignoring ASCII case) and the direction's words by `SortKind`;
  `choose`, `with_direction` and `new_seed` give the order a choice sets. The popover's
  radio items are `GtkCheckButton`s on the stateful window actions `win.sort` and
  `win.sort-direction` (targets `field:<key>`, `collection`, `random`; `desc`, `asc`),
  Shuffle Again is `win.shuffle-again`, and the tile size is an `AdwToggleGroup` over
  `win.tile-size`, stepped by `win.tile-larger` and `win.tile-smaller` (Ctrl+Plus and
  Ctrl+Minus). A choice is not written to an action's state: `GridPage::set_order`
  asks the core and scrolls to the top, and the next `GridState` sets the states
  through `Content::refresh_view_options`, which also rebuilds the popover's rows when
  their names change (so Collection Order and the custom fields appear as they are
  read). `GridPage::set_size` keeps the first tile shown as the position to scroll back
  to and lays the grid out again; every grid made later takes the window's size.
- **Frame meter** (`grid/frames.rs`). With `HOARD_FRAME_STATS` set, the window's
  `GdkFrameClock` times each frame on the main thread from `before-paint` to
  `after-paint`. At the end of each second in which frames were drawn (a GLib timeout
  a second after the period began, or the next frame, whichever comes first) the app
  prints a line to standard error: the frame count, the cost at the median and p95, the frames over 16.7 ms, the
  longest interval between frames and the tile widgets alive. A gap of over a second
  between frames starts a new period and is not counted as an interval. Without the
  variable nothing is measured. The built grid was measured with it
  ([below](#grid-measured-on-the-owners-desktop)).

In the spike, tooltips on tiles added no frames over budget.

What a person sees when the result changes while a grid is shown is in
[interaction.md](interaction.md#a-library-that-changes); how positions stay put is
settled by the snapshot in [server.md](server.md#grids).

The selection is the core's grid's, and is made of items, not of positions, so that it
names the same items to the library whatever the result has become
([search-and-viewing.md](search-and-viewing.md#selection-and-bulk-operations),
decisions [0108](../decisions/0108-a-selection-is-made-of-items.md) and
[0109](../decisions/0109-the-cores-grid-holds-the-selection.md); owner, 2026-12-28).
What selects is built (`gnome-selection-mode`), and marking as triaged, moving to the
Trash, restoring and deleting for good (`gnome-selection-actions`;
[gnome-screens.md](gnome-screens.md#selecting)), and so are the details of a selection,
with its tags (`gnome-selection-details`;
[gnome-screens.md](gnome-screens.md#the-details-of-a-selection)):

- **Toasts** (`toasts.rs`). The window has one `Toasts`, which every toast over it goes
  through (a dialog's own overlay does not). A toast that stays (no timeout) is taken
  down when any other comes, and Ctrl+Z presses the button of the toast that shows where
  that is an Undo or an Undo's Try Again. The key is the window's own controller, after
  whatever is nearer the focus, and does nothing in a text entry or under a dialog
  (`toasts::undoes`). A delete for good takes down the toast of the last move to the
  Trash, or of its failed Undo. The toast of a file being fetched does not
  stay in this sense (`add_progress`), so that another toast does not take its Cancel.
- **The details** (`selection_details.rs`) are one widget with two places. At 1000 sp
  and wider it is the sidebar, at the end, of an `AdwOverlaySplitView` around the
  content; under that it is the sheet of an `AdwBottomSheet`, not modal, over the
  content above the action bar, no taller than 45% of it, with the grid given a bottom
  margin as tall. The window moves it between them at its third breakpoint, keeping the
  focus and what is typed. It is there while items are being selected, for someone who
  may edit items, out of the Trash, with the setting on, and the window asks the core
  for the summary (`summarise_selection`) exactly then. F9 shows and hides it wherever
  it is offered, in place of the sidebar, and Ctrl+T (`win.selection-tags`) shows it and
  focuses the tag entry. Its edits are sent by `selection_edits.rs`.
- **The bar** (`action_bar.rs`) is the content's bottom bar, shown by
  `Content::refresh_selecting` with what `item_states::offered` gives the run, the role,
  whether sensitive items show here and what is known of the items,
  which the tile's menu and the keys use too. Its More Actions is a `GtkMenuButton`
  that opens upwards.
- **Sending** (`selection_actions.rs`). `SelectionActions` takes the `Selected` from the
  grid when the action is taken, ends the mode, dims, sends (`ShellModel`'s
  `change_selected`, `delete_selected_for_good`, `undo`) and says what happened.
- **Dimming** (`item_states.rs`, `Selections`). A tile is dimmed while a selection on its
  way holds its item and the change takes it out of the run. An answered selection picked
  by hand is forgotten once no tile shown is held by it; "everything" less some at the
  grid's next `tiles_version`, since it holds items added later too, and it dims only in
  grids that show what it was taken from: the same place, and the same search or none.

### Grid: measured on the owner's desktop

On 2026-12-08 a throwaway Rust app (gtk4 0.11.5, libadwaita 0.9.2, tokio 1.54.1) was
built in `org.gnome.Sdk//51` and run in `org.gnome.Platform//51`: GTK 4.24.1,
libadwaita 1.10.0, the Vulkan renderer (`GskVulkanRenderer`) on the NVIDIA 620.85.02
driver, Bazzite with GNOME Shell 51.1. The monitor is 3440×1440 at 60 Hz with no
scaling; the window was maximised (3440×1408). Each item had its own generated RGBA
texture of thumbnail size. Six simulated connections delivered them at 25 ms each,
and metadata came in ranges of 200 positions at 60 ms each. The app measured
everything itself.

"Frame cost" is the main thread's time from the start of a frame to the end of its
paint; the budget at 60 Hz is 16.7 ms. A fling is a decelerating scroll driven by the
frame clock (6,000 px/s, or 40,000 px/s for the fast one). A sweep is a steady
60,000 px/s scroll, about 40 screens a second, faster than any fling. A jump is
`scroll_to` a random position.

| Items, tile size | Tile widgets | Fast fling: cost p95, frames over budget | Sweep: cost p95, over budget | Visible tiles filled after a jump | Peak resident memory |
|---|---|---|---|---|---|
| 100k, 256 px (13 columns) | 418 | 6.7 ms, 4 of 432 | 9.9 ms, 2 of 237 | 0.5–1.9 s, all 418 in 1.9 s | 695 MB |
| 100k, 256 px, tooltips on | 418 | 7.6 ms, 4 of 432 | 11.5 ms, 2 of 237 | 0.5–1.9 s | 719 MB |
| 1M, 256 px | 418 | 6.4 ms, 4 of 430 | 8.8 ms, 1 of 240 | 0.7–1.9 s | 716 MB |
| 100k, 512 px (6 columns) | 194 | 11.8 ms, 3 of 427 | 48 ms, 43 of 163 | 0.3–1.0 s | 1.9 GB |
| 100k, 256 px, `max-columns` 64 | 2,050 | 19.0 ms, 29 of 402 | 20.7 ms, 25 of 202 | 0.4–9.2 s, all in 9 s | 1.3 GB |

| Question | Observed |
|---|---|
| Is scrolling smooth at 100k? | Yes. Slow flings cost 0.7–1.1 ms per frame at the median and 3–4 ms at p99. Fast flings and sweeps stay within budget on all but 1–4 frames. The owner scrolled by wheel (a free-spinning, high-resolution one), by scrollbar drag, by keyboard and by jumping, and saw it smooth throughout |
| At 1M? | The same frame cost as at 100k: the number of items does not change it. Filling after jumps was a little slower (5 of 10 jumps took 1.9 s for the visible tiles, against 3 of 10) |
| How many tile widgets, and how much memory? | `max-columns × 32` widgets at most, whatever the window shows: 418 at 13 columns, 194 at 6. Item objects alive equalled the bound tiles (417–418); `item()` is called only for bound positions. Resident memory was 385 MB at rest after the first screen loaded, and 450–720 MB while scrolling fast with up to 600 cached 256 px textures (150 MB of pixels). In a 1951×1000 window with 225 textures loaded it was 319 MB |
| Placeholders | Shown at once and filled as textures arrived. After a jump, the visible 65–78 tiles filled in 0.5–1.9 s and all 418 bound tiles in 1.9 s: the simulated loader's rate (6 connections × 25 ms), not GTK. The owner found the time reasonable but saw the placeholders |
| Multi-selection over a large range | With the bitset selection: select all 0.6 ms at 100k and at 1M, selecting 500k of 1M 0.4 ms, clear under 0.1 ms; no item objects or memory added; sweeping through 1M selected items cost the same as unselected (p95 8.2 against 8.8 ms). By hand, shift-click and rubber-band selection worked over ranges of up to about 115 items; a hand-made range across tens of thousands was not tried. `GtkMultiSelection` was measured too ([decision 0015](../decisions/0015-grid-own-selection-model.md)) |
| Do tooltips degrade scrolling at tens of thousands of items? | Not here. With a tooltip on every tile no more frames went over budget, and p95 cost was within 2 ms of the run without (fast fling 7.6 against 6.7 ms, sweep 11.5 against 9.9 ms; one run each), and the owner saw tooltips appear and scrolling stay smooth while hovering |
| Does kinetic scrolling jump with large thumbnails? | No jump was seen. In every scripted fling and sweep of the runs in the table, at 256 and 512 px and at 100k and 1M items, the view never moved the scroll position by more than 2 px from where it was set. Resizing the window during a scroll did move it (by up to 21,746 px while maximising), as reflowing the columns does. Large tiles cost elsewhere: at 512 px, a 60,000 px/s sweep went over budget on 43 of 163 frames (p95 48 ms), and memory reached 1.9 GB with 600 cached 1 MB textures |

Frame intervals, which include GPU and compositor time, were 17–28 ms at p95 in the
256 px runs, up to 64 ms at 512 px and up to 35 ms at `max-columns` 64. Most runs also
had a few single intervals of 110–240 ms that matched no main-thread cost; their cause
was not found.

Not observed: kinetic scrolling with a touchpad (the desktop has none; the scripted
flings stand in for it); frame costs under real wheel, scrollbar and keyboard input
(the owner judged it smooth by eye); a scale factor above 1; other GPUs and the GL
renderer; real AVIF decoding and a real network; GPU memory; a screen reader at 1M
items.

**The built grid, 2026-12-11.** The owner ran the CI Flatpak of `gnome-grid`
(`eb230cd`, the Vulkan renderer, the same desktop and monitor, the window maximised)
with `HOARD_FRAME_STATS=1` over 1,000 pictures from `hoard-dev fill`, at the one tile
size this build offers (256 px), each item's AVIF thumbnail fetched from the bundled
server and decoded by glycin. They scrolled All by wheel, by scrollbar drag (a jump from
top to bottom among them) and by keyboard (arrows, Page Down held, End, Home), and found
it seamless, with the tiles on screen filled first after a jump. The meter printed 34
periods with tiles alive: 1,347 frames, 4 of them over the 16.7 ms budget (0.3 %); frame
cost at the median 0.85 ms (the median of the periods' medians; the worst period's
4.9 ms), at p95 2.65 ms (the worst period's 14.9 ms); at most 353 tile widgets alive.
The longest intervals between frames in a period were up to 718 ms, gaps in the input
shorter than the meter's idle cut-off rather than stalls: the owner saw none.

Not observed on the built grid: 10,000 items and more with real thumbnails (the spike's
figures above stand for them), tile sizes other than 256 px (built by
`gnome-view-options`), a touchpad, a scale factor above 1, a screen reader, and a
remote library over a real network (issue #204).

## Navigation

The app owns where the content is (interaction.md, What each screen needs from the
core). `navigation.rs` is the pure part, with no GTK: `Location` (the place, its name and
path, provisional until the grid's state gives them, and its `Top`), `top_of`, `parent`,
`path_parts`, `fold`, `fits`, `count_text`, `History` and `follows_unprompted`;
`window.rs` (`Content`) does the rest.

- **History.** Back (Alt+Left, the mouse's back button) and forward (Alt+Right, the
  forward button) walk the places visited, up to 20 behind the place shown
  (`History::LIMIT`), the oldest dropped past that. A visit keeps the `Location` as read,
  its live `GridModel`, with its loaded pages and its share of the event stream, so
  that a return is immediate, and `Kept`: the first tile shown and the tile the focus
  was on, in the core's positions. A return builds a new `GridPage` over the model,
  scrolls to that and, when the keyboard was in the grid, puts the focus back on the
  tile (owner, 2026-12-11). Going somewhere new clears forward. A folder tile, a part
  of the path bar, Up and the sidebar are each a visit (`Content::go_to`); a place
  replaced without one is the kept place that is gone, and a top-level collection that
  is gone. When the role can no longer see the Trash, its visits leave Back and Forward
  (`History::retain`). A search is a visit too, with the same `Location` as its place and a
  `GridModel` of its own on which the search is set; Escape, clearing or emptying the
  entry is Back (gnome-screens.md, History). `win.go-back`, `win.go-forward` and `win.go-up` are enabled only when they
  can act. The mouse's buttons 8 and 9 are a capture-phase `GtkGestureClick` on the
  library page's split view.
- **The visit that returns to the item.** A tag or collection chip in the viewer's
  details (`Content::follow_from_viewer`) takes the viewer's tile, pops the viewer
  without revealing a tile, and goes to the chip's place as a visit whose leaving entry
  has `Visit::viewing: Some((tile, id))`. Coming back to such a visit (`come_back`, by
  Back; the entry for Forward is made without one) shows the grid as it was left, its
  first shown tile the item's, and then opens the viewer on the kept model, through the
  path a tile's opening takes; the details are as the setting has them. The grid may
  have changed meanwhile, so the viewer opens at the tile if it still holds the item, else
  at the nearest tile within 100 that does, else on the item by itself, with no previous
  or next (`navigation::reopen_at`, tested). Going back from that viewer pops it to the grid, and
  forward history is left as it was. A plain visit has `viewing: None`. The pure part
  tested is that `History` gives back what a visit kept.
- **Up** goes to a nested collection's or tag's parent, and from a top-level tag to
  Tags. A top-level collection, All, the Inbox, Tags and the Trash have none, and the
  action is unavailable there (owner, 2026-12-11).
- **The path bar's parts** go through `win.go-to-path` with the part's index (a `u32`),
  for the buttons and the "…" menu alike; each part carries its ancestors, so that the
  visit has its path before the grid reads it.
- **The sidebar's row** is the top of the place shown: All, the Inbox, Tags for any tag,
  the Trash, or the top-level collection (`path[0]`, or the collection itself with an
  empty path). `Sidebar::follow` selects it without telling the content; a collection
  waits as pending until the collections are read, and the Trash until its row is there,
  which is once the role is read and lets the person see it (`sidebar::waited_for`). The grid's state gives the name and path of
  the place, which resolves the top of a collection restored at start. Choosing the
  row already selected goes to its place's top level as a visit when the content is
  deeper, and does nothing at it. A collection renamed by the shell's update changes
  nothing in the content; a top-level collection that is gone moves it to All, with no
  visit (`follows_unprompted`). So does the Trash's row going with the role. A viewer
  open over the place that goes is closed first, without revealing its tile, and a row
  still waited for is forgotten (`sidebar::settle`).
- **Last shown.** The place kept from the last run opens at its position whatever its
  depth, a tag with the Tags row selected and a collection's row following once its path
  is read, and the Trash with its row following once the role is read. The collections'
  top level, which the app never shows, opens All. A kept place that answers gone or not allowed before the person has gone
  anywhere is replaced by All, with no visit (owner, 2026-12-11).

- **A place with no search.** The Trash cannot be searched (`window::searchable`): the
  entry, the scope switch and the narrow header's search button are hidden, an
  `AdwWindowTitle` stands where the entry is, and Ctrl+F and typing do nothing. The
  search button is in a box of its own, since its visibility is the narrow
  breakpoint's.

## Adding media

A file chooser and a folder chooser (the portal opens for one or the other, never
both), dropping files or folders onto the window, and pasting from the clipboard. All
start uploading at once. "Add With Options" opens a dialog first, which gathers the
files and folders itself and takes tags and collections up front, and from M3 "add as
one item" ([interaction.md](interaction.md#adding-files),
[gnome-screens.md](gnome-screens.md#adding)).

As built (`adding.rs`, which the window makes once it exists and gives the core's upload
list, `HoardCore::uploads()`, when the core is made): the add button's plus, Add Files…
and Ctrl+O open a `GtkFileDialog` (several files; "Pictures, Video and Sound" by default
and "All Files"), Add Folder… another (several folders). Both open at the parent of the
first thing chosen last, kept in memory for the run. What is chosen goes to
`UploadQueue::add` at once, by its path; one with no path is skipped and logged. One
`GtkDropTarget` for `gdk::FileList`, with preload, sits on the window, so the viewer is
covered; while a drag is over it a `GtkOverlay` cover shows `upload-symbolic` and "Drop
to Add 12 Files" when every entry is a file (each preloaded file is statted for its type)
and "Drop to Add" when one is a folder or not yet loaded. Ctrl+V is a
`GtkShortcutController` on the window in the bubble phase, not an application accelerator,
so a focused text field pastes text itself; it adds the clipboard's files, else a copied
picture as a PNG through `UploadQueue::add_image`, named "Pasted Image" with the local
date and time. The drop target refuses, and Ctrl+V and Ctrl+O do nothing, while an
`AdwDialog` is open or the role cannot add (or is not yet read, when the button is also
hidden). Each add carries the local time zone's GLib identifier, and the id of the
regular collection shown (its grid, or a search scoped to it); from any other place the
collections are empty. A failed add (`AddError`) is written to standard error only.

Add With Options (`add_dialog.rs`; its action `add-with-options` is Shift+Ctrl+O and a
menu item after Add Folder…) presents an `AdwDialog` of an `AdwNavigationView` of two
pages over the window. `Adding` gives it the core's `QueryEditor` (`TextUnits::Chars`),
the upload list, whether the role may make tags (`abilities.make_collection`) and the
regular collection shown (id and names from the top); the same choosers as the add menu
(`Adding::choose_files`, `choose_folders`) feed it, as do a `GtkDropTarget` on the dialog
and Ctrl+V in the bubble phase, and Add calls `Adding::add_with`. The thumbnails are what
GIO's `thumbnail::path` has for the first three paths, else the kind's icon, read on a
blocking thread, and an `AdwBreakpoint` (max width 450 px) hides them in the sheet. The tag
entry (`tag_entry.rs`: `TagChips` is the model, `TagEntry` the widget, for the details
pane to reuse) keeps focus in its `GtkText`: a capture-phase key controller handles Up,
Down, Enter, comma, Tab, Backspace and Escape, and the suggestions' popover (autohide
off, its rows not focusable) is only shown. The collections popover reads
`UploadQueue::collection_tree()` each time it opens.

The search's suggestions (`search_suggestions.rs`: the rules without widgets, then
`SearchSuggestions`, a popover hung from the search entry, built as the tag entry's) ask
`QueryEditor::suggest` (`TextUnits::Chars`) from a local future that reads the entry's
text and cursor when it runs, since inside `changed` the cursor has not moved; each
change and each closing takes a number, and an answer for an older number is dropped.
`GtkEntry` has no layout manager for a popover child, so the popover is `present()`ed
again when its rows change while it shows. An `AdwClamp` holds its content to the
entry's width, and `halign` start puts it at the entry's start edge. After each frame
painted (the entry's `GdkFrameClock`, `after-paint`; no tick callback, which would keep
the clock running) it is placed again if the entry's rectangle in the window changed.
`Content` asks it for each key of the entry first, and writes a completion with `syncing`
set, then takes the text once. The row widgets both share are in `suggestions.rs`. While a page stands in the grid's place its
view is unmapped, so a bubble-phase key controller on the window starts the search
(`search::typing_starts`).

New Collection (`new_collection.rs`, the rules and words without GTK;
`new_collection_dialog.rs`, an `AdwDialog` with no header bar laid out as an alert) is
reached by the window actions `new-collection` (Shift+Ctrl+N and the add menu's last
item) and `new-collection-top` (the sidebar's plus and its placeholder row), both enabled
while `abilities.make_collection` is true; the menu item hides with its action. The
first goes inside the regular collection shown (the rule of `adding::joined_collections`),
else to the top level. The dialog awaits `ShellModel::make_collection` on the main loop;
a refusal stays under the name, and if the dialog was closed while the library was asked
the collection is made and not shown. `Content::collection_made` then chooses the new
top-level collection's sidebar row, or opens one made inside another as a folder tile.
The Collections heading's plus is `AdwSidebarSection:suffix`, which gtk-rs 0.9.2 does not
bind, so the sidebar sets it by name.

The progress (`progress.rs`, the words, without GTK; `progress_widgets.rs`, the
widgets): the application watches `UploadQueue` as it watches the shell, a listener on a
core thread sending each state and each batch's end, in order, over an unbounded channel
to a loop on the main loop. The last state is kept in the application and given to the
window, the first one included. The sidebar's foot, over 700 sp, and the content
header's button, under it, hang one `GtkPopover` between them, from whichever the width
shows. Closing it with nothing unfinished calls `forget_finished`. A batch's end is a
toast with the window shown and active, otherwise one `GNotification` with the id
`batch-finished`, so a new batch's replaces the last; its default action and button are
`app.show-inbox` or, with failures, `app.show-uploads` (one that says only that files
were skipped has neither), and it is withdrawn when the
window becomes active. `quit` asks the question first when files are waiting or
uploading, bringing the window up to ask, and `quit_now` does what quitting did; closing
the window asks before it hides when closing quits.

Nothing unfinished is kept when the app quits; no upload is resumed afterwards. A file
already committed and being processed is the server's: it finishes, the bundled server's
at its next start. Files
that arrive by a drop or a paste are readable through the file-transfer portal only
for the session, so they could not be resumed in any case.

## Scope

The GNOME app is the first complete client: everything in
[overview.md](overview.md#in-v1), including administration (users, devices, tag tree,
custom fields, Trash, export, wtag import).
