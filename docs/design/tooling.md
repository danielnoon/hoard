# Tooling and CI

How the repository is built, checked and merged.

## Layout

| Path | Holds |
|---|---|
| `crates/` | The Hoard crates listed in [core.md](core.md#workspace) |
| `xtask/` | Repository tasks, run as `cargo xtask <command>` |
| `android/` | The Android Gradle project ([android.md](android.md#building-the-core-in)) |
| `flatpak/` | The GNOME app's Flatpak: manifest, desktop file, icon, the pinned Rust toolchain module ([below](#flatpak)) |
| `windows/` | The Windows app's C# solution and its package manifest, once it is begun ([below](#windows)) |
| `strings/` | `catalog.toml`, every user-facing string ([strings.md](strings.md)) |
| `VERSION` | The version a build shows, `dev` as committed ([below](#the-version-a-build-shows)) |
| `deny.toml` | The rules cargo-deny checks dependencies against: licences, bans, sources |
| `.github/` | The workflows (CI, [signing the Android release](#signing-the-android-release)), their scripts, the pull request template, Dependabot's configuration |

Every crate inherits version, edition (2024), licence and repository from
`[workspace.package]` in the root `Cargo.toml`. `Cargo.lock` is committed.

## Build environment

The host is Bazzite, an immutable system; nothing is installed on it. Build tooling runs
inside the container the development sessions run in (Ubuntu 26.10 as of 2026-12-06),
with rustup in the home directory. The GNOME app compiles against the container's GTK and
libadwaita development packages (`sudo apt-get install -y --no-install-recommends
libgtk-4-dev libadwaita-1-dev` in a new one), and its playback against GStreamer's
(`libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libgstreamer-plugins-bad1.0-dev`,
which CI's `check` job installs too). Running it under cargo also needs the plugins the
GNOME runtime has: `gstreamer1.0-gtk4` for the video sink, `gstreamer1.0-plugins-good`,
`gstreamer1.0-plugins-bad` and `gstreamer1.0-libav` for the demuxers and decoders
(`gstreamer1.0-tools` adds `gst-inspect-1.0` and `gst-launch-1.0`, to look). Animations
are decoded with `libglycin` (`libglycin-2-dev libglycin-gtk4-2-dev`, which CI's `check`
job installs too), and playing one under cargo also needs `glycin-loaders` and
`bubblewrap`. The GNOME
app's portal tests run a private bus of their own with `dbus-daemon` (the package of the
same name, which CI's `check` job installs too); they never touch the session's bus. Toolchains
live in `~/.rustup` and cargo tools in `~/.cargo/bin`.

The Rust toolchain is pinned to an exact version in `rust-toolchain.toml`; rustup
installs it on first use, locally and in CI. It is bumped in its own change, so a new
compiler's lints never fail an unrelated pull request; [Dependabot](#dependabot)
proposes each new release that way.

The server's tests make their media with `ffmpeg`, and the server runs `ffprobe` and
`ffmpeg` from the same package, found on the `PATH`. The container has ffmpeg installed
(8.1.2, 2026-12-09; `sudo apt-get install -y --no-install-recommends ffmpeg nasm` in a
new one), and the `check` job of CI installs it before the check. Tests that need it
fail without it. What `ffmpeg` cannot make (a phone's tiled HEIC, a JPEG as Photoshop
writes it) is a real file in `crates/hoard-server/tests/media/`, whose `README.md` gives
each one's source, licence and SHA-256. `nasm` builds rav1e's assembly for the AVIF thumbnails (`image`'s
`nasm` feature); a build without it fails.

One tool has to be installed by hand, once:

```bash
cargo install --locked cargo-deny@0.22.3
```

### Android toolchain

The Android build also runs in the container (owner's choice, 2026-12-06). None of it
touches the host image. The JDK is a package inside the container, so a new container
needs it installed again; everything else lives in the home directory, which the
container shares with the host. Versions are in [dependencies.md](dependencies.md#tooling).

| Piece | Where it comes from |
|---|---|
| JDK 21 | `sudo apt install openjdk-21-jdk-headless`, inside the container |
| Android SDK | Google's command-line tools unpacked to `~/Android/Sdk/cmdline-tools/latest`, then, from the repository's root, `sdkmanager "platform-tools" $(cargo xtask android-sdk)` |
| Rust targets | `rustup target add aarch64-linux-android` (and `x86_64-linux-android` for an emulator) |
| cargo-ndk | `cargo install --locked cargo-ndk@4.1.2` |
| Gradle | Fetched by the wrapper in `android/`, pinned by version and SHA-256 |

Every Gradle run needs `ANDROID_HOME=$HOME/Android/Sdk`, and `cargo` on the `PATH`. The
`android` step of the check command needs all of this too; without `ANDROID_HOME` or
cargo-ndk it fails and says what is missing (owner's choice, 2026-12-08), and
`--skip android` leaves it out.

Inside a development session's container the JVM prints a cgroup warning on standard
output, and the Android Gradle Plugin, which parses the output of `jlink --version`,
then fails with "Could not determine Java version". Setting
`JAVA_TOOL_OPTIONS=-XX:-UseContainerSupport` for the Gradle run avoids it. Seen on
2026-12-06 with OpenJDK 21.0.13; it is a property of that sandbox, not of the project.

An APK reaches the owner's phone with `adb` over wireless debugging, from the container,
which shares the host's network. Pair and connect on the phone's LAN address, which
`adb mdns services` lists; pairing on its Tailscale address failed on 2026-12-07. On
2026-12-08 `adb pair` reported "protocol fault" on both addresses, yet the phone, paired
from this computer the day before, had already connected on its own through mDNS:
check `adb devices` before pairing again.

**The emulator**, for on-screen checks and a pull request's screenshots (owner's choice,
2026-12-10, `android-pairing`). Installed into the same SDK with
`sdkmanager "emulator" "system-images;android-37.0;google_apis;x86_64"` (emulator
37.3.10, the image's revision 8: about 2.4 GB to download, 6 GB unpacked) and made
with `avdmanager create avd -n hoard-api37 -k "system-images;android-37.0;google_apis;x86_64" -d pixel_7`
(1080 × 2400 at 420 dpi, so 411 dp wide). It runs headless on the container's KVM:

```bash
"$ANDROID_HOME/emulator/emulator" -avd hoard-api37 -no-window -no-audio -no-boot-anim -gpu swangle_indirect -no-snapshot -memory 4096
```

- `-gpu swangle_indirect` is needed: with `swiftshader_indirect` the emulator exits
  with a segmentation fault about a minute after it boots (2026-12-10, as with the
  16 KB image on 2026-12-06). Booting takes about 30 seconds;
  `adb shell getprop sys.boot_completed` reads `1` when it is done.
- **The owner's phone may be attached at the same time**, through mDNS. Set
  `ANDROID_SERIAL=emulator-5554` for every `adb` command and every Gradle `connected…`
  task, which would otherwise install on both.
- **The camera.** `hw.camera.back=emulated` in the AVD's `config.ini` gives a plain
  picture; `virtualscene` gives a 3D room (the stock Camera app, and an app's preview,
  show it in a screenshot), whose two posters are `Toren1BD.posters` in the emulator's
  `resources` (`poster.png`, and a second image for the table, which has none by
  default). A QR image put there is a code to scan, but the view cannot be moved
  headless (the virtual sensors do not turn it; it takes the window's keys), and the
  default view shows neither poster, so a code could not be scanned from it on
  2026-12-10. A preview takes several seconds to start (`CameraValidator` retries first).
- A screenshot is `adb exec-out screencap -p > shot.png`. Dark mode is
  `adb shell cmd uimode night yes`; a window 600 dp or wider is
  `adb shell wm size 2400x1080` (or `wm size reset`).
- A 16 KB system is
  `system-images;android-37.2;google_apis_ps16k;x86_64` ([android.md](android.md#16-kb-page-size)),
  2.3 GB to download and 8.2 GB unpacked; it is installed when needed and removed after.
- The debug APK for the emulator needs its ABI:
  `./gradlew assembleDebug -Pabis=arm64-v8a,x86_64`, with the Rust target
  `x86_64-linux-android` installed.

**A server for the emulator** (`android-pair-with-link`, 2026-12-10): build and run
`hoard-server serve --library <dir> --port <port>` on the host (4673 may be taken by
another worktree's server), make links with `hoard-server invite --library <dir> --name
<name> --role <role>` and `hoard-dev device-code --socket <dir>/server.sock`, and
`adb reverse tcp:<port> tcp:<port>`. A link carries the server's tailnet and LAN
addresses, one `to` each; replace them with one `to=http%3A%2F%2F127.0.0.1%3A<port>`
(loopback needs no local-network permission) and open it with `adb shell am start -a
android.intent.action.VIEW -d '<link>'`, or type it with `adb shell input text` (quote it;
wait a few seconds for a long one). `adb reverse tcp:<other> tcp:<port>` gives a second
address for the same server, and a port with no reverse is "No answer".

### Flatpak

The GNOME app's Flatpak is built in CI, not on the owner's machine
([decision 0009](../decisions/0009-flatpak-built-in-ci.md)): a job runs
`flatpak/flatpak-github-actions` inside the GNOME build container and uploads the bundle
as a run artifact. On `main` and on a tag `v*`, a second workflow publishes that bundle to
a remote that an install updates from ([the Flatpak remote](#the-flatpak-remote)).
A local build on the host, with `org.flatpak.Builder`, is for
debugging and uses the same manifest. It and the runtime runs below are the
exceptions to building in the container: `org.flatpak.Builder`, the GNOME SDK and the
app under test are installed as the owner's user Flatpaks, which leaves the host image
untouched. The manifest is `flatpak/dev.beaw.Hoard.yml`; run `cargo xtask
flatpak-sources` before a local build, because the manifest reads the sources file it
writes, and build with `org.flatpak.Builder` as the CI job does.

Throwaway GTK code can be tried on the host without a manifest, with the runtime's own
GTK and graphics driver. Build it inside the SDK, with cargo's home inside the shared
directory because a runtime run does not see the home directory:

    flatpak run --share=network --filesystem=<dir> --command=sh org.gnome.Sdk//51 -c \
      "cd <dir> && . /usr/lib/sdk/rust-stable/enable.sh && CARGO_HOME=<dir>/.cargo-home cargo build --release"

and run the binary inside the platform runtime:

    flatpak run --socket=wayland --socket=fallback-x11 --device=dri --share=ipc \
      --socket=session-bus --filesystem=<dir> --command=<dir>/target/release/<binary> \
      --system runtime/org.gnome.Platform/x86_64/51

The runtime is named in full because it is installed both system-wide and per user.

How the app is compiled in each place (owner's choices, 2026-12-09,
[decision 0051](../decisions/0051-the-flatpak-builds-offline-with-the-pinned-toolchain.md)):

- **The check command** compiles `hoard-gnome` like any crate, against the dev
  container's GTK and libadwaita development packages. Ubuntu 26.10 carries GTK 4.24.1
  and libadwaita 1.10.0, the GNOME 51 runtime's versions.
- **CI's check job** runs in an `ubuntu:26.10` container, pinned by digest and pulled
  through `mirror.gcr.io` ([CI](#ci)), with the same packages, because GitHub's newest
  runner (Ubuntu 26.04) has only GTK 4.22 and libadwaita 1.9. When 26.10's support ends
  (July 2027) the image moves to the next release.
- **The Flatpak build** does not use the SDK's Rust extension (1.98.0 for GNOME 51 on
  2026-12-09, behind the pin). A build-only module installs the pinned toolchain's
  `rustc`, `cargo` and `rust-std` from static.rust-lang.org, checked by sha256. The check
  fails when its version differs from `rust-toolchain.toml`, and `cargo xtask
  flatpak-toolchain` rewrites it. The module turns off flatpak-builder's stripping and
  debug-information extraction: in CI's first build (2026-12-09) they broke
  `libLLVM.so`, and rustc would not load. The module is removed from the finished app
  (`cleanup`); the bundle is about 7 MB. The SDK has `nasm`,
  which rav1e's assembly needs.
- **Crates** reach the Flatpak build, which has no network, through a sources file that
  `cargo xtask flatpak-sources` writes from `Cargo.lock` just before the build, in CI
  and before a local build. It is not committed. Every crate comes from crates.io
  ([below](#dependency-checks)), so the file is `Cargo.lock`'s packages and checksums
  rewritten as Flatpak sources.
- **The CI images** of the check job and the Flatpak job are pinned by digest. Dependabot
  cannot update a workflow's container reference, so the hygiene pass refreshes them
  ([dependencies.md](dependencies.md#tooling)).
- **Flatpak's installation in the Flatpak job** is a volume, not part of the container's
  own filesystem. The build updates the image's SDK from Flathub, and the update moves
  the old SDK's directory, which came with the image. The container's overlay filesystem
  refuses to move such a directory ("Invalid cross-device link") unless the runner's
  kernel has overlay's `redirect_dir` on, and GitHub's runners have it on in Azure and
  off in AWS: without the volume the job failed on every runner in AWS, about one run
  in seven. Docker fills the volume from the image when it creates the container, which
  adds 20 to 30 seconds to the job.

### Windows

The server and the core are built and tested on Windows; the app is designed and not built
([windows.md](windows.md#building-and-checking) says what the job runs from which slice).

- **Windows code is built on Windows**: in CI's `windows` job, which is the check, and
  for iteration in [the virtual machine](#the-windows-virtual-machine). WinUI 3 builds only on Windows
  and does not run under Wine or Proton, and the Rust parts are not cross-compiled from
  Linux with cargo-xwin. The `windows` job builds and tests
  ([below](#ci)); a session reads its run, as it reads the check's. Before a push it may
  type-check one crate for `x86_64-pc-windows-gnu` in the dev container, with mingw-w64
  (`sudo apt-get install -y --no-install-recommends gcc-mingw-w64-x86-64`), which is never
  evidence ([windows.md](windows.md#building-and-checking)).
- **A look at the app**, once there is one, is the job's package, installed on the owner's Windows 11
  machine or in a virtual machine on Bazzite. A session cannot do that: it asks the
  owner, and says what it could not see.
- **The `windows` job**, on GitHub's `windows-2025` runner, runs clippy and the tests of
  `hoard-pipe`, `hoard-api`, `hoard-query`, `hoard-server`, `hoard-core`, `hoard-supervisor`
  and `hoard-windows`, when a change can affect them
  ([path filters](#path-filters)). It fetches nasm, which rav1e's assembly needs and the
  runner lacks, and an ffmpeg for the tests, each pinned by hash
  ([dependencies.md](dependencies.md#windows)). The app will be built with MSBuild, not
  `dotnet build`, whose resource step was read to fail on WinUI projects; the playback spike's
  unpackaged one was built there with `dotnet publish` and `EnableMsixTooling` (2026-12-30). The runner is Windows Server with a
  software graphics card and no Store extensions: it proves the build and the tests,
  not playback.
- **Its tests run from PowerShell.** The workflow's default shell is Git's bash, whose
  children can write whatever an access list says when the user is an administrator, as the
  runner's is: the tests of a folder that cannot be written failed there and pass from
  PowerShell (2026-12-28).
- **Line endings.** `.gitattributes` has git write every text file with line feeds on every
  system. The runner's git writes CRLF otherwise, which changes the migrations' SQL and the
  API document under their tests.
- **Dependabot** gains a `nuget` entry for `windows/`, with the first C#.
- **Not every crate builds there.** `hoard-gnome` needs GTK, and it, `hoard-dev` and
  `xtask` have Unix-only code. The job names the crates it tests and never passes `--workspace`.

### Development sessions

Properties of the owner's setup, not of the project, as the sessions of M0 met them
(2026-12-06 to 2026-12-08).

- A session runs inside the container, in its own worktree under `.claude/worktrees/`
  (git-ignored).
- Each worktree has its own `target/`, and build output is what fills the disk: on
  2026-12-23 the worktrees' `target/` folders held 10 to 78 GB each, the app had kept
  three finished worktrees for reuse with theirs intact, and the disk was full with a
  session still building. A session deletes its build output once its pull request
  has merged (`run-track`, "After the merge").
- A session's shell command can be refused for what it contains, not for what it does.
  Four M0 sessions had commands refused that mixed git with other commands, long
  pipelines or heredocs, or that named `.github`; on 2026-12-08 the same kinds of
  command ran. When one is refused: use the file tools for the file, run git as single
  plain commands, and put a longer script in the scratch directory and run it from
  there.
- `distrobox-host-exec <command>` runs a command on the host, where the Flatpak
  runtimes and the desktop session are. The `spike-flatpak-background` session used it
  with the owner's leave for that slice's debugging and testing (2026-12-06); ask the
  owner before using it in another slice.
- A window opened on the host gets no frames while the screensaver is active, so code
  driven by the frame clock stalls.
- `pkill -f <pattern>` kills the calling shell when the pattern matches its own command
  line.

#### The development copy

A development copy of the GNOME app lets a session show the owner a change on their
desktop within about a minute, beside their installed Flatpak and away from their
library ([gnome.md](gnome.md#development-copy),
[decision 0078](../decisions/0078-a-development-copy-of-the-gnome-app.md)). It is for
quick iterations and the owner's feedback, **never evidence**: what a slice claims works
is shown by CI, whose Flatpak is the check, and "Done means evidence" in `AGENTS.md` is
unchanged. A pull request's screenshots and "Not verified" are written as before.

- It runs in the session container (owner's choice, 2026-12-17): cargo builds it there,
  and its window shows on the owner's desktop through the Wayland socket the container
  shares. It needs no `distrobox-host-exec`.
- `cargo xtask gnome-dev` builds it and restarts it; `hoard-dev seed` fills its library.
  The copy runs detached, so the command returns once its window's name is on the
  session bus, printing the log's path, `~/.local/state/hoard-devel/dev-copy.log`
  (truncated at each start), and the seconds from the command to the new window. Measured
  on 2026-12-17: a restart with nothing to build about 0.5 s; after a change to
  `hoard-gnome` about 3 s; a first build after the server or the core changed about
  25 s. Both count as
  one build: one at a time, with a time limit, and never beside another
  build of the same session.
- Showing its window on the owner's desktop needs the owner's leave, asked in the plan
  of the slice that does it.
- There is one development copy on the desktop at a time, shared by every worktree,
  because it has one app id: the last session to restart it wins. A library left by a
  worktree with newer migrations will not open: `cargo xtask gnome-dev --fresh`, then
  the seed. A session stops it (its `quit` action) when it is done with it.
- It differs from the Flatpak in what the container provides: `ffmpeg`, GStreamer's
  plugins, no sandbox. What it shows of formats and playback is checked in CI's
  Flatpak.
- Seen on 2026-12-17 (`gnome-dev-profile`): it runs beside the running Flatpak on its
  own server and library; an incremental build of `hoard-gnome` alone took about 10
  seconds; Mesa in the container cannot open the owner's NVIDIA card ("failed to create
  dri2 screen"), so GTK draws with llvmpipe, in software, and may feel slower than the
  Flatpak.
- Seen on 2026-12-17 (`dev-seed`), with the debug server: `hoard-dev seed` commits its
  42 items in about 16 s, and the server makes them ready (thumbnails) over about 100 s
  more; `seed --reset` waits for that before it empties the library.

#### The Windows virtual machine

A Windows 11 virtual machine on the owner's computer lets a session build and test
Windows code in minutes, without a CI run for each try
([decision 0107](../decisions/0107-a-windows-virtual-machine-for-iterating.md)). Like the
development copy it is for iteration, **never evidence**: what a slice claims works on
Windows is shown by CI's `windows` job, and "Done means evidence" in `AGENTS.md` is
unchanged.

`cargo xtask windows-vm` (`xtask/src/windows_vm/`, its PowerShell in `xtask/windows-vm/`)
runs it. Seen on 2026-12-28, on Windows 11 Pro (build 26300) as the owner installed it:

- `start` had SSH answering in about 15 seconds, and `stop` took 7. `provision` took 4
  minutes. The disk file was 21 GiB with the toolchain and its snapshot.
- `run -- cargo test -p hoard-query` built and tested an unpushed commit with an
  uncommitted change, from a machine that was off, in 53 seconds with nothing built
  before, and a failing test failed the command. The first push after a `reset` sends the
  whole history: `run -- cargo --version` then took 40 seconds.
- A second `run`, a `stop` and a `reset` were refused while one held the lock. A run
  ended at its limit left none of its processes; one interrupted on this side
  (Ctrl-C) leaves them until the next `run`, which ends them first.
- `reset` took the disk back to the toolchain with no build output.
- A connection without the key was refused, and offered no password. The port listened
  on 127.0.0.1 alone.
- With an empty disk, `stop` gave up after 10 minutes on a machine that takes no notice
  of its power button.

- **It runs in the session container**, under the container's QEMU with KVM, as the
  development copy runs there; nothing is installed on the host and it needs no
  `distrobox-host-exec`. Seen on 2026-12-28: the container has QEMU 11.0.3, OVMF 2026.05
  and `/dev/kvm`, and a machine with UEFI firmware started there with KVM on, listened
  on a port forwarded from 127.0.0.1 and answered QMP. Windows 11's TPM 2.0 is
  `swtpm` (0.10.1, installed with the owner's leave on 2026-12-28; `sudo apt-get install
  -y --no-install-recommends swtpm` in a new container). GNOME Boxes, a Flatpak on the host, is not used.
- **Its size**: 4 of the computer's 12 cores, 8 of its 31 GB of memory, and a 64 GB
  disk, Windows 11's minimum, in an image that grows as it fills and gives freed blocks
  back. The snapshot is kept in the same file, which can therefore pass 64 GB; `status`
  prints its size. Its files are in `~/.local/share/hoard-windows-vm/`, outside every worktree, which on
  the owner's computer is a link to `/var/mnt/games/hoard-windows-vm`, a folder on the
  larger drive with btrfs's copy-on-write turned off (owner's request, 2026-12-28; if
  that drive is not mounted, `status` says absent): the disk, the
  firmware's variables, the TPM's state, the key pair, the lock and QEMU's sockets.
- **Its devices** (owner's choices, 2026-12-28): Secure Boot firmware with Microsoft's
  keys (OVMF's `ms` variant), an NVMe disk and an e1000e network card, whose drivers come
  with Windows (seen 2026-12-28), so no driver is downloaded.
- **Its account** is one local administrator, `vm` (owner's choice, 2026-12-28: the
  machine may serve the owner for other things too), so
  that a session can provision it over SSH. A session signed in with the key has an
  administrator's full rights (seen 2026-12-28).
- **Its disk is not encrypted** (owner's choice, 2026-12-28). Windows 11 had begun
  encrypting it by itself; `setup.ps1` turns that off, because it slows builds and a lost
  TPM state would lock the disk. Nothing private is kept in the machine.
- **What is the owner's**: the Windows image and its licence (Microsoft's Windows 11
  ISO, owner's choice, 2026-12-28), installing Windows, the account and its password,
  and putting the machine's public key among the account's authorized keys. A session
  does none of them. The key pair is made by the command, during the owner's steps. No password and no private key is written into the repository, a
  log or a message. The owner's steps end with `setup.ps1`, which turns the SSH server on.
- **A session reaches it over SSH**: Windows' own OpenSSH server, its port 22 forwarded
  from `127.0.0.1:2222` and from no other address, by QEMU's user networking. The
  container shares the computer's network (seen 2026-12-28), so any program on the
  computer can reach that port, and needs the key. Password sign-in is turned off; the key pair is
  for this machine alone and the commands pass it themselves, so the owner's `~/.ssh` is
  not changed. The guest reaches the internet, which rustup and cargo need, and by the
  same network it reaches whatever listens on the computer's 127.0.0.1, through 10.0.2.2.
- **Code reaches it by `git push`** over that connection (owner's choice, 2026-12-28),
  into a repository on the machine's own disk, with the uncommitted changes to
  tracked files, in one commit made for the push. Untracked and ignored files are never sent. Unpushed work can be tried, the machine holds no GitHub credentials, and
  Windows' build output never lands in a worktree.
- **Its toolchain follows the `windows` job's**: Visual Studio Build Tools 2022 with the
  C++ workload and the Windows 11 SDK (the runner has Visual Studio Enterprise 2022
  17.14, read 2026-12-28), rustup with the toolchain `rust-toolchain.toml` pins, Git, and
  the nasm and ffmpeg the job pins. A PowerShell script in the repository installs
  them unattended; the owner allowed each download on 2026-12-28 and accepted Build Tools' terms. Microsoft's
  download page (read 2026-12-28) asks for a Visual Studio licence for Build Tools
  except to build open-source dependencies: accepting its terms is the owner's. It
  differs from the runner all the same: Windows 11 where the runner is Windows Server
  2025, and Build Tools where the runner has Enterprise.

`cargo xtask windows-vm` is how a session uses it:

| Command | Does |
|---|---|
| `create --iso <path>` | Makes the disk, the TPM's state and the key pair, opens Windows' installer in a window and prints the owner's steps (`xtask/windows-vm/owner-steps.txt`). Refused when a disk is there. Run for the owner's steps only |
| `provision` | Installs the toolchain over SSH, in at most 90 minutes, shuts Windows down and takes the snapshot `reset` returns to. Where there is one already, the machine must be off and it starts from that; the old one is replaced only when the script succeeded, and the new one is taken before the old is deleted |
| `status` | Says which holds: absent (no disk image), off, starting, ready, or in use and by which worktree |
| `start` | Starts the machine without a window and returns once its SSH server answers, within 5 minutes. With `--window`, and the owner's leave, its screen shows on the owner's desktop; refused while the machine is running |
| `run [--limit <minutes>] -- <command>` | Takes the lock, starts the machine if it is off, ends what an earlier run left, sends the worktree, and runs the command in it, for at most 30 minutes unless `--limit` says otherwise. It fails when the command does, naming its status, and leaves the machine on |
| `stop` | Asks Windows to shut down (over SSH, or by the power button where SSH does not answer or the request fails), asks again every 30 seconds, and waits 10 minutes for QEMU to exit. It never kills it: it says its process id and gives up. Refused while a `run` holds the lock |
| `reset` | With the machine off and the lock free, returns its disk to the snapshot taken after provisioning |

The rules:

- **One session at a time.** Every command but `status` holds a lock while it works, so
  `run` holds it for as long as its command runs; a second one is refused and told which
  command and worktree hold it.
- **The command** is one program and its arguments, run by Windows PowerShell in the
  machine's repository, each argument taken literally. Refused are an argument that holds
  a double quote, an empty one, and one that holds white space and ends in a backslash:
  Windows PowerShell 5.1 passes each on wrongly. The commit sent and the number of
  untracked files left behind are printed first. A file added with `git add -N` alone
  stops the sending: add it or unstage it.
- **Permissions stop it**, as they do on CI's runner. A sign-in over SSH has an
  administrator's privileges to back up, restore and take over files turned on, which
  write past any access list; `run` turns them off for its command
  (`xtask/windows-vm/drop-privileges.ps1`). Without that, on 2026-12-28,
  `hoard-server`'s test of a library that cannot be written failed in the machine alone.
- **It has no Credential Manager over SSH.** On 2027-01-02 `CredReadW` and `CredWriteW`
  failed there with `ERROR_NO_SUCH_LOGON_SESSION` (1312), so every test in
  `hoard-windows`' `secrets.rs` that reaches it fails in the machine. CI's `windows` job decides those.
- **Its status** reaches the session as it is from 0 to 254. SSH carries no more, and 255
  is its own, reported as the connection having failed; a status outside that is printed
  in full on the error stream and becomes 1.
- **Ending a run** (at its limit, or as the next `run` or `provision` begins) reaches the
  processes still in its tree; one whose parent has already exited is not among them.
- **It is one build.** A run in the machine counts as the session's one build at a time,
  never beside a build of the same session in the container, and the machine counts
  among the sessions building at once.
- **Runs are aimed**: named crates, never `--workspace`, which does not build on
  Windows ([above](#windows)).
- **Off when unused.** The session that started it stops it when it is done, which gives
  its memory back.
- **Absent means CI.** When `status` says absent, the
  session pushes and reads the `windows` job as before. It does not create the machine:
  that begins with the owner's steps.
- **`reset` when it misbehaves.** The snapshot holds the provisioned toolchain and no
  build output, so the next build is a full one. A session may reset it without asking
  (owner's choice, 2026-12-28), so nothing is kept in the machine that would be missed.
- **A look at the app** in it is the owner's eyes. This is the virtual machine
  [windows.md](windows.md#who-it-is-for) says the owner tests in: its window shows on
  the owner's desktop with the owner's leave, as the development copy's does, it draws in software,
  and playback is judged on the real machine ([windows.md](windows.md#who-it-is-for)).

## The check command

`cargo xtask check` runs the checks CI runs, but for building the Flatpak, testing its
remote and checking the release APK's version and signature. Steps run in order and the
command stops
at the first failure.

CI is where it runs. A development session never runs it, nor any workspace-wide build,
lint or test, on the owner's machine: with several sessions at once those runs brought
the machine down
([decision 0054](../decisions/0054-the-full-check-runs-in-ci.md)). A session runs what
is aimed at the code it is changing, pushes, and reads the result on the track's pull
request, which is open as a draft from the track's first push.

| Step | What runs |
|---|---|
| `strings` | `strings/catalog.toml` follows the [catalog's rules](strings.md#the-catalog) and every file generated from it matches what `cargo xtask strings` would write |
| `licences` | `android/app/aboutlibraries/` holds what `cargo xtask licences` would write: the entries for the Rust crates the core ships ([below](#the-check-command)). Needs no Android toolchain |
| `openapi` | `crates/hoard-api/openapi.json` matches what `hoard-server openapi` prints ([server.md](server.md#openapi-document)) |
| `flatpak` | `flatpak/rust-toolchain.json` names the version in `rust-toolchain.toml`'s channel, and `Cargo.lock` holds only crates.io packages ([Flatpak](#flatpak)) |
| `fmt` | `cargo fmt --all --check` |
| `clippy` | `cargo clippy --workspace --all-targets --locked -- -D warnings` |
| `test` | `cargo test --workspace --locked` |
| `deny` | `cargo deny --all-features check licenses bans sources` ([below](#dependency-checks)) |
| `android` | `cargo xtask android`: `./gradlew assembleDebug` in `android/`, then a check that the APK holds the core's library and the [16 KB page-size check](android.md#16-kb-page-size) on it, the same for the minified APK of `./gradlew assembleRelease`, then `./gradlew testHttpTestingUnitTest`, the [HTTP contract suite](android.md#the-contract-suite-from-kotlin) against the OkHttp client on the host's JVM |
| `slices` | `docs/slices/` holds no files |

- `--skip <step>` leaves a step out and may be repeated.
- `cargo xtask strings` regenerates the string files from the catalog; the `strings`
  step names the stale files and says to run it. It formats the GNOME module with
  `rustfmt` from the pinned toolchain.
- `cargo xtask licences` writes AboutLibraries' entries for the Rust crates the app
  ships ([android-screens.md](android-screens.md#about-hoard)) into
  `android/app/aboutlibraries/`, which the app's Gradle build reads as the plugin's
  `configPath`. The crates are those `cargo tree --package hoard-core --target
  aarch64-linux-android --edges normal --prefix depth --no-dedupe` lists (x86_64's graph is
  the same for these crates; the package's own features only, so the desktop's `reqwest`
  is not in it): normal dependencies, without the workspace's own crates and without proc
  macros and what only they build on, which are not in the library. `cargo metadata
  --filter-platform aarch64-linux-android` describes them. For each crate it writes
  `libraries/<name>.json` (`uniqueId` `rust:<name>`, `name`, `artifactVersion`, `website`
  from `repository`, else `homepage`, and `licenses`); two versions of a crate are
  `<name>@<version>`. Where the crate's own directory holds `LICENSE*`, `LICENCE*` or
  `COPYING*` files (any case), their text goes into `licenses/<hash>.json`, named by a
  hash of the text, so crates that ship the same text share one licence, and the library
  names that licence, so a copyright line the licence requires is shown; else the library
  names the SPDX ids of its `license` expression (split at `OR` and `AND`; the exception
  after a `WITH` is left out), whose standard texts AboutLibraries' plugin knows and
  fetches at build time. The output is sorted and stable, and files no longer produced
  are removed. The `licences` step does the same in memory and fails, naming the files
  that differ, when the committed ones are not what it makes.
- `cargo xtask openapi` rewrites the OpenAPI document by running `hoard-server openapi`;
  the `openapi` step runs the same and, when the file differs, says to run it. xtask
  runs the server's binary rather than linking the server, so its other commands do not
  compile the server.
- `cargo xtask flatpak-sources [--output <path>]` writes `flatpak/cargo-sources.json`
  from `Cargo.lock`: per package an archive of its `.crate` from static.crates.io with
  its checksum and a `.cargo-checksum.json`, and a cargo configuration that points
  crates.io at them. It refuses a package from any other source, naming it. The file is
  git-ignored. The `flatpak` step runs the same in memory.
- `cargo xtask flatpak-toolchain` rewrites `flatpak/rust-toolchain.json` for the channel
  in `rust-toolchain.toml`, reading each component's sha256 from static.rust-lang.org
  with `curl`. The `flatpak` step fails, saying to run it, when the file's version is
  not the channel.
- `cargo xtask android` runs the `android` step on its own. With `--apk <path>` it
  checks that APK instead of building one, runs no tests, and needs no Android
  toolchain.
- The `cargo xtask` alias builds with `--locked`, as do the steps, so a `Cargo.lock`
  that does not match the manifests fails the check. After changing a dependency, run
  `cargo check` once to update the lock file.
- The `slices` step is enforced when the checked-out branch is `main` or when
  `--for-main` is given. On a track's branch without the flag it reports itself skipped,
  because a slice file is meant to exist there. CI gives `--for-main` on `main`, on
  a tag and on a pull request that is ready for review, and leaves it out on a draft
  ([CI](#ci) says how it tells).

### Dependency checks

The `deny` step runs cargo-deny's licences, bans and sources checks against `deny.toml`
(issue #1, owner's choices, 2026-12-08):

- Only the platforms Hoard builds for are judged: x86_64 and aarch64 Linux, and the two
  Android targets, and x86_64 Windows. Crates that only macOS would compile are not. A new
  platform adds its targets to `[graph]`.
- **Bans.** Two versions of one crate are a warning, not a failure: they are common and
  mostly up to upstream, and failing on them would fail Dependabot's pull requests. The
  hygiene pass reads the list. A wildcard version requirement fails; workspace crates,
  which depend on each other by path and are unpublished, are allowed one.
- **Sources.** Every crate comes from crates.io; another registry or a git dependency
  fails.
- **Advisories** are not part of the check, because they change without the repository
  changing ([decision 0026](../decisions/0026-advisories-read-in-the-hygiene-pass.md)).
  Known vulnerabilities arrive through Dependabot's alerts and security updates
  ([below](#dependabot)); `cargo deny --all-features check advisories`, which also
  reports unmaintained, unsound and yanked crates, is run by the hygiene pass.

**Licences.** `deny.toml` is an allow-list. A dependency whose licence is not on the list fails the
check, which is how GPL and AGPL are rejected. A new licence is added to the list only
after checking it against the rules in [dependencies.md](dependencies.md). MPL-2.0
(UniFFI) and `Apache-2.0 WITH LLVM-exception` (`target-lexicon`, through UniFFI's
binding generator) are on the list (owner's choice, 2026-12-08, over an exception per
crate), and so is BSD-3-Clause, for `matchit`, axum's router (owner's choice,
2026-12-08). LGPL is never allowed outright: a dynamically linked LGPL crate gets its own exception entry.
Workspace crates are checked too.

## Tests and time

No test waits a fixed time
([decision 0056](../decisions/0056-no-test-waits-a-fixed-time.md),
[0058](../decisions/0058-the-no-fixed-waits-lint-is-a-track-of-its-own.md)). It waits for the
state or event it checks, and a time appears only as a generous bound that turns a hang
into a failure.

That bound is `HANG`, 60 seconds: `hoard_server::scratch::HANG` in the server's tests,
`hoard_core::http::testing::HANG` in the core's and the GNOME app's. CI's runners stall for
seconds at a time (a run on 2026-12-18 missed five-second bounds in tests that take a
tenth of a second), so a test does not write a shorter one of its own. Where a slower path
must not pass for the right one (a close by an idle limit, a stop by its deadline), the
test makes that other limit far longer than `HANG` rather than `HANG` shorter.

| The test needs | It uses |
|---|---|
| To see that something happened | The listener's next state, an event on a stream, or a channel the fake signals |
| To force an order between two things | A gate or hook in a fake, which holds one side until the test lets it go; in the core, `http::testing::RequestGate` through a `GatedClient` |
| To see that something did not happen | A sentinel: an action whose effect must come after anything the test rules out. The test waits for the sentinel's effect and asserts that nothing came before it |
| Code that waits, retries or expires | tokio's paused clock (`#[tokio::test(start_paused = true)]`), or a clock the code is given |
| Two ids or times that differ | An id or clock source the test controls |
| To look at a state nothing announces | A poll inside a deadline: look, sleep a few milliseconds, look again |

A paused-clock test that does real socket I/O against the server holds only while the
server's blocking work runs under `spawn_blocking`, which holds back the clock's
auto-advance; work on a plain thread would let the clock jump while the test waits for it.
A socket that wakes a spawned task does not hold the clock back either: it can jump to the
next timer before the task runs. So a test that measures an interval on the paused clock
drives the handler in process (`TestServer::device`, `TestServer::network`), as the
keep-alive test does.

The one exception is a test of a time limit itself (the HTTP timeouts, the shutdown
deadline, a backoff), which measures elapsed time against that limit.
Its clock starts before whatever starts the limit; started after, on the far side of a
socket, it reads short by however long the machine took in between (#160 and the failure of
run 51196972665 on `main`, 2026-12-22). It runs on the paused clock where it can. On the
real clock, an upper bound is only as tight as telling the two outcomes apart needs.

Review and the lint hold the rule. An implementer writes tests to it, and a slice's
reviewer reports a fixed wait as a defect.

**The lint**: a `clippy.toml` at the repository root names `tokio::time::sleep`,
`tokio::time::sleep_until` and `std::thread::sleep` under `disallowed-methods`, so the
`clippy` step fails on any of them, in test targets too. Each production sleep, each
poll's sleep and each fake's sleep carries `#[allow(clippy::disallowed_methods, reason =
"...")]` on the narrowest item that silences it (the statement, the `let`, or the match
arm; never a function, module or crate), with a reason that says what the sleep is for. A
new sleep carries its own. The lint cannot see an absence wait written as a short
`timeout()`, and does not read Kotlin; those stay with review.

## CI

Three workflows. `.github/workflows/ci.yml` is the check: it runs on every pull request,
drafts included, on every push to `main` and on every push of a tag `v*`. The other two
start from a passed run of it: `.github/workflows/publish-flatpak.yml` publishes what a run
on `main` or of a tag built ([the Flatpak remote](#the-flatpak-remote)), and
`.github/workflows/sign-android.yml` signs what a tag's run built
([the Android release](#signing-the-android-release)) and attaches it to the tag's release
([the release's files](#the-releases-files)). CI runs when a pull request is opened or reopened, at each
push to it, and when a draft is marked ready. Third-party actions are pinned by commit hash. A new push to a pull request
cancels the run still in progress for it; a run on `main` or on a tag is never cancelled
by a newer push. A tag's run restores and saves no cache, so it is slower
([why](#signing-the-android-release)). A tag's run and the run of the commit it names do
not cancel each other: the concurrency group of a push is its ref and its commit.

| Job | Runs | Does |
|---|---|---|
| `changes` | Always | Feeds the changed paths to `.github/scripts/changed-areas.sh`, which decides which optional jobs are needed, and decides whether the run is given `--for-main`. Tests [the version script](#the-version-a-build-shows) and [the check that a commit was a tip of `main`](#what-a-release-must-pass), and fails the run for a tag that is not a release |
| `check` | Always | `cargo xtask check --for-main --skip deny --skip android` (without `--for-main` on a draft pull request), with the build cached, in an `ubuntu:26.10` container pinned by digest and pulled through `mirror.gcr.io`, with the GTK, libadwaita, GStreamer and glycin development packages ([Flatpak](#flatpak)) and `dbus-daemon` ([Build environment](#build-environment)) |
| `deny` | Always | The `deny` step's command, run by cargo-deny's release binary at the version `CARGO_DENY_VERSION` names, against the same `deny.toml` |
| `android` | When `changes` says so | `cargo xtask android`: builds the debug and release APKs, checks each for 16 KB page size, and runs the HTTP contract suite on the JVM. Fails unless the release APK carries [the run's version](#the-version-a-build-shows), and tests [the check that says so](#what-a-release-must-pass). Then tests [the signing script](#signing-the-android-release) on the release APK with a throwaway key, and uploads the unsigned APK and its `mapping.txt` as the run artifact `hoard-android-unsigned`. Gradle and its plugins are fetched in a step before, tried three times; nothing that builds or tests is retried |
| `windows` | When `changes` says so | On `windows-2025`, with the build cached: `cargo clippy --all-targets -- -D warnings` and `cargo test` for `hoard-pipe`, `hoard-api`, `hoard-query`, `hoard-server`, `hoard-core`, `hoard-supervisor` and `hoard-windows`, named one by one ([Windows](#windows)). It is stopped after 45 minutes, since a hung test would hold it for hours |
| `flatpak-sources` | When `changes` says `gnome` | `cargo xtask flatpak-sources`, uploaded as a run artifact |
| `flatpak` | When `changes` says `gnome` | Builds `flatpak/dev.beaw.Hoard.yml` offline in the pinned GNOME 51 image, fails unless `hoard-gnome` and `hoard-server` are in `/app/bin`, fails unless `hoard-server --version` inside the build shows [the run's version](#the-version-a-build-shows), and uploads the bundle as a run artifact |
| `flatpak-remote` | When `changes` says `gnome` | Runs `.github/scripts/test-flatpak-remote.sh` with that bundle, on the plain runner: publishes to a web server on the runner with a key made for the run, and installs and updates from it ([the Flatpak remote](#the-flatpak-remote)). Fails unless the bundle carries [the run's version](#the-version-a-build-shows), and tests [the check that says so](#what-a-release-must-pass) |
| `ci` | Always, last | Fails if any job above failed or was cancelled; a skipped job counts as passing |

`check`, `deny` and `android` together are exactly `cargo xtask check --for-main`, on
anything but a draft.

Whether a pull request is a draft is asked of GitHub when the run starts, not read from
the event that started it. A push and "ready for review" made together each start a
run, and the one left running can be the push's, whose event still says draft: read
from the event, that run skipped the `slices` step on a ready pull request (2026-12-10,
run 48680217759). When the answer is anything but "draft", the run is given
`--for-main`.
The `deny` step is split out because the check job's container has no cargo-deny, and
the Android step because it needs its own toolchain and runs only when a change can
affect the app.

No job pulls from Docker Hub without logging in (issue #257,
[decision 0070](../decisions/0070-ci-pulls-nothing-from-docker-hub.md)). Docker Hub
limits pulls without a login per IP address, and GitHub's runners share their
addresses, so other people's jobs spend the limit: on 2026-12-16 a run lost its `check`
and `deny` jobs to it. A container job's image is pulled before any step runs, so no
cache can help.

- The check job pulls Docker Hub's official `ubuntu` image through `mirror.gcr.io`,
  Google's mirror of Docker Hub, by the same digest. A new digest for the hygiene pass is
  read from Docker Hub's tag and used with the mirror's name. The Flatpak job's image is
  on ghcr.io.
- The `deny` job reads the version from `CARGO_DENY_VERSION` in `xtask/src/check.rs`,
  downloads that release's x86_64 musl binary from cargo-deny's GitHub releases, checks
  it against the sha256 published with it, and runs the `deny` step's command. The
  constant is the one pin of cargo-deny's version, for the check command and CI alike;
  the job fails if it cannot read it.
- A new action or image that would pull from Docker Hub is put to the owner with this in
  mind.

### The version a build shows

A release's tag gives both apps' About, the server's version and Android's `versionCode`
their number ([decision 0103](../decisions/0103-the-version-shown-comes-from-the-release-tag.md)).

The file `VERSION` at the repository's root holds the version a build shows. It is
committed holding `dev`, so a local build needs nothing. In CI the `android` and `flatpak`
jobs write over it in their checkouts before they build; the `check` job does not, because
nothing it makes is shipped. All three builds read the file, the Flatpak's included, whose
sandbox gets the source tree but no environment: the crates through `hoard_api::VERSION`,
and the Android app's Gradle build ([android.md](android.md#building-the-core-in)). The
crates' own version in `Cargo.toml` is not shown anywhere. The Flatpak also installs the
file, as `/app/share/hoard/VERSION`, so that its version can be read without running it
(owner's choice, 2026-12-28); the APK states its own.

`.github/scripts/version.sh` holds the rule, and `test-version.sh` tests it:

| The run is of | Version | `versionCode` |
|---|---|---|
| A tag `vX.Y.Z`, each number 0 to 999 without leading zeros, from `v0.0.2` | `X.Y.Z` | X × 1,000,000 + Y × 1,000 + Z |
| Any other tag | None: the `changes` job fails, before anything is built | None |
| Anything else: a pull request or a branch | `dev-<commit>`, the first 8 characters of the pull request's head or of the pushed commit | 1 |
| A build on a computer | `dev` | 1 |

There are no pre-release tags. Nothing refuses a tag lower than the last release's: a
phone refuses to install such an APK over a newer one by itself. The tag's name reaches
the script through `GITHUB_REF_NAME` alone, never through an expression in a script.

#### What a release must pass

A tag's CI run uses the workflow of the commit it names, so an old commit's run may check
no version. The two workflows that hold a signing key therefore check for themselves,
with `main`'s copy of the scripts and before the step that is given the key. Each check
that does not pass fails the job:

| Check | [Signing the APK](#signing-the-android-release) | [Publishing `stable`](#the-flatpak-remote) |
|---|---|---|
| The tag is a release's, by `version.sh` | Yes | Yes |
| The commit is or was the tip of `main`: `release-guard.sh tip` | Yes | Yes, and for `main` too |
| The build carries the tag's version | `release-guard.sh apk`: `versionName` and `versionCode`, read with `aapt2` | `release-guard.sh flatpak`: the version file, read with `ostree` |

`.github/scripts/release-guard.sh` reads the builds as data and runs nothing of them. What
is missing, empty or unreadable is refused. So `v0.1.0`, whose APK says 0.0.0, is refused
by both workflows, and `v0.2.0` by the publishing one, because its bundle was built before
the Flatpak held the file; both were published before these checks. What `main` publishes
to the branch `main` is no release, and its version is not checked.

This holds for a signing or publishing run that a CI run starts, a rerun of an old CI run
included. Rerunning an old run of either workflow itself uses that run's own copy of the
workflow, which for a run from before these checks has none of the version. GitHub allows
it for 30 days, and it can only handle the same build again (GitHub's documented behaviour,
not tried).

`.github/scripts/test-release-guard.sh` tests it: `tip` on a repository it makes, `apk` and
`flatpak` on the builds of the CI run, each with the run's version and with another. The
two workflows run only from `main`, so CI does not run them.

**Seen on 2026-12-28:** both workflows refused both tags they were tried with, each with the
key's step skipped. `v0.1.0`, whose CI run was run again, failed at the build's version (runs
52374786562 and 52374786532). `v0.0.2`, a throwaway on a merged branch's commit, failed at the
check of the tip (runs 52378229045 and 52378229191); it was deleted before the rule on tags
went in.

### The Flatpak remote

CI publishes the Flatpak to a Flatpak remote, so that an install updates itself
([decision 0099](../decisions/0099-ci-publishes-the-flatpak-to-a-signed-remote.md);
[decision 0101](../decisions/0101-the-flatpak-remote-is-restored-against-a-record.md);
the choices are the owner's, 2026-12-24).

**Seen on 2026-12-24:**

- The first publication, of `main` at 7eb1ca72 (run 51679988239), after the eleven
  minutes' wait that a failed deployment before it asked for. Pulled from the public
  address with OSTree 2025.7, the commit and the summary verified against the key named
  [below](#the-owners-steps) and were refused with another; the commit names its source,
  and the deployment's address holds the record.
- The script passes its test with the real bundle ([below](#the-script-and-its-test)).
- A pull request's job that names the `github-pages` environment is rejected before its
  first step ("Branch "refs/pull/346/merge" is not allowed to deploy to github-pages due to
  environment protection rules"), and one that does not name it is given an empty secret
  (run 51667893355).
- The second publication, of `main` at 5abb06df (run 51685644973), restored the first one
  from Pages against its record, with no wait. Pulled from the public address, both commits
  verify and the first is the second's parent.

**Seen on 2026-12-25:** the first tag's run, `v0.1.0` at 4a3ddd1f (run 51753877601),
published `stable` and left `main` at the commit it had. Pulled from the public address,
both branches verify, and Flatpak finds `stable` through `hoard.flatpakrepo`.

- **Where.** An OSTree repository of static files, `repo/`, on GitHub Pages at the
  repository's default Pages address, with `hoard.flatpakrepo` beside it, which names the
  address and carries the public key. The remote is public, as the repository is: anyone
  can add it. The file's comment and description say the builds are a developer's own,
  with no promise.
- **Two branches of `dev.beaw.Hoard`.** `main` is the build of the newest commit on
  `main` whose CI run passed, republished after every push to it. `stable` is the build
  of the newest tag `v*`, republished only when such a tag is pushed. A tag alone does it;
  there is no GitHub Release. Neither branch moves when the other is published. More than
  three tags pushed at once start nothing: GitHub makes no event for them.
- **A tag's build is a checked one.** CI runs every job on a push of a tag `v*`, as on a
  push to `main`, and is held to the same rules (`--for-main`).
- **What a pull request gets** is unchanged: the bundle as a run artifact. Nothing of a
  pull request is published.
- **Publishing is a workflow of its own**, `.github/workflows/publish-flatpak.yml`,
  started when a run of the CI workflow ends (`workflow_run`). GitHub runs such a
  workflow from the copy of its file on `main`, with `main` as its ref, whatever commit
  the finished run was of. It goes on only when that run passed, was of a push in this
  repository, and was named `main` or `v...`. The name alone proves nothing, since a tag
  can be called `main` and a branch `v1`. So these checks come before the key is read:
  the run's commit must have been a tip of `main`: `main` as it is or as an earlier pull
  request's merge left it (`git rev-list --first-parent`); and a run not named `main` must
  be named like a release's tag, its bundle must carry that version
  ([what a release must pass](#what-a-release-must-pass)), and GitHub must give the run's
  commit for the tag of that name (`commits/refs/tags/<tag>`, which gives the commit for an
  annotated tag too; tried on 2026-12-24). A run named `main` publishes `main`, one that
  passes the tag's check publishes `stable`. So a commit of a merged branch, although
  `main` holds it as an ancestor, a branch named like a tag, and a tag since moved or
  deleted publish nothing, and the job fails. The steps that hold the key are always ones that reached
  `main` through a pull request. A tag-triggered job that held the key was ruled out for
  that reason: a tag can be put on any commit by anyone who can push, and its run uses
  that commit's workflow.
- **What is published** is the bundle the finished run's `flatpak` job uploaded, the same
  file a pull request's run gets. The job downloads it and treats it as data. It imports
  it into a repository of its own, and refuses one that holds anything but
  `app/dev.beaw.Hoard/x86_64/master`, before the key is on the runner. Then, with the
  key, it commits that build to the remote's branch and signs it (`flatpak
  build-commit-from`). The commit's subject is the commit of `main` the build was made
  from; a build whose content did not change gets a commit too, so the branch always names
  the newest source.
- **Signing.** Flatpak verifies a remote by GPG only (1.18.6). The commits and the
  summary are signed with a key used for nothing else, RSA 4096, with no passphrase
  and no expiry. The owner makes it and keeps a copy offline; no session creates it or
  is given its private half. The public key in the `.flatpakrepo` is exported from the
  imported key by the job, so the two cannot differ.
- **Who can reach the key.** It is the secret `FLATPAK_GPG_KEY` of the `github-pages`
  environment, whose rule admits only the branch `main`. A secret of an environment
  reaches only a job that names the environment, in a run on a ref the rule admits. Only
  the publishing workflow's job names it, and in it only the step that imports the key is
  given the secret. CI's `flatpak` job, which runs the build and so every crate's build
  script, has no key. The publishing job checks out `main`'s copy and no code of the
  finished run. A fork's run gets no secret at all. This holds as long as `main`'s
  protection does: a person, or a session with the owner's credentials, who could merge
  a changed publishing workflow could read the key, and an administrator can lift the
  rules.
- **Where the job runs.** On GitHub's plain runner, with the distribution's `flatpak`,
  `ostree` and `gpg` packages, not in the Flatpak build's image: nothing third-party
  runs beside the key. The key is imported by `gpg --batch --import` into a GnuPG home
  in the runner's temporary directory, which is removed before the site is uploaded.
- **Permissions.** The job has `pages: write` and `id-token: write`, which deploying
  to Pages needs, `actions: read` for the finished run's artifact, `deployments: read`
  for the record, and `contents: read`. No job writes to the repository.
- **Deploying.** GitHub's own `actions/upload-pages-artifact` and
  `actions/deploy-pages`, pinned by commit ([dependencies.md](dependencies.md#tooling)).
  The artifact's name carries the run's attempt, because `deploy-pages` refuses a run
  with two artifacts of one name (read in its source, v5.0.1).
- **Each deployment replaces the whole site**, so the job first restores the remote as
  last published, adds its build, rewrites the summary (`flatpak build-update-repo`,
  signed, keeping six commits of each branch) and deploys the result.
- **The record.** What was last published is written in GitHub's deployment entry: the
  address of the `github-pages` environment is the site's address followed by `#` and
  `main=<commit>`, with `&stable=<commit>` once there is one. The job reads it from the
  deployment whose `success` status is the newest, among the last 100, and fails when that
  one holds no record. Pages is served from a cache of ten minutes, so the address alone
  cannot say whether what it serves is the newest.
- **When the record may be behind the site.** A job that failed or was cancelled after
  its site went live leaves a site no record names. So when a deployment ended that way
  later than the last success, the job waits eleven minutes, longer than the cache, before
  it restores: what the address then serves is the newest, and a branch past the record is
  accepted. Most such jobs changed nothing, and the wait is the price of not knowing. Seen
  in other repositories' deployments on 2026-12-24: a failed job's deployment ends as
  `failure`, a cancelled one's as `error`, and months later GitHub keeps only the last
  status of an old deployment, so `inactive` alone says nothing.
- **Restoring** pulls every ref from the live address, with six commits of each,
  verifying commits and summary against the key, and then requires that each recorded
  branch is at the recorded commit or past it. When it is not, or the pull fails, the job
  starts over from nothing a minute later, sixteen times at most, and then fails: a remote
  is never published with a branch missing or moved back.
- **The first publication** is one with no record, and it requires that the address
  answers 404. No record and something there, or a record and nothing there, fails. There
  is no switch that skips this.
- **One publication at a time.** The job's concurrency group has `queue: max`: up to 100
  runs wait, GitHub cancels a further one, and it does not promise their order. The check
  that a build is newer than the published one covers both: an older build that comes after
  a newer one, or a rerun of an old run, publishes nothing, and what a cancelled run would
  have published is in the next newer build. For `stable` this means a tag on a commit
  that is not newer than the published one publishes nothing, and a cancelled run of the
  newest tag is made up only by rerunning it or by a newer tag. A job that publishes
  nothing ends green with a notice and records the site it restored.
- **Size.** A Pages site holds 1 GB; a build is about 7 MB. No static deltas.

#### The script and its test

`.github/scripts/flatpak-remote.sh` does all that touches the repository and never calls
GitHub; its head describes its subcommands. A `restore` or an `add` that fails removes
the site, so there is nothing to deploy. Those two require a GnuPG home that holds exactly
one secret key; `import`, `source` and `record` use no key.

`.github/scripts/test-flatpak-remote.sh <bundle>` runs it against a web server on the same
machine, with a throwaway key it makes in a temporary folder, and Flatpak clients whose
every folder is temporary. One of them installs the bundle as a local build installs it
(branch `master`), puts a file in the app's data folder, and makes
[the move](gnome.md#installing-and-updating) onto `stable`. CI's `flatpak-remote` job
gives it the bundle just built. It
also runs in a plain `ubuntu:26.04` container with `flatpak`, `ostree`, `gpg`, `curl` and
`python3`, which was done on 2026-12-24 with a small made-up bundle (flatpak 1.16.6,
ostree 2025.7). Installing there needs a system D-Bus running. Do not run it on the owner's
desktop.

#### The owner's steps

They change the repository's settings or handle the key, so only the owner does them,
once, before the first publication. Done on 2026-12-24, and seen through GitHub's API: Pages
deploys from Actions, the environment admits the branch `main` alone, and the secret is the
environment's and not the repository's. The key's fingerprint is
`EE58D06B991045A238C184035FF12A3F27C89165`.

1. Settings, Pages, "Build and deployment", Source: **GitHub Actions**.
2. Settings, Environments, `github-pages` (New environment with that name when it is not
   listed). "Deployment branches and tags": **Selected branches and tags**, with one rule,
   the branch `main`, and no tag rule.
3. The key, in a terminal of the owner's, never through a session:

       umask 077; export GNUPGHOME="$(mktemp -d)"
       gpg --batch --passphrase '' --quick-generate-key 'Hoard Flatpak remote' rsa4096 sign never
       gpg --armor --export-secret-keys > ~/hoard-flatpak-key.asc
       gh secret set FLATPAK_GPG_KEY --env github-pages --repo danielnoon/hoard < ~/hoard-flatpak-key.asc
       gpg --list-keys --with-colons | awk -F: '/^fpr/ {print $10; exit}'

   The last line prints the fingerprint, which is public. Move
   `~/hoard-flatpak-key.asc` to offline storage and delete it and the temporary home.

The rule set that keeps `v*` tags from being moved or deleted is step 3 of
[the owner's steps for the repository's rules](#the-owners-steps-for-the-repositorys-rules).

#### Starting the remote again

For a new key, or a remote that cannot be restored. The owner does it, since it takes the
site down:

1. Settings, Pages, unpublish the site.
2. Delete the `github-pages` deployments, which hold the record. GitHub deletes only an
   inactive deployment when there is more than one, and every run of the publishing job
   makes one, so each is marked inactive first:

       repo=danielnoon/hoard
       gh api --paginate "repos/$repo/deployments?environment=github-pages&per_page=100" \
         --jq '.[].id' > /tmp/deployments
       while read -r id; do
         gh api -X POST "repos/$repo/deployments/$id/statuses" -f state=inactive --silent
         gh api -X DELETE "repos/$repo/deployments/$id"
       done < /tmp/deployments

3. For a new key, make it and set the secret again ([above](#the-owners-steps)).
4. Eleven minutes after unpublishing, rerun the last publishing run. It finds no record and
   nothing at the address, and is a first publication. Earlier, the cache can still
   answer, and it fails. Every install adds the remote again.

These steps have not been tried (2026-12-24); the commands follow GitHub's REST
documentation. It is not known whether the Pages API, which the job asks for the site's
address, still answers once the site is unpublished. If it does not, the job fails at that
step and publishes nothing.

Installing from the remote and moving an install onto it are in
[gnome.md](gnome.md#installing-and-updating).

**A tag is the owner's gate.** The owner's install follows `stable`, so it moves only
when they push a tag. Before they do: the build on `main` is one they want on their
desktop, and the phone's app works with its server (a library is updated before the
app that needs it). Nothing checks either. What happens when an app and a library
differ in version is [open](README.md#open-questions).

### Signing the Android release

A pushed tag `v*` leaves the release APK, signed with the owner's key, as a run artifact
([decision 0102](../decisions/0102-ci-signs-the-android-release-on-a-tag.md)). A release
is a tag on a commit that is or was `main`'s tip. The owner makes it with a GitHub
release, whose form creates the tag and writes the notes, and whose page then gets
[the release's files](#the-releases-files); `git tag v<X.Y.Z> <commit>` and
`git push origin v<X.Y.Z>` do the same without a page. CI fails a tag of any other shape, and the number becomes
[the version the apps and the server show](#the-version-a-build-shows). A tag on a tip of
`main` too old to build that version is refused
([what a release must pass](#what-a-release-must-pass)).

**Seen on 2026-12-25:** the first signing run, for `v0.1.0` at 4a3ddd1f (run 51753877503).
It started from the tag's CI run, read the environment's secrets, signed with the
certificate the workflow names and left `hoard-android-signed`. The same day the owner
removed the debug-signed copy from their phone and installed that APK: it started, and
paired again.

- **What starts it.** `.github/workflows/sign-android.yml` starts when a run of the CI
  workflow ends (`workflow_run`). GitHub runs it from the copy of its file on `main`, with
  `main` as its ref, whatever commit the finished run was of. Its job goes on only when that
  run was of `ci.yml` in this repository, passed, was of a push, and was of a ref whose
  name starts with `v`. Then the run's commit must have been a tip of `main`: `main` as it is
  or as an earlier pull request's merge left it (`git rev-list --first-parent`). Otherwise
  the job fails before the key is read. A commit of a merged branch is refused, although
  `main` holds it as an ancestor: the branch may have taken back what that commit did before
  it merged. Rerunning a tag's CI run, once it passes, signs again.
- **The tag and the APK.** The tag must be a release's, `vX.Y.Z`, and the APK must carry that
  version ([what a release must pass](#what-a-release-must-pass)). Otherwise the job fails,
  also before the key is read. The tag's name is in the signed APK's file name. More than
  three tags pushed at once start nothing: GitHub makes no event for them.
- **What is signed** is the APK the tag's own CI run uploaded. The job treats it as data and
  runs no code of the build.
- **The script**, `.github/scripts/sign-apk.sh`, signs with the newest released `apksigner`
  of the runner image's Android SDK, reads the certificate back from the signed APK, and
  compares its SHA-256 fingerprint with the one written in the workflow. Any failure leaves
  no signed APK. With `minSdk` 31 the APK carries a v3 signature alone.
  `.github/scripts/test-sign-apk.sh <unsigned>` tests it with a key it makes and removes; CI
  runs that whenever the `android` job runs.
- **What it leaves**: the artifact `hoard-android-signed` on the run of `sign-android`, with
  `hoard-<tag>-arm64-v8a.apk` and the `mapping.txt` that reads that build's stack traces.
  Downloading it needs a GitHub login, and it expires (after 90 days by default). The
  copy on [the release](#the-releases-files) needs neither.
- **Who can reach the key.** It is two secrets of the environment `android-release`, whose
  rule admits only the branch `main`. A secret of an environment reaches only a job that
  names the environment, in a run on a ref the rule admits. Only the signing job names it,
  and in it only the step that signs is given the secrets; the key's file is removed before
  the APK is uploaded, whether signing passed or not. The job checks out `main`'s copy
  alone, and its token can read the repository and its runs and write nothing. The job
  that attaches the release's files can write, and for that reason is another job, which
  names no environment. CI's
  `android` job, which runs the build, has no key, and a fork's run gets no secret.
- **What the other steps of the signing job could do.** Giving the secrets to one step is no
  wall between steps: GitHub's documentation says that secrets a workflow refers to can be
  taken from the runner's memory by an attacker who runs code on it. So what keeps them
  from the job's two actions, `checkout` and `upload-artifact`, is that both are GitHub's
  own and pinned to a full commit hash, which GitHub's documentation advises.
- **What this rests on.** `main`'s protection: whoever can merge a changed signing workflow
  can read the key, and an administrator can lift the rules. And push access: whoever can
  push a tag can have any past tip of `main` signed whose build carries the tag's version.
- **No cache on a tag.** GitHub keeps a cache under the tag's name. A tag pushed on another
  commit and then moved to `main` would restore what the first run saved, and code that was
  never on `main` could be signed. So no job of CI restores or saves a cache on a tag:
  rust-cache's step is skipped, setup-gradle has `cache-disabled` and flatpak-builder has
  `cache: false`. That is every job, because the jobs of a run share its artifacts, the
  unsigned APK among them. A step that brings a new cache needs the same condition.

#### The release's files

When the tag has a GitHub release, the workflow's second job, `attach`, puts three files on
it once the signing job has passed (owner's choices, 2026-12-28):

| File | Is |
|---|---|
| `hoard-<tag>-arm64-v8a.apk` | The signed APK |
| `hoard-<tag>-x86_64.flatpak` | The Flatpak bundle the tag's CI run built: the build `stable` gets, when the tag is newer than what `stable` holds |
| `hoard.flatpakref` | The file that installs the app from [the remote](#the-flatpak-remote), on `stable`, and adds the remote as `hoard`: the install then updates like any other. It names Flathub for the runtime |

- **The release is found by its tag**, whatever its title. The owner makes it on GitHub's
  "Draft a new release" page, choosing a new tag `v<X.Y.Z>` on `main`; publishing it
  creates the tag, which starts CI as a pushed tag does. The files arrive when that run
  and the signing have passed; `v0.1.0`'s took fourteen minutes together. A tag with no
  published release is signed and published as before, and the job says that it attached
  nothing: a draft is not found. A release published after the job has looked starts
  nothing; rerun the `attach` job of the tag's signing run (not tried).
- **A file the release already holds is never swapped**: somebody may have downloaded
  it. The same file again is passed over. Another file of the same name fails the job,
  which is what a moved tag gives, and a rerun of the tag's CI run, whose build is new: to
  replace the file, delete it from the release and rerun the job. What a broken upload
  left is removed and uploaded again.
- **The bundle is one release's build; the `.flatpakref` is the way to stay current.** An
  install from the bundle follows no remote and is not signed. The `.flatpakref` is the
  same on every release: it installs the newest `stable`, whichever release it was
  downloaded from, as the commands in [gnome.md](gnome.md#installing-and-updating) do.
  The job writes it with the public key that the remote's own `hoard.flatpakrepo`
  serves, so the remote must have been published once.
- **What the job may do.** Its token can write to the repository's contents, which a
  release's files need, and read the address of the Pages site; it is given no secret: it
  names no environment. It checks nothing out, runs two of GitHub's own actions, pinned,
  `gh` and `curl`, and treats the files it fetches as data. It runs only after the signing job, so only for a tag whose commit was a tip of
  `main`, and it checks again that the tag still names the run's commit.
- **Seen on 2026-12-28:** the signing run of `v0.2.0` (run 52251446193) attached all three
  files to its release. The owner installed the desktop app from that release's
  `hoard.flatpakref` and the phone app from its APK. Not seen: an install from the bundle,
  and a later release reaching an install made from the `.flatpakref`.
- **Immutable releases.** If the repository turns them on, a published release takes no
  more files, and the job would have to make the release itself.

#### The owner's steps for the Android key

Once, by the owner, in a terminal no session reads. They need `gh`, logged in as the
repository's administrator, and `keytool`, from a JDK; the development container has both.
Steps 1 to 4 were done on 2026-12-24, and seen through GitHub's API: the environment admits
the branch `main` alone, and both secrets are the environment's and not the repository's.
The certificate's fingerprint is in the workflow, and the first signing showed it to be
of the key in the secret.

1. Make the environment, and the rule that admits the branch `main` alone:

   ```sh
   gh api --method PUT repos/danielnoon/hoard/environments/android-release \
     -F 'deployment_branch_policy[protected_branches]=false' \
     -F 'deployment_branch_policy[custom_branch_policies]=true'
   gh api --method POST repos/danielnoon/hoard/environments/android-release/deployment-branch-policies \
     -f name=main -f type=branch
   ```

2. Make the key, outside any repository. It asks for a new password, twice; plain letters,
   digits and signs are safest:

   ```sh
   mkdir -m 700 ~/hoard-release-key
   keytool -genkeypair -keystore ~/hoard-release-key/hoard-release.p12 -storetype PKCS12 \
     -alias hoard -keyalg RSA -keysize 4096 -validity 10950 -dname "CN=Hoard"
   ```

3. Read the certificate's fingerprint, and give the line that starts with `SHA256:` to the
   session. It is public; the file and the password are not. Run it as it is: with its
   output piped elsewhere, `keytool` can show the password as it is typed.

   ```sh
   keytool -list -v -keystore ~/hoard-release-key/hoard-release.p12
   ```

4. Add the two secrets. The second command asks for the password:

   ```sh
   base64 -w0 ~/hoard-release-key/hoard-release.p12 \
     | gh secret set ANDROID_KEYSTORE --env android-release --repo danielnoon/hoard
   gh secret set ANDROID_KEYSTORE_PASSWORD --env android-release --repo danielnoon/hoard
   ```

5. See that the rule is `main` alone and that both secrets are there, by name:

   ```sh
   gh api repos/danielnoon/hoard/environments/android-release/deployment-branch-policies \
     --jq '.branch_policies[] | .type + " " + .name'
   gh secret list --env android-release --repo danielnoon/hoard
   ```

6. Copy `hoard-release.p12` to a disk that is kept offline, and write the password down
   apart from it. Read the copy back with the command of step 3 and its path; the
   fingerprint must be the same. A lost key cannot be replaced: installed copies could never
   be updated again. Then delete the file from this computer:

   ```sh
   rm -r ~/hoard-release-key
   ```

### The Android job's toolchain

The same pieces as [locally](#android-toolchain), from the runner's side (owner's
choices, 2026-12-08):

| Piece | Where it comes from |
|---|---|
| JDK 21 | `actions/setup-java`, Temurin |
| Android SDK packages | The runner image's own `sdkmanager`, installing the platform, build-tools and NDK that `cargo xtask android-sdk` prints. The image sets `ANDROID_HOME`. `platform-tools`, in the local list for `adb`, is not needed to build |
| Rust target | `rustup target add aarch64-linux-android` |
| cargo-ndk | `cargo install --locked`, with `~/.cargo/bin` kept by rust-cache so it builds once |
| Gradle | `gradle/actions/setup-gradle` with `cache-provider: basic`: it checks the wrapper jar against Gradle's published checksums and caches Gradle's downloads. The default provider is proprietary; `basic` is MIT |

The Android SDK packages are pinned in `android/app/build.gradle.kts` alone:
`cargo xtask android-sdk` reads `compileSdk`, `buildToolsVersion` and `ndkVersion` there
and prints the package names, one per line, and fails, naming the setting, when it cannot
read one. The versions of cargo-ndk and the JDK are written in the workflow.

### Path filters

A change triggers the `android` job when it touches `android/`, `strings/`, a crate the
app compiles (`hoard-core`, `hoard-api`, `hoard-query`) or names (`hoard-pipe`), `hoard-uniffi-bindgen`, `xtask/`
(the job runs `cargo xtask android`), the root Cargo files, `VERSION`, the toolchain pin,
`.cargo/` or `.github/`. The Gradle tasks' lists of Rust inputs name the same crates. A server-only or GNOME-only change does not.

A change triggers the `flatpak-sources`, `flatpak` and `flatpak-remote` jobs (`gnome`) when it touches
`hoard-gnome`, `hoard-server`, `hoard-core`, `hoard-api`, `hoard-query`, `hoard-pipe`,
`hoard-supervisor`, `flatpak/`,
`strings/`, `xtask/`, the root Cargo files, `VERSION`, the toolchain pin, `.cargo/` or
`.github/`. An Android-only change does not. On `main` and on a tag
every job runs: the script is called with `--all`, so a passed run always has a bundle to
publish.

A change triggers the `windows` job when it touches `windows/`, `hoard-pipe`,
`hoard-server`, `hoard-core`, `hoard-api`, `hoard-query`, `hoard-supervisor`,
`hoard-windows`, `strings/`, the root Cargo files, `VERSION`, the toolchain pin,
`clippy.toml`, `.cargo/`, `.gitattributes` or `.github/`.

A new optional job gets a new output in `changed-areas.sh`, a matching output on the
`changes` job, an `if:` on the new job that skips it only when the output is `false`,
and a place in the `needs:` list of `ci`. Jobs are never filtered with the workflow-level
`paths:` trigger: a workflow skipped that way reports nothing, and a required check
that reports nothing blocks the merge.

## Dependabot

Dependabot keeps the pinned versions current
([decision 0018](../decisions/0018-dependabot-keeps-pins-current.md)). It is configured
by `.github/dependabot.yml`, which is all it takes to turn version updates on; Dependabot
alerts and Dependabot security updates are separate repository settings, both on
([decision 0020](../decisions/0020-dependabot-security-updates-on.md)).

What it follows, each ecosystem weekly on Monday (owner's choices, 2026-12-08):

| Ecosystem | Directory | Follows |
|---|---|---|
| `rust-toolchain` | `/` | The exact `channel` in `rust-toolchain.toml`; only the version is rewritten |
| `cargo` | `/` | `Cargo.lock`, and a requirement in a `Cargo.toml` file when it does not allow the new version, as for a major update (the default strategy, read in dependabot-core's source on 2026-12-25) |
| `github-actions` | `/` | The actions in `.github/workflows`, pinned by commit, with the `# vX.Y.Z` comment beside each pin |
| `gradle` | `/android` | The plugins in `android/build.gradle.kts`, the libraries and the Compose BOM in `android/app/build.gradle.kts`, and the Gradle wrapper |

Within an ecosystem, minor and patch updates arrive together in one pull request and
each major update gets its own, so a breaking release does not hold up the routine
ones. For crates Dependabot uses Cargo's rule below 1.0: 0.8 to 0.9 is major. The
toolchain is one dependency, so a new compiler always arrives on its own, as
[the build environment](#build-environment) asks. A version newer than three days is
left for the next run (Dependabot's default cooldown). Security updates arrive as soon
as an advisory has a fix, outside the schedule; the groups apply to version updates only
(`applies-to` is left at its default), so each security update is a pull request of its
own. The first run, on 2026-12-26, opened six pull requests, #368 to #373. UniFFI is left
out of the crates' group, so even its patch updates arrive alone (see
[below](#pull-requests-that-need-more-than-a-merge)).

**A refused file stops everything.** One value Dependabot does not accept in
`dependabot.yml` stops every ecosystem. Dependabot checks the file on a pull request that
changes it, as a check named `.github/dependabot.yml` that `main` does not require: read
it before merging. On `main` the error is under Insights, Dependency graph, Dependabot.
For `cargo`, `versioning-strategy` takes only `auto` and `lockfile-only`, whatever GitHub's
general table of values says (Dependabot's own error, 2026-12-25).

**The Gradle wrapper.** Dependabot finds the wrapper with no configuration. It runs
Gradle's `wrapper` task, so `gradlew`, `gradlew.bat` and the jar are regenerated, and it
rewrites `distributionUrl` and `distributionSha256Sum` in `gradle-wrapper.properties`,
taking the checksum Gradle publishes for the new distribution; every other line of the
file is kept. Read in dependabot-core's source on 2026-12-08 (its Gradle
`requirements_updater.rb` and `wrapper/properties_reconciler.rb`); the documentation
says only that the wrapper files are updated. Seen on 2026-12-26: #373
took the wrapper to 9.9.4 with its new checksum. It changed neither the scripts nor the
jar, so it does not show whether the `wrapper` task ran. That task
configures the Android build in Dependabot's copy of `android/`, which has no Android SDK
and no Rust workspace beside it, and when it fails Dependabot leaves the files as they
were. If a wrapper update arrives without the new checksum, bump
it by hand: `./gradlew wrapper --gradle-version <version>
--gradle-distribution-sha256-sum <checksum>` in `android/`, with the checksum Gradle
publishes beside the distribution.

Its pull requests go through the protected `main` like any other: CI runs on them (with a
read-only token and no Actions secrets, which CI does not need). The owner merges them,
except the two routine groups, which [a scheduled task](#the-scheduled-merge) merges.
Dependabot rebases its own pull request only when
it conflicts with `main`, so after one merges the others are merely behind, which `main`
does not accept: comment `@dependabot rebase` on the next one. "Update branch" works too,
but Dependabot stops rebasing a pull request once anyone else has pushed to it, and
`@dependabot recreate` would throw such a commit away. A security update arrives alone,
without a change that a group would have carried with it.

The pins in ordinary files are beyond it. They are listed in
[dependencies.md](dependencies.md#tooling) and checked by the hygiene pass. Dependabot
resolves crates with the toolchain the pin names, because its cargo updater copies
`rust-toolchain.toml` in (read in its source on 2026-12-08). An update to a crate
version that needs a newer compiler therefore fails there rather than in CI.

### The scheduled merge

A cloud scheduled task in the owner's Claude account, named `hoard-dependabot-merge`,
runs each Tuesday on the medium model and merges Dependabot's routine updates
([decision 0106](../decisions/0106-a-scheduled-agent-merges-routine-dependabot-updates.md)).
Its prompt holds these limits; a change here is copied into it by hand.

- **What it may merge:** an open pull request whose author is Dependabot and whose branch
  is the `crates` group (`dependabot/cargo/crates-…`) or the `gradle` group
  (`dependabot/gradle/android/gradle-…`). Nothing else: no major update, toolchain,
  UniFFI, security update or `actions` group, and no pull request by anyone else.
- **When:** the `ci` check passed on the head commit, the branch is up to date with
  `main`, and the diff stays inside what the group changes: `Cargo.lock`, `Cargo.toml`
  files and `android/app/aboutlibraries/` for crates; files under `android/` for Gradle.
  It merges with a merge commit, naming the head commit it checked.
- **Behind `main`:** it updates the branch with "Update branch" and waits for the new
  run.
- **A failed `licences` step:** it runs `cargo xtask licences` on the branch and commits
  the result. Any other failure it leaves alone, with one comment saying what failed.
- **Never:** a push to `main`, a tag, a change to a workflow or a setting, or a merge
  that skips a check.

Not yet seen working (2026-12-27): no run has happened. The first one shows whether the
cloud session's GitHub access lets it merge and push to Dependabot's branches.

### Pull requests that need more than a merge

Some updates are tied to a version Dependabot does not edit, or to code. Worked out on
2026-12-08 against the files as they stood:

- **The toolchain.** A new compiler can bring clippy lints that fail `-D warnings`, and a
  new rustfmt can change the generated string files, which the `strings` step then
  reports; run `cargo xtask strings` on the branch. Fix either on the branch.
- **The toolchain, for the Flatpak.** The Flatpak's Rust is a module with the version
  and checksums in it. A toolchain bump fails the `flatpak` step until `cargo xtask
  flatpak-toolchain` has been run on the branch and its file committed.
- **A newer Android SDK.** The Android Gradle Plugin, the Compose BOM or an AndroidX
  library can require a newer `compileSdk` or build-tools. Those are pinned by hand in
  `android/app/build.gradle.kts`, the one place to change: CI installs what it says, and
  locally `sdkmanager $(cargo xtask android-sdk)` does the same. The versions recorded in
  [dependencies.md](dependencies.md#tooling) are what was last checked.
- **The Android build chain.** The Android Gradle Plugin, Kotlin (through the Compose
  compiler plugin) and the Gradle wrapper are in one ecosystem, so their minor updates
  move together and one incompatible member fails the group: hold it back with
  `@dependabot ignore <dependency> minor version` on the pull request, which Dependabot
  remembers for the whole repository until `@dependabot unignore <dependency>`. Their
  majors come one
  per pull request; when a plugin's major needs a newer Gradle, merge the wrapper's
  first.
- **setup-gradle's major updates.** Read the release notes for `cache-provider` before
  merging: an input that is renamed or dropped only warns, and the job would fall back to
  the proprietary default provider with CI still passing.
- **UniFFI.** A UniFFI update, a patch included, changes the generated Kotlin and can
  invalidate the names and shapes
  [core.md](core.md#uniffi-0330-names-and-shapes-to-avoid) records for its version: take
  it as a slice, not a merge. `dependabot.yml` keeps it out of the crates' group so it
  always arrives on its own. It is taken only when `uniffi-bindgen-cs`, which generates
  the Windows app's C#, has a release for the new version; until then the pull request
  stays open, a security update included unless the owner says otherwise
  ([decision 0088](../decisions/0088-uniffi-upgrades-wait-for-both-generators.md)).

The "Version seen" columns of [dependencies.md](dependencies.md) record the version last
checked. A Dependabot pull request does not update them; the hygiene pass does.

## The repository

`github.com/danielnoon/hoard`, public.

`main` is protected, and the rules apply to administrators too:

- Changes arrive only through pull requests.
- The `ci` check must pass, on a branch that is up to date with `main` (owner's choice,
  2026-12-08, as M1 begins to run slices in parallel): when another pull request merged
  first, the branch takes `main` in ("Update branch") and CI runs again. Two pull
  requests that each pass can then no longer break `main` together.
- Force-pushes and deletion are blocked.

Pull requests land as **merge commits**; squash and rebase merging are disabled
([decision 0007](../decisions/0007-merge-commits.md)). The branch is deleted on merge.

A tag `v*` stays where it was pushed: a rule set lets nobody move or delete one. A mistyped
tag stays, and the release takes the next number. The environments that hold the signing
keys, `android-release` and `github-pages`, give administrators no way past their rules, and
ask for no approval: a pushed tag is what asks for a signature
([decision 0126](../decisions/0126-the-repositorys-rules-bind-the-owner-too.md)).

#### The owner's steps for the repository's rules

Once, by the owner. No session changes these settings. Steps 1 to 3 were done on
2026-12-28, and seen through GitHub's API with the commands of step 4.

1. Bind administrators to `main`'s protection:

   ```sh
   gh api --method POST repos/danielnoon/hoard/branches/main/protection/enforce_admins
   ```

2. On GitHub, under Settings, Environments, open `android-release`, clear "Allow
   administrators to bypass configured protection rules" and press "Save protection rules".
   Do the same for `github-pages`. GitHub's documentation names no API for this
   (2026-12-28).
3. Last, because no tag can be deleted afterwards, keep the release tags where they are:

   ```sh
   gh api --method POST repos/danielnoon/hoard/rulesets --input - <<'JSON'
   {
     "name": "Release tags stay",
     "target": "tag",
     "enforcement": "active",
     "bypass_actors": [],
     "conditions": {"ref_name": {"include": ["refs/tags/v*"], "exclude": []}},
     "rules": [{"type": "update"}, {"type": "deletion"}, {"type": "non_fast_forward"}]
   }
   JSON
   ```

4. See what is set. The first prints `true`, the second `false` for both environments, the
   third the rule set as `active`:

   ```sh
   gh api repos/danielnoon/hoard/branches/main/protection --jq .enforce_admins.enabled
   gh api repos/danielnoon/hoard/environments \
     --jq '.environments[] | "\(.name) \(.can_admins_bypass)"'
   gh api repos/danielnoon/hoard/rulesets --jq '.[] | "\(.name) \(.enforcement)"'
   ```

An administrator can still take any of these rules away again: they stop a slip and a
session that does not set out to lift them.
