# Tooling and CI

How the repository is built, checked and merged.

## Layout

| Path | Holds |
|---|---|
| `crates/` | The Hoard crates listed in [core.md](core.md#workspace) |
| `xtask/` | Repository tasks, run as `cargo xtask <command>` |
| `android/` | The Android Gradle project ([android.md](android.md#building-the-core-in)) |
| `strings/` | `catalog.toml`, every user-facing string ([strings.md](strings.md)) |
| `deny.toml` | Dependency licence rules |
| `.github/` | The CI workflow, its path-filter script, the pull request template |

Every crate inherits version, edition (2024), licence and repository from
`[workspace.package]` in the root `Cargo.toml`. `Cargo.lock` is committed.

## Build environment

The host is Bazzite, an immutable system; nothing is installed on it. Build tooling runs
inside the container the development sessions run in (Ubuntu 26.10 as of 2026-12-06),
with rustup in the home directory. Toolchains live in `~/.rustup` and cargo tools in
`~/.cargo/bin`.

The Rust toolchain is pinned to an exact version in `rust-toolchain.toml`; rustup
installs it on first use, locally and in CI. It is bumped deliberately, in its own
change, so a new compiler's lints never fail an unrelated pull request.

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
| Android SDK | Google's command-line tools unpacked to `~/Android/Sdk/cmdline-tools/latest`, then `sdkmanager "platform-tools" "platforms;android-37.2" "build-tools;37.0.0" "ndk;30.0.16248370"` |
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

### Flatpak

The GNOME app's Flatpak is built in CI, not on the owner's machine
([decision 0009](../decisions/0009-flatpak-built-in-ci.md)): a job runs
`flatpak/flatpak-github-actions` inside the GNOME build container and uploads the bundle
as a run artifact. A local build on the host, with `org.flatpak.Builder`, is for
debugging and uses the same manifest. It and the runtime runs below are the
exceptions to building in the container: `org.flatpak.Builder`, the GNOME SDK and the
app under test are installed as the owner's user Flatpaks, which leaves the host image
untouched. The job is added by the first slice that packages the real app.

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

**Open:** the GNOME app will be built in the Flatpak SDK, whose Rust extension (1.98.0
seen on 2026-12-06) trails the pinned toolchain. The slice that packages the Flatpak
decides how the two are kept compatible.

### Development sessions

Properties of the owner's setup, not of the project, as the sessions of M0 met them
(2026-12-06 to 2026-12-08).

- A session runs inside the container, in its own worktree under `.claude/worktrees/`
  (git-ignored).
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

## The check command

`cargo xtask check` runs everything CI runs. Steps run in order and the command stops
at the first failure.

| Step | What runs |
|---|---|
| `strings` | `strings/catalog.toml` follows the [catalog's rules](strings.md#the-catalog) and every file generated from it matches what `cargo xtask strings` would write |
| `fmt` | `cargo fmt --all --check` |
| `clippy` | `cargo clippy --workspace --all-targets --locked -- -D warnings` |
| `test` | `cargo test --workspace --locked` |
| `licences` | `cargo deny --all-features check licenses` |
| `android` | `cargo xtask android`: `./gradlew assembleDebug` in `android/`, then a check that the APK holds the core's library and the [16 KB page-size check](android.md#16-kb-page-size) on it |
| `slices` | `docs/slices/` holds no files |

- `--skip <step>` leaves a step out and may be repeated.
- `cargo xtask strings` regenerates the string files from the catalog; the `strings`
  step names the stale files and says to run it. It formats the GNOME module with
  `rustfmt` from the pinned toolchain.
- `cargo xtask android` runs the `android` step on its own. With `--apk <path>` it
  checks that APK instead of building one, and needs no Android toolchain.
- The `cargo xtask` alias builds with `--locked`, as do the steps, so a `Cargo.lock`
  that does not match the manifests fails the check. After changing a dependency, run
  `cargo check` once to update the lock file.
- The `slices` step is enforced when the checked-out branch is `main` or when
  `--for-main` is given. On a slice branch without the flag it reports itself skipped,
  because the slice file is meant to exist there. Run `cargo xtask check --for-main`
  after deleting the slice file and before opening the pull request.

### Licences

`deny.toml` is an allow-list. A dependency whose licence is not on the list fails the
check, which is how GPL and AGPL are rejected. A new licence is added to the list only
after checking it against the rules in [dependencies.md](dependencies.md). MPL-2.0
(UniFFI) and `Apache-2.0 WITH LLVM-exception` (`target-lexicon`, through UniFFI's
binding generator) are on the list (owner's choice, 2026-12-08, over an exception per
crate). LGPL is never allowed outright: a dynamically linked LGPL crate gets its own exception entry.
Workspace crates are checked too.

## CI

One workflow, `.github/workflows/ci.yml`, runs on every pull request and on every push
to `main`. Third-party actions are pinned by commit hash. A new push to a pull request
cancels the run still in progress for it; a run on `main` is never cancelled.

| Job | Runs | Does |
|---|---|---|
| `changes` | Always | Feeds the changed paths to `.github/scripts/changed-areas.sh`, which decides which optional jobs are needed |
| `check` | Always | `cargo xtask check --for-main --skip licences --skip android`, with the build cached |
| `licences` | Always | The `licences` step, through cargo-deny's own action against the same `deny.toml` |
| `android` | When `changes` says so | `cargo xtask android`: builds the debug APK and checks it for 16 KB page size |
| `ci` | Always, last | Fails if any job above failed or was cancelled; a skipped job counts as passing |

`check`, `licences` and `android` together are exactly `cargo xtask check --for-main`.
The licence step is split out because CI gets cargo-deny from its action, and the
Android step because it needs its own toolchain and runs only when a change can affect
the app. The action bundles its own
cargo-deny version (0.22.2 in action v2.1.5); keep the locally installed version close
to it when bumping either.

### The Android job's toolchain

The same pieces as [locally](#android-toolchain), from the runner's side (owner's
choices, 2026-12-08):

| Piece | Where it comes from |
|---|---|
| JDK 21 | `actions/setup-java`, Temurin |
| Android SDK packages | The runner image's own `sdkmanager`, installing the platform, build-tools and NDK the build pins. The image sets `ANDROID_HOME`. `platform-tools`, in the local list for `adb`, is not needed to build |
| Rust target | `rustup target add aarch64-linux-android` |
| cargo-ndk | `cargo install --locked`, with `~/.cargo/bin` kept by rust-cache so it builds once |
| Gradle | `gradle/actions/setup-gradle` with `cache-provider: basic`: it checks the wrapper jar against Gradle's published checksums and caches Gradle's downloads. The default provider is proprietary; `basic` is MIT |

The versions in the workflow repeat the ones in `android/app/build.gradle.kts`; a bump
changes both.

### Path filters

A change triggers the `android` job when it touches `android/`, `strings/`, a crate the
app compiles (`hoard-core`, `hoard-api`, `hoard-query`), `hoard-uniffi-bindgen`, `xtask/`
(the job runs `cargo xtask android`), the root Cargo files, the toolchain pin, `.cargo/`
or `.github/`. The Gradle tasks' lists of Rust inputs name the same crates. A server-only or GNOME-only change does not. On `main`
every job runs: the script is called with `--all`.

A new optional job gets a new output in `changed-areas.sh`, a matching output on the
`changes` job, an `if:` on the new job that skips it only when the output is `false`,
and a place in the `needs:` list of `ci`. Jobs are never filtered with the workflow-level
`paths:` trigger: a workflow skipped that way reports nothing, and a required check
that reports nothing blocks the merge.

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
