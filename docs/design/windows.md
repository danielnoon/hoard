# Windows app

Written in C# with WinUI 3, over C# bindings generated from `hoard-core`. For Windows 11
on x64. It runs its own library, as the GNOME app does, and pairs with other libraries
([decision 0084](../decisions/0084-hoard-gets-a-windows-client.md)).

**Nothing of the app is built.** What runs on Windows today is
[the server](#the-server-on-windows), over [its pipe](#the-local-pipe), and the core, in
CI. Throwaway programs tried the player ([Video and audio](#video-and-audio)) and the core
from C# ([What the spike saw](#what-the-bindings-spike-saw)). The rest of
this file was written on 2026-12-23 from documentation, release pages and a reading of
Hoard's code, and none of it has run on Windows. Each
section says what the owner chose, what is **Proposed** (a starting point the owner has
not confirmed) and what a spike must find. The slices that build each part replace this
with what they observed, as [gnome.md](gnome.md) and [android.md](android.md) did.

This file is the engineering. What a person sees, screen by screen, is
[windows-screens.md](windows-screens.md), written on Linux with drawn mockups; a screen
of the app is built to it
([decision 0016](../decisions/0016-app-design-before-app-code.md)). Its grid is
marked open there until its spike reports. A spike's throwaway window is
not a screen, as M0's were not.

The apps behave alike wherever the platform allows (owner, 2026-12-23). Where this file
does not say otherwise, what [gnome.md](gnome.md) says of the GNOME app's behaviour is
the starting point for the Windows app's.

## Who it is for

Friends the owner gives it to, who are not developers. Some host a library on their own
PC; some connect to someone else's. That asks three things of it:

- Installing and updating need no instructions and show no security warning.
- The PC is not the owner's to look at. What goes wrong has to be readable in the app
  and copyable out of it.
- A PC sleeps, and its user signs out. A library on it is not always on.

The owner tests on a Windows 11 machine and in a virtual machine on Bazzite. The
virtual machine shows screens and flows; video and anything that leans on the graphics
card are judged on the real machine.

## Targets

- Windows 11, x64 (owner's choice, 2026-12-23). The first slice that builds the app
  names the lowest Windows 11 release, from what Windows App SDK supports and what
  Microsoft still services. Not Windows 10. ARM64 when someone needs it; an x64 build
  runs emulated there.
- **Proposed**: .NET 10, the long-term release (10.0.16 seen 2026-12-23, tried by the playback
  spike, supported
  until 2028-11-14), shipped inside the package: the Store has no .NET framework
  package for an app to depend on. Whether the app is compiled ahead of time (Native
  AOT) is open: Windows App SDK supports it, with bugs still open.
- The app names the Windows App SDK packages it needs and not `Microsoft.WindowsAppSDK`, which
  brings `onnxruntime.dll` and `DirectML.dll`, about 42 MB nothing here uses (seen in the
  playback spike, 2026-12-29).
- Windows App SDK 2.7.2 seen (2026-12-08). Its 2.x line is serviced until 2027-04-29,
  so the app follows its releases; Dependabot's NuGet entry raises them.

## The parts

The owner chose C# with WinUI 3, and that pictures are decoded in Rust. Where the line
between C# and Rust falls otherwise is **Proposed**, the author's. What it stands on, a
second crate that exports beside `hoard-core`, was tried by `spike-windows-bindings` and
works ([below](#what-the-bindings-spike-saw)).

What `hoard-windows` does is built before the spikes have all reported, as plain Rust that the
`windows` job tests: the server's supervision with the core's client of the pipe, the
secret store, and picture decoding (owner, 2027-01-02,
[decision 0219](../decisions/0219-the-windows-apps-rust-is-built-before-its-bindings.md)).
It carries no UniFFI attribute and does not depend on `uniffi` yet: what it exports is
laid over it by the app's slices, cut when `spike-windows-grid` has reported too. It
builds on Linux too, where the `check` job builds the whole workspace, empty there if
need be, as `hoard-pipe` is.

| Part | Language | Holds |
|---|---|---|
| The app, in `windows/` | C#, XAML | Windows, pages, controls, navigation, the tray icon, the player, the settings; the core's listeners; the manifest and the package |
| `hoard-windows`, a crate | Rust | What the app needs that is not interface: making the core with its HTTP client, the bundled server's supervision, picture decoding, the secret store. Will export its surface through UniFFI, beside `hoard-core`'s, in the one library the app loads |
| `hoard-core` | Rust | As for every client: the API client and the view-models |
| `hoard-server.exe`, with `ffmpeg.exe` and `ffprobe.exe` | Rust; bundled | The library, as a child process |

The reasons for keeping that much in Rust:

- A desktop app needs `ReqwestHttpClient`, which the bindings do not export: the GNOME
  app links it as Rust ([core.md](core.md#implementations)). Its client of the local
  endpoint is `unix_socket`, compiled on Unix only; its Windows counterpart beside it in
  `hoard-core` is `LocalHttpClient::named_pipe`, over a connector of Hoard's own
  ([below](#the-local-pipe)).
- The alternative is the HTTP trait implemented in C#. That is a third client to hold
  to the [HTTP contract](core.md#the-contract), and `HttpClient` and `ResponseBody` are
  async foreign traits, called at every chunk: the part of a third-party generator
  least worth leaning on. The listeners are foreign traits too, but plain ones. The spike
  found one more reason: C# is not told when the core gives up on a request, which the
  contract asks for.
- Supervising the server is logic with tests. The GNOME app has it in Rust: its rules as
  a state machine that knows nothing of GTK or processes (`supervisor.rs`), its process
  and readiness probe written against GLib and Unix
  ([gnome.md](gnome.md#starting-and-watching-the-server)). What the two apps can share is
  for the slice to find.

With this split the C# side never calls the server itself and holds no token.

`hoard-windows` hands the app objects that `hoard-core` defines, so two crates export
through UniFFI into one library. The generator writes one C# file for each, and the second
crate uses the first's objects, traits, errors and records.

## Building the core in

The bindings are generated by `uniffi-bindgen-cs` (NordSecurity, MPL-2.0), a
third-party generator, from the built library, as UniFFI's own generator does for
Kotlin ([core.md](core.md#bindings)). Seen on 2027-01-02: v0.12.1, for UniFFI 0.32.2;
the workspace pins 0.33.0, and the generator's upgrade is its pull request 198, open
and not touched since 2026-12-10, its tests not yet run by the project.

- **Code that ships** is generated only by a release of the generator that supports the
  pinned UniFFI, and the pin moves only to a version both generators support
  ([decision 0088](../decisions/0088-uniffi-upgrades-wait-for-both-generators.md)).
- **`spike-windows-bindings` and `spike-windows-grid`** generate from that pull request at commit
  `87f91dd4dd1a62768233e34a099bd40a35c39aca`, in its author's fork, named by its hash
  (owner, 2027-01-02,
  [decision 0218](../decisions/0218-the-windows-spikes-generate-from-the-generators-unreleased-upgrade.md)).
  The generator is installed from that commit outside the workspace, as
  `cargo install --git` with `--rev` does, and is never a dependency of a crate:
  `Cargo.lock` holds crates.io packages only, which cargo-deny and the Flatpak's check
  both require ([tooling.md](tooling.md#ci)). What they generate is thrown away with
  them, and so is the CI that generates, which `spike-windows-bindings` has in a workflow
  of its own beside the `windows` job (owner, 2027-01-02): each spike's pull request
  removes it with its programs. A fault met in the generator is reported, not patched.
  What a spike reports says which generator it used.

- The generator needs .NET 8 or later and unsafe blocks, and uses `LibraryImport`.
- Async functions become `Task`s; a listener is a C# class implementing the generated
  interface. The names and shapes [core.md](core.md#uniffi-0330-names-and-shapes-to-avoid)
  avoids were found for Kotlin; [C#'s own](core.md#what-c-makes-of-the-names) are beside them.
- The core owns its runtime, as everywhere. A listener is called on a core thread and
  hands the state to the interface's thread through the window's `DispatcherQueue`.
- How a release of the generator is pinned and run (a tool crate, as
  `hoard-uniffi-bindgen` is, or its released binary) is the first app slice's.

**The core is made by `hoard-windows`**, which exports a function that answers a
`HoardCore`: given the store directory, it makes the core with `ReqwestHttpClient`, the
client of the pipe and the secret store, all in Rust. Making it waits for the server, so
the app calls it off the window's thread.

### What the bindings spike saw

`spike-windows-bindings`, 2027-01-02, with the generator at the commit above and .NET 10: a
console program on CI's Windows runner (Windows Server 2025) and in the Windows virtual
machine. It started `hoard-server.exe`, made the core over its pipe, added pictures and
followed a grid. The programs are in this repository's history at 858d758c, in
`spike/windows-bindings/`. "Read" below marks what was read in the generated C# and not run.

- **Two exporting crates in one library work.** The spike's crate answered a `HoardCore`
  and threw `hoard-core`'s `LibraryException`, with a `SecretStore` written in C# to try that
  trait. It had an object, a listener, a record and an error of its own too, holding
  `hoard-core`'s. One release build of the library held both, with nothing excluded or
  renamed.
- **Everything `hoard-core` exports compiles, and every kind of shape in it runs**: records,
  enums with and without data, options, lists, bytes, durations, whole numbers and `f64`,
  typed errors, constructors, objects, async calls, traits C# implements, async ones among
  them. Not every function was called.
- **Giving up on a call does not cancel it.** A generated async method takes no
  `CancellationToken` (read). Abandoning its `Task` (`WaitAsync`) and disposing the object
  both leave the Rust future alive until it finishes, where Kotlin drops it
  ([core.md](core.md#async-functions-and-the-runtime)). Calling the library's
  `rust_future_cancel` and `rust_future_free` by hand does drop it, in about 20 lines for
  each method, in the same assembly as the generated file, whose internals it uses. That was
  tried on a method of the spike's own, not on one of `hoard-core`'s.
- **An async call comes back to the thread that made it at every step** (read: the generated
  code never says `ConfigureAwait(false)`). From the window's thread each wake-up of the Rust
  future, and the reading of its answer, would be work for that thread, and waiting there
  with `.Result` or `.Wait()` would lock up. The console program has no such thread, so
  `spike-windows-grid` is the first that can see it.
- **C# is not told when the core gives up** on an async trait method it implements. The
  generated code around the method learns of it and stops waiting, and passes the method no
  token (read). The core ended a `Send` at its 3-second limit. Such a method runs on .NET's
  thread pool (read), a listener on the core's thread.
- **Listeners** were called on the core's threads, not always the same managed one. That
  calls come one at a time and in order is the core's doing ([core.md](core.md#listeners));
  the few calls seen agreed. One that threw, whatever it threw, was called once and
  dropped, and the others went on. Once unwatched a listener can be collected; while it
  watches, the bindings hold it.
- **States cannot be compared with `==`.** A list is an array, compared by reference, so two
  reads of one state that holds a list with anything in it are unequal. An empty list
  compares equal, so a test with empty data does not show it.
- **A model reached twice is two C# objects**, not equal, each disposed of by itself; the
  model lives on behind the other. A disposed object throws `ObjectDisposedException`. One
  never disposed is let go when .NET collects it, at no set time (read).
- **An error's `Message` is not for people**: `@detail=...`, or .NET's own words for a
  variant without fields.
- **Names.** Everything generated is `internal`, so it is compiled into the app's own
  assembly unless the generator is told otherwise. Each crate's file has its own copy of the
  generator's helpers, so a panic is a different `PanicException` from each (the types seen,
  the rest read). `hoard-core`'s `HttpClient` and `HttpMethod` are .NET's names too, in
  `System.Net.Http`, which `ImplicitUsings` imports everywhere: the spike's file did not
  compile (CS0104) for a function of its own that answers an `HttpClient`, until the project
  had `<Using Remove="System.Net.Http" />`. `hoard-windows` meets this only if it exports one.
  The names C# gives are in [core.md](core.md#what-c-makes-of-the-names).
- **A Rust `HttpClient` handed to C#** to call was wrapped to run on a tokio runtime, since
  C# polls a future on its own threads. The app needs none: its HTTP stays in Rust.

## Packaging

An MSIX, delivered through the Microsoft Store, which signs it and updates it
([decision 0086](../decisions/0086-the-windows-app-comes-from-the-microsoft-store.md)).
A full-trust packaged desktop app, with Windows App SDK as a framework dependency.

- **Its identity** is assigned by the Store when the name is reserved. `dev.beaw.Hoard`
  stays the application ID everywhere else.
- **Its version** is the release tag's, as the other apps' are, read from the `VERSION`
  file ([tooling.md](tooling.md#the-version-a-build-shows),
  [decision 0103](../decisions/0103-the-version-shown-comes-from-the-release-tag.md)). A
  package's version is four numbers: how it is made from the tag, and what a build that
  is not a release carries, is `spike-windows-package`'s to settle.
- **`runFullTrust`** is a restricted capability, justified to the Store at submission.
- **The package holds** the app, `hoard-server.exe`, `ffmpeg.exe`, `ffprobe.exe` and
  their libraries, as files.
- **The manifest declares** a start-at-sign-in task
  ([below](#the-bundled-servers-lifetime)), and the `hoard` link scheme, for
  `hoard://pair` ([decision 0036](../decisions/0036-pairing-links-use-the-apps-own-scheme.md)).
- **Firewall.** The manifest can declare rules for the server's listener, so that
  turning sharing on raises no Windows prompt; a prompt answered without administrator
  rights makes block rules, which stay. Which network profiles a rule covers is the
  owner's to decide, on what `spike-windows-package` finds, and starts at private
  networks only: the listener is plain HTTP on every interface
  ([decision 0034](../decisions/0034-the-listener-binds-every-interface.md)), and a
  rule for public networks would open it on any Wi-Fi the PC joins. Tailscale's
  interface may count as public, which is the hard case.

The Store's side is the owner's: a developer account, free for an individual, with
their identity checked; a publisher name, which the listing shows; a privacy policy
page, which the Store requires of a desktop app; the listing. Whether the listing is
private to named Microsoft accounts or public and reached by its link is chosen at the
first submission; public cannot go back to private.

**Whether the app is kept able to run outside the Store's package** is decided after
the trial submission (owner's choice, 2026-12-23, over keeping it able from the start).
The route seen on 2026-12-23 for an app the Store refuses is an installer on GitHub
Releases (Velopack 1.2.161, MIT) signed with a bought certificate. Until that decision
nothing is built twice.

**Where the library lives.** In the app's own data, and removed with the app, as on
GNOME ([gnome.md](gnome.md#the-bundled-servers-lifetime); owner's choice, 2026-12-23,
so that the apps behave alike,
[decision 0090](../decisions/0090-the-windows-apps-library-is-removed-with-the-app.md)). A packaged app's files under AppData go to the
package's own place, which Windows deletes when the app is uninstalled; the server, a
child in the package, writes there too. The owner wants the app to warn of this where
it can, and the rule looked at again (issue #322). A packaged app runs no code when it
is uninstalled, so it warns before there is a library and beside where the library is
kept: on [the welcome page](windows-screens.md#a-new-install) and in
[Settings](windows-screens.md#settings).

Uninstalling leaves the Credential Manager's entries behind, and the libraries the PC
was paired with still list the device.

**Spike `spike-windows-package`**, after `server-on-windows`, with a trial submission
to the Store. It needs no bindings:

1. The packaged app starts the server, and the server starts ffmpeg. Where each one's
   files land, and what an update and an uninstall do to them.
2. Another device reaches the library over the local network and over Tailscale, and
   under which firewall rules.
3. Starting at sign-in with no window; the tray icon; `hoard://pair` opening the app.
4. An update from the Store while the server is running, and whether an app that never
   exits is ever updated.
5. A clean Windows 11 with Smart App Control on.
6. What certification says of a bundled server, ffmpeg and the capabilities asked for.
7. How a build from CI reaches the owner's Windows machine before it is in the Store:
   a package flight, or a test certificate the machine trusts.

## The bundled server's lifetime

The user never manages the server. When the app has a library of its own, the rules are
the GNOME app's ([gnome.md](gnome.md#the-bundled-servers-lifetime),
[decision 0002](../decisions/0002-app-supervises-bundled-server.md)), with Windows'
means (owner's choice, 2026-12-23, over a Windows service):

- Opening the app makes sure the server is running.
- Closing the window leaves the app in the notification area, supervising the server
  as its child, when its Run in background setting is on. With it off, or while the
  library is stopped, closing the window stops the server and quits.
- The tray icon opens the window and has Quit Hoard, which stops the server cleanly
  ([windows-screens.md](windows-screens.md#background-and-quitting)).
- Starting the app again reaches the running one: one instance per Windows user.
- The app can start at sign-in, without a window. The user can turn that off in
  Windows' own settings, and the app cannot turn it back on.

An app that only pairs with other libraries runs no server and has nothing to keep
alive: closing its window quits it, and it has no tray icon and does not start at
sign-in (owner, 2026-12-23,
[decision 0093](../decisions/0093-the-frame-of-the-windows-app.md)).

The library is reachable only while its user is signed in and the PC is awake. The app
says so where sharing is turned on. A switch there and in Settings, off in a new
install, lets it hold the PC awake: a power request that holds off sleep from idleness,
made only while sharing is on and the PC is on mains power (owner, 2026-12-24,
[decision 0095](../decisions/0095-what-the-windows-app-shows-outside-its-window.md)).
It does not hold off the lid, the power button or Sleep.

WinUI 3 has no tray icon of its own. Which of H.NotifyIcon.WinUI (2.4.1, MIT) and the
Win32 call by hand draws it is asked when it is built. Read on 2026-12-23: that library
turns on Windows' efficiency mode for a hidden app by default, which lowers the
process's priority, and the server is the process's child; with it, that is turned
off.

### Starting and watching the server

**Proposed**, following [gnome.md](gnome.md#starting-and-watching-the-server) point for
point. The restart limit, the readiness deadline, the exit codes and the last lines of
the server's output kept for Copy details are the same. What differs on Windows:

| On GNOME | On Windows |
|---|---|
| A Unix socket in the library, mode 0600 | A named pipe ([below](#the-local-pipe)) |
| The socket's peer is checked to be the child (`SO_PEERCRED`) | The pipe's server process is checked to be the child |
| SIGTERM to stop, a kill after 15 seconds | Windows has no SIGTERM for a child with no window. The server, started with `--stop-when-stdin-closes`, stops and drains when its standard input closes (owner, 2026-12-28); the app closes it to stop the server, and a crashed app closes it too |
| `PR_SET_PDEATHSIG`, so a crashed app leaves no server | The same closed input. A job object that kills the server with the app would cut the drain short; whether one backs it up, after a delay, is the slice's |
| `ffmpeg` from the runtime, on the `PATH` | The bundled programs, beside `hoard-server.exe` ([below](#ffmpeg)) |

The server is started with a hidden console, not detached from one: detached, each
`ffmpeg` it runs would open a console window. The stop is asked for by a flag because a
server run by hand or by a test may have no standard input at all. The flag exists on
every system, so that Linux tests it too; on Windows Ctrl-C and Ctrl-Break stop the server
as well (owner, 2026-12-28).

### The local pipe

Whoever connects to the local endpoint is the library's owner, with no token
([auth.md](auth.md#local-trust-and-bootstrap)). On Unix a socket file of mode 0600 in
the library says who may. A pipe has none of that. What holds instead is in two lists; a
change to the pipe is reviewed against them.

The pipe's code is a crate of its own, `hoard-pipe`: its name, its listening, its opening
and the checks below. The server and the core both need it and neither depends on the
other. It calls Windows through `windows-sys` and is empty on other systems (owner,
2026-12-28).

**The server's side**, `hoard_pipe::Listener`:

- **An access list naming the server's own user** and nobody else, inheriting nothing, set
  as each instance of the pipe is made, before anything can connect; the user is the pipe's
  owner too. A pipe's default access list is not that user alone.
  Administrators and the system can still connect, as root can on Linux.
- **No remote clients.** A pipe can be reached from another machine unless it refuses.
- **The first instance only, and always one waiting.** Pipe names are global to the
  machine: another program can make the name first and wait for the app. The server
  asks to be the first instance of its name and fails otherwise, and it makes the next
  instance before it serves the one that connected, so the name is never free while it
  runs. A program that took the name first stops the server from starting, once it has
  waited 5 seconds ([server.md](server.md#on-windows)); that is accepted.
- **A name made from the library's path**: `\\.\pipe\hoard-` and the first 32 hex digits of the
  BLAKE3 hash of its canonical path. A pipe's name holds no path and is short, and every
  spelling of the path gives the same one.
- **A connection given up on is thrown away.** Closing a pipe does not cancel a write in
  progress, so a client that does not read could keep the connection, and the pipe's name,
  after the server had stopped. A connection that the server drops before it shut it down is
  disconnected: what the client has not read is lost, and it reads an error, not an end.
  One shut down first, as after every whole answer, is left for the client to read out.
  Shutting down waits until the pipe has taken every byte, since a write in progress ends
  with the process: a server told to stop waits so for a client that is still reading, up to
  its drain deadline.

**A client's side**, `hoard_pipe::open`, used by the `invite` command and by `hoard-core`'s
`LocalHttpClient` ([core.md](core.md#implementations)):

- **A client lets the server identify it and no more.** A pipe's server can act as
  whoever connects unless the client forbids it when opening. tokio's client forbids
  it by default; `open` asks for it in words, so that it does not hold by accident.
- **The app checks whom it reached**, at every connection and before it sends a byte:
  the pipe's server process is the child it started, compared against the process
  handle the supervisor holds, not a bare number. reqwest's `windows_named_pipe` opens
  the pipe itself and gives no place for that check, so the core supplies its own
  connector, on hyper
  ([decision 0127](../decisions/0127-a-client-checks-whose-pipe-it-reached.md)). The
  supervisor gives `named_pipe` that handle, and makes a new client for a server it starts
  again.
- **A client that did not start the server**, the `invite` command and the developer
  client among them, cannot make that check. It checks instead that the pipe's owner is
  its own user.
- **A connection given up on is closed, with a write in progress too.** Dropping tokio's
  client cancels a read and leaves a write, so the server would read to its end a request
  that was cancelled, and one that had stopped reading would keep the connection. The core's
  connection cancels what is in progress when it is dropped (`hoard_pipe::cancel`).

## The server on Windows

The server builds and runs on Windows, and its tests run in the Windows job; what differs
there is in [server.md](server.md#on-windows).

### ffmpeg

A month-end `lgpl-shared` build from BtbN/FFmpeg-Builds, pinned by hash, shipped in the
package (owner's choice, 2026-12-23). LGPLv3. It has the encoders the server
[converts](server.md#converting) with (SVT-AV1, libopus, libwebp, FLAC) and no x264 or
x265, which Hoard never asks for.

- **Its place** is beside `hoard-server.exe` (owner, 2026-12-28, over an option naming its
  folder). It needs no code: on Windows, Rust's `Command` looks for a bare name in the
  running program's own folder before the `PATH` (read in the standard library's 1.101.0
  source, 2026-12-28).
- **CI's tests use another build**, BtbN's GPL one of the same series, pinned by hash and
  never shipped (owner, 2026-12-28): they make their sample media with encoders the LGPL
  build lacks.
- Only `ffmpeg.exe`, `ffprobe.exe` and their libraries ship; `ffplay` and the
  development files are dropped. The size after that is unmeasured (about 83 MB zipped
  before it, n9.1).
- **The server works with ffmpeg 8.1 and 9.1**, which its tests run with on Linux and on
  Windows. Between them an animated WebP got a demuxer of its own (`webp_anim`, 9.0) and the
  EXR decoder lost `-apply_trc`; both failed tests here (2026-12-28).
- The Windows job will check the pinned build for every decoder, encoder and muxer the
  server names, as the Flatpak's were read by hand.
- Each release carries ffmpeg's licence texts and credit in About, and the exact
  source: FFmpeg's commit, BtbN's scripts, and each library's source, mirrored beside
  the release, since BtbN keeps a month-end build two years.
- An ffmpeg run as a program is not linked into Hoard
  ([dependencies.md](dependencies.md#facts-to-keep-in-mind)).

## Connecting

As on GNOME, the bundled library is listed first and needs no token; the core reaches
it over the pipe. Unlike the GNOME app of M2, the basic Windows app pairs with other
libraries too, by a pairing link that is pasted or opened, through the core's pairing
([auth.md](auth.md#pairing)), and can be used with no library of its own at all.
Nothing is typed and nothing is scanned: a code is 32 characters and every address. A
new install asks first, and starts no server until a library on this PC is chosen
(owner, 2026-12-23,
[decision 0093](../decisions/0093-the-frame-of-the-windows-app.md);
[windows-screens.md](windows-screens.md#getting-in)).

The core's HTTP is `ReqwestHttpClient`, as on GNOME: plain HTTP, no proxy
([core.md](core.md#implementations)). When TLS is chosen (issue #31), reqwest's rustls
default reads Windows' certificate store.

## Tokens

Windows Credential Manager, one generic credential per paired library, kept on that PC
only (owner's choice, 2026-12-23,
[decision 0089](../decisions/0089-windows-device-tokens-are-kept-in-credential-manager.md)).
It implements the core's `SecretStore`.

- The persistence is local. The Rust keyring store for Windows defaults to one that
  roams in a domain profile, and `PasswordVault` roams with the Microsoft account: a
  device token must do neither.
- The user sees the entry in Windows' Credential Manager and can delete it; the library
  then needs pairing again, as after any lost token.
- Any program running as the same Windows user can read it. Nothing on Windows keeps a
  desktop app's secret from the user's other programs, and the design does not pretend
  to.

Which crate or call writes it is asked by `windows-token-store`, which builds it.

## Images

The app decodes pictures itself, in Rust, and gives the interface pixels (owner's
choice, 2026-12-23,
[decision 0087](../decisions/0087-how-the-windows-app-shows-media.md)). Windows' own
decoders are not used for anything Hoard loads: WebP and AVIF depend there on Store
extensions a user can remove and CI's runners lack.

Decoding is built by `windows-pictures`, before the grid spike, which measures it
([decision 0219](../decisions/0219-the-windows-apps-rust-is-built-before-its-bindings.md)).
How pixels reach the interface and what bounds the caches is the spike's.

**Proposed** shape, for the grid spike to measure:

- The app's HTTP client fetches, with the core's request for each picture
  ([interaction.md](interaction.md#what-each-screen-needs-from-the-core)).
- A bounded cache of the fetched bytes on disk, keyed by what the server calls
  immutable ([decision 0048](../decisions/0048-media-is-addressed-by-item-and-blob.md)),
  and a bounded cache of decoded pictures in memory.
- Decoding off the interface's thread, to BGRA, with a request cancelled when its tile
  scrolls away.
- AVIF through dav1d (BSD-2-Clause), by the `image` crate's `avif-native` feature;
  WebP, animated WebP and GIF through `image`'s own decoders. That feature looks for an
  installed dav1d through pkg-config, and dav1d is built with meson and nasm: getting
  one built for MSVC is the untried part, and `windows-pictures`' first.
- An animation is played by the app from decoded frames.

## Video and audio

FFmpegInteropX (2.1.0, Apache-2.0, over an LGPL FFmpeg package) feeds WinUI's
`MediaPlayerElement` (owner's choice, 2026-12-23;
[decision 0205](../decisions/0205-the-windows-player-is-watched-by-the-app.md)). The stock
player alone is not used: it does not promise the set.

- The player reads from a stream the app supplies, which fetches by range through the
  app's HTTP client with the core's request. No player's own HTTP is used, so the token
  stays in Hoard's code and the bundled library's pipe can be read at all
  ([decision 0065](../decisions/0065-gnome-playback-reads-through-the-apps-own-source.md)).

**What `spike-windows-playback` saw**, 2026-12-30, with .NET 10 and Windows App SDK 2.7.2,
unpackaged, on two machines: the owner's laptop (Windows 11 build 28120.3571, Intel Iris Xe and
NVIDIA RTX 3050 Ti, Surface speakers), and the Windows virtual machine (build 26300.10251, no graphics card, a sound
card that plays to nowhere). One 20-second file for each of 26 combinations of
[the set](server.md#the-set)'s containers, video and sound formats: 18 videos of 1280x720 and
8 of sound alone. The virtual machine's raw reports were not kept: what is said of it here was
read from them and from its pictures on the day. The program is in this
repository's history at 475c1cc3, in `spike/`:

- Every file opened through the spike's stream, ran and sought three times on both. Seeks took
  under 0.25 s and landed where asked, but for one on the laptop that landed 0.16 s late. No
  request came from anything but that stream. The owner saw the pictures and heard the tones.
- The laptop decoded H.264, HEVC, VP9 and AV1 on its graphics card and VP8 in software.
- **Without a graphics card that decodes AV1, the default mode shows no AV1 picture and gives
  no error.** In the virtual machine it was black while sound and clock ran; on CI's runner,
  with no sound card either, the file ended as it opened. In its `Automatic` mode
  FFmpegInteropX decodes AV1 with a decoder that only a graphics card can run, and its code
  has no way back. With `ForceFFmpegSoftwareDecoder` AV1 showed in the virtual machine, in 8 and
  10 bits. So the app asks Windows whether the graphics card decodes AV1, in the file's bit
  depth, and uses software when it does not (owner, 2026-12-30, over software always: Hoard
  converts to AV1, and a card spares the battery). How it asks is untried, and so is a PC with
  a card that lacks AV1. FFmpegInteropX's `HardwareDecoderStatus` does not answer it: it said
  `Available` of other formats on machines with no graphics card.
- **FFmpegInteropX's source is asked nothing on the window's thread while it plays.** Its
  properties wait for a lock it holds while a read waits, so one question during a stall
  freezes the window. The app reads the names of the streams once, at opening, and closes its
  stream before the source: a file whose server answers nothing then closed in 19 and 64 ms.
- FFmpegInteropX blocks its thread on each read, so the app's stream must finish a read
  without the window's thread.
- **The player does not say that it is waiting.** While the server answers nothing its state
  stays `Playing`. The app's stream knows a read is waiting, and the position stands still.
- **Neither a broken stream nor a damaged file is an error to the player**: both end as
  `MediaEnded`, with the position at the full length. The app's stream reports the first. For
  the second the app keeps where the last seek landed, or the start, and adds the time played
  since, times the speed, without pauses and waits; a `MediaEnded` well before that reaches the
  length says that the rest could not be played (owner, 2026-12-30). That rule is not built or
  tried. Damage that does not shorten the file goes unsaid. The damaged file was sought into
  with the default `SkipErrors` (50) and played from its start only with 0; both ended early.
  A file that is no video is refused at opening (`0x80004005`, without a message).
- Without a sound card every file of sound alone fails with `0xC00D36FA`
  (`SourceNotSupported`), which is not the file's fault; a video with sound plays.
- Subtitle and sound tracks are listed with a language and a name from
  `CreateMediaPlaybackItem()` and switched; Windows draws the subtitle. A sound track's
  language is a code (`en`) and a subtitle's a word (`English`). Once a subtitle has played the
  list also holds one or two nameless tracks, which the menu leaves out. After the sound track
  is switched `CurrentAudioStream` is empty. Speed, repeat, playing while minimised, and play
  and pause from Windows' media controls work. Volume, mute and the thumbnail in the media
  controls were not tried.
- **One copy of FFmpeg looks able to serve the player and the server**; the server was not run
  with this one. BtbN's `win64-lgpl-shared`
  n8.1.3 in the place of the package's libraries played the same files in the virtual machine, and has the four encoders
  the server converts with, which the package's own (n8.1.2, 46.7 MB, no encoders, no programs) lacks.
  It is 167.7 MB, LGPL 3 where the package's is LGPL 2.1, and has to stay on the series
  FFmpegInteropX is built for: 8.1, where the server's planned build is 9.1.

**What the LGPL asks of a player's FFmpeg in a Store package**, a reading of 2026-12-29 and not
legal advice:

- Loading the libraries is a "work that uses the Library".
  [LGPL 2.1](https://www.gnu.org/licenses/old-licenses/lgpl-2.1.txt) section 6 and
  [LGPL 3](https://spdx.org/licenses/LGPL-3.0-only.txt) section 4 ask for a notice, the
  licence's text (LGPL 3 the GPL's too), terms that let a user change the library for their own
  use and debug that by reverse engineering, and a way to run the app with a changed library.
  [FFmpeg's own list](https://ffmpeg.org/legal.html) adds the exact source hosted with the
  binary and its configure line.
- A user cannot swap a file in an installed Store package. What answers this is the exact source
  of the FFmpeg that ships, beside the release, and Hoard's own public source and build scripts,
  with which a user builds a package with a changed library and sideloads it. That this suffices
  is an inference: no ruling was found. VLC, which is in the Store, was argued to belong there
  because a user can change, compile and sideload it
  ([its president, 2012](https://jbkempf.com/blog/Windows-Store-and-the-GPL)).
- The Store's standard licence terms forbid reverse engineering, and a developer's own replace
  them ([App Developer Agreement](https://cdn-dynmedia-1.microsoft.com/is/content/microsoftcorp/microsoft/store/documents/legal/ada/fy26/MS.Store.ADAv8.11.US.EN.pdf),
  version 8.11, in force since 2026-04-17), so the app's listing carries Hoard's own terms.

- A decoder that fails says so, as everywhere
  ([decision 0072](../decisions/0072-a-decoder-that-fails-on-a-file-says-so.md)).
- What plays keeps playing while the window is minimised or behind another, and shows
  in Windows' media controls with play and pause; it stops when the viewer moves on or
  the window is closed (owner, 2026-12-23,
  [windows-screens.md](windows-screens.md#playing-out-of-sight)). The media controls
  come with Windows' own player; with LibVLCSharp the app would fill them, and they are
  kept only if that is small
  ([decision 0095](../decisions/0095-what-the-windows-app-shows-outside-its-window.md)).
  The control bar is
  the app's own, since the stock one's full-window button is compiled out of WinUI 3.

## Grid

`ItemsView`, WinUI's virtualising collection control, is the candidate. Whether it
holds a grid of 100,000 items fetched by position
([decision 0014](../decisions/0014-grid-fetched-by-position.md)) is not known.

**Spike `spike-windows-grid`**, measured on the owner's Windows machine as
[gnome.md](gnome.md#grid-measured-on-the-owners-desktop) was: 100,000 tiles from a real
server, scrolled fast and dragged by the scroll bar, with pictures decoded by
`hoard-windows` as [above](#images). It reports frame times, memory, and what the control does when its
source says an item changed, moved or left. It finds, too, whether a data source can be
filled by position, or the control wants every item up front.

It measures the pipe under a grid as well. One instance waits at a time, and a client that
finds it taken tries again every 10 ms, so thumbnails asked for together each wait a few
tries for a new connection. Whether several instances should wait is decided on that figure
(owner, 2026-12-28).

## Strings

The app's text comes from the strings catalog ([strings.md](strings.md)), by a third
generated file: one C# class with the text compiled in, a `windows` form beside
`gnome` and `android`, and line feeds on every system
([strings.md](strings.md#the-windows-file); owner, 2026-12-24,
[decision 0096](../decisions/0096-the-windows-apps-strings-are-a-generated-c-sharp-class.md)).
Windows writes in sentence case, as the catalog does, so no capitals are derived. It is
built with the first screen.

## Building and checking

Windows code is built on Windows: WinUI builds nowhere else. CI is the check; the
owner's virtual machine is where a session iterates before it pushes, and is never
evidence ([tooling.md](tooling.md#the-windows-virtual-machine)). One `windows` job, on GitHub's Windows runner, run when a
change can affect it
([decision 0085](../decisions/0085-the-windows-client-is-winui-3-in-c-sharp.md);
[tooling.md](tooling.md#windows) has its paths). What it runs grows with the slices:

| From | The job runs |
|---|---|
| `server-on-windows` | `hoard-pipe`'s, `hoard-server`'s, `hoard-api`'s and `hoard-query`'s tests on Windows; cargo-deny judges the Windows target |
| `core-on-windows` | `hoard-core`'s tests too |
| `spike-windows-package` | A C# window built with MSBuild, the pinned ffmpeg checked for what the server names, and the package, uploaded as an artifact |
| `windows-supervisor`, `windows-token-store`, `windows-pictures` | `hoard-windows`' tests, from whichever comes first; dav1d built for MSVC, from `windows-pictures` |
| `spike-windows-grid` | On the spike's branch only, in a workflow of its own: the bindings generated, and a C# program that uses them |
| The first app slice | The bindings generated by a release of the generator, and the app |

`hoard-gnome`, `hoard-dev` and `xtask` are not built on Windows: the first needs GTK,
and all three have Unix-only code.

What CI cannot show: its runners are Windows Server with a software graphics card and
no Store extensions, so playback and the look of the real system are the owner's eyes
on a real machine. The server builds `image` with its `nasm` feature, and the runner image
lists no `nasm` (read 2026-12-28), so the job fetches the release's zip, pinned by hash
(owner, 2026-12-28).

**Before a push**, a session builds and tests the crates it changed in the owner's
Windows virtual machine, with `cargo xtask windows-vm`
([decision 0107](../decisions/0107-a-windows-virtual-machine-for-iterating.md)). It may
also type-check one crate at a time in the dev container, with
`cargo check --target x86_64-pc-windows-gnu` and Ubuntu's mingw-w64 (owner, 2026-12-28).
That links and runs nothing, and the target that ships is `x86_64-pc-windows-msvc`. Both
save CI runs and neither is evidence. Not asked yet: keeping the app's C# logic in a plain
.NET library whose tests run on Linux.

**Proposed**, for when there are screens: a smoke test that drives the app with FlaUI
(5.0.0 seen, MIT) and uploads screenshots; a runner has a desktop to
capture: the playback spike's window ran and was pictured on one (2026-12-30), though the
program's exit there failed with `0xC000027B`, not looked into.

## Scope

The basic app, built alongside M3, is what the GNOME app of M2 does
([roadmap](../ROADMAP.md#windows-basic)) and pairing with other libraries. Parity with
the GNOME app follows alongside Android's, in M4.

## Open

| Question | Where it is answered |
|---|---|
| What `hoard-windows` exports beside the function that makes the core; how the app cancels a call (issue #475) | The first app slice |
| Whether `ItemsView` holds 100,000 items, the cost of pictures decoded in Rust, how pixels reach the interface and what bounds the caches | `spike-windows-grid` |
| Whether dav1d builds for MSVC; what the supervisor shares with the GNOME app's; whether CI's runner has a Credential Manager to test against | `windows-pictures`, `windows-supervisor`, `windows-token-store` |
| How the app asks whether a graphics card decodes AV1; that a damaged file's early end is told from a seek near the end; whether the player and the server share one FFmpeg, of the 8.1 series | The first slice that plays a video |
| Whether the Store certifies the app; where a packaged app's files land; which firewall profiles; whether a running app is updated; how a CI build reaches a test machine | `spike-windows-package`; the firewall's profiles are then the owner's |
| What happens when the app and a library are of different versions: the Store updates a friend's app on its own schedule and cannot go back, and a library it hosts is migrated by whatever the Store installs | Not scheduled; before the first release to friends |
| Whether a library should outlive its app | Issue #322 |
| Whether the app is kept able to run outside the Store's package | The owner, after the trial submission |
| The lowest Windows 11 release; Native AOT | The first slice that builds the app |
| The tray icon's library, the credential store's crate, the smoke test's library | Asked of the owner by the slice that adds each |
| Private audience or public by link; the publisher's name | The owner, at the first Store submission |
| What the grid looks like once its spike reports | [windows-screens.md](windows-screens.md#what-the-spikes-may-change), after `spike-windows-grid` |
