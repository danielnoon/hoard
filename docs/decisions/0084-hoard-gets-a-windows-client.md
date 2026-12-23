# 0084: Hoard gets a Windows client, and more platforms stay possible

- Date: 2026-12-23
- Status: Accepted

## Context

Hoard was built for the owner's setup: Bazzite with GNOME, and Android. The design named
two clients, said that other people's environments were not a constraint, and left
Windows as a backlog idea for the server alone (issue #33). Nothing built or tested
Hoard on Windows.

The owner now has friends to give Hoard to, who use Windows. Some will host a library of
their own; some will connect to the owner's. The owner said, too, that more clients were
always meant to be possible, and that macOS and iOS are on the table for later.

## Decision

Owner's choices, 2026-12-23:

- **Hoard gets a Windows client**, mostly for friends the owner gives it to.
- **It runs its own library, as the GNOME app does**, bundling and supervising the
  server, and it pairs with another library too. So the server runs on Windows.
- **It reaches parity with the GNOME app**, in two stages, as GNOME and Android do.
  The basic client is what the GNOME app of M2 does, and pairing with another library:
  a friend who hosts nothing must be able to connect.
- **Windows 11 on x64 only.** Windows 10 left support in October 2025.
- **The apps behave alike** wherever the platform allows.
- **On the roadmap**, the basic client is built alongside M3 and parity alongside
  Android's in M4. M3 becomes "GNOME complete, Windows basic", and M4 "Android and
  Windows parity".
- **Nothing in the design may rule out a macOS or an iOS client.** Neither is planned.
  The rule each client follows stays the one the first two set: one Rust core, and a
  native interface per platform.
- **The owner tests on a real Windows 11 machine and in a virtual machine** on Bazzite.

How it is built is in decisions [0085](0085-the-windows-client-is-winui-3-in-c-sharp.md)
to [0089](0089-windows-device-tokens-are-kept-in-credential-manager.md), and the design
is [windows.md](../design/windows.md).

## Consequences

- "Other people's environments are not a design constraint" no longer holds whole: a
  friend's Windows PC is one. Installing, updating and signing matter as they never did
  for the Flatpak.
- The server gains a second platform: its local endpoint, its stopping, its file
  permissions and its ffmpeg all have Unix assumptions to answer on Windows
  ([server.md](../design/server.md), issue #33).
- A third language, C#, and a third build enter the repository, and CI gains a Windows
  job. The owner's machines cannot build the app; CI does.
- M3 and M4 each carry more. The owner's attention is spread over more tracks.
- The roadmap keeps later milestones coarse, and M2 is the current one. The Windows
  part of M3 names its first slices all the same: the server's port, spikes and a
  design slice, none of which waits on M2, and what they find decides how the rest is
  cut.
- ARM64 is not built. An x64 app runs emulated there; a native one is added if someone
  needs it.
- The interaction model and the strings catalog were written for two apps. They gain a
  third in the Windows design slice, not before: until then their "both apps" is true
  of what is designed.
- The core already pairs, for Android. The basic Windows client is the first desktop
  app to use that; the GNOME app's turn is M3's, with its own token store (issue #72).
