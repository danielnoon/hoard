# 0085: The Windows client is WinUI 3 in C#, over generated bindings, built only in CI

- Date: 2026-12-23
- Status: Accepted

## Context

The Windows client ([decision 0084](0084-hoard-gets-a-windows-client.md)) needs a
toolkit. The owner wants native interfaces over shared logic. The core's surface is
async functions, traits the platform implements and listener callbacks, exported
through UniFFI 0.33.0, which generates Kotlin and Swift itself and nothing else.

Checked on 2026-12-23; nothing was built or run:

- **WinUI 3** (Windows App SDK 2.7.2, 2026-12-08; .NET 10 is the long-term release) is
  Microsoft's native toolkit for Windows 11: the system's look, a virtualising grid
  (`ItemsView`), drag and drop, UI Automation. No deprecation was found. Its source is
  MIT; the NuGet binaries an app ships are under Microsoft's own redistribution terms.
  It builds only on Windows and does not run under Wine or Proton.
- **`uniffi-bindgen-cs`** (NordSecurity, MPL-2.0) generates C# and supports async
  functions and foreign traits. Its latest release, v0.12.1 of 2026-12-03, is for
  UniFFI 0.32.2; the upgrade to 0.33.0 is its pull request 198, open since 2026-11-29.
  Its last three releases each came within about a month of UniFFI's.
- **Porting the GNOME app** with GTK and libadwaita reuses about 40,000 lines of Rust,
  but looks like GNOME, and GTK's accessibility backend for Windows is off in both
  usual Windows builds of GTK.
- **Compose Desktop** would share Kotlin with the Android app, but is not a Windows
  interface, ships a Java runtime, needs a Java component switched on for screen
  readers, and its usual video library is GPL.
- **WinUI 3 from Rust** (`windows-reactor`, in windows-rs) is a preview by mostly one
  author, with no grid or media control found. C++ has no usable generator:
  `uniffi-bindgen-cpp` has no async functions.
- GitHub's Windows runners are free for a public repository and carry Visual Studio
  2026, .NET 10 and Rust 1.100.1, the pinned toolchain.

## Decision

Owner's choices, 2026-12-23:

- **WinUI 3 with C#**, over C# bindings generated from the core, over the GTK port,
  Compose Desktop and deciding by a spike. `uniffi-bindgen-cs` is the only generator
  there is for it.
- **One path-filtered Windows job in CI** builds and checks everything Windows, over
  running it on every pull request and over also compiling for Windows on Linux with
  cargo-xwin, whose download of Microsoft's SDK nobody has checked the terms of.

The owner was told on 2026-12-23 that the Windows App SDK's binaries come under
Microsoft's own terms and not an open-source licence, and did not object. The terms'
text has not been read for this record; it is read before the first submission.

## Consequences

- Each platform keeps a native interface over the one core. A macOS or iOS client would
  follow with UniFFI's own Swift bindings.
- The C# generator is third-party and small, and UniFFI's version now waits on it
  ([decision 0088](0088-uniffi-upgrades-wait-for-both-generators.md)).
- .NET 10 is proposed as the runtime, shipped inside the package.
- Whether `ItemsView` holds a grid of 100,000 items is not known; a spike measures it
  before the grid is designed, as M0's did for GTK.
- Nothing Windows is built on the owner's machine. Every look at the app is a CI
  artifact on a Windows machine or a virtual one.
- The repository gains C#, MSBuild and NuGet, and Dependabot a NuGet entry. cargo-deny
  does not see NuGet packages; their licences are recorded by hand in
  [dependencies.md](../design/dependencies.md).
