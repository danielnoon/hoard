# 0086: The Windows app is an MSIX from the Microsoft Store, stays in the tray, ships an LGPL ffmpeg, and its library is removed with it

- Date: 2026-12-23
- Status: Accepted

## Context

The Windows app ([decision 0084](0084-hoard-gets-a-windows-client.md)) goes to friends
who are not developers, and it bundles the server, which runs `ffmpeg` and `ffprobe`.
The Flatpak took both from its runtime and needed no signature.

Checked on 2026-12-23; nothing was built or submitted:

- An unsigned download shows "Windows protected your PC", and Smart App Control blocks
  it on machines that have it on. Reputation comes from hundreds of installs, which a
  handful of friends never reach. Extended-validation certificates no longer skip it.
- **The Microsoft Store** registers an individual for free (identity is checked), signs
  an MSIX itself and updates it. A listing can be private to named Microsoft accounts,
  or public and reached by its link only; public cannot go back to private. Its
  policies (7.20) ask for a privacy policy and that every part be licensed; no clause
  against a bundled server or ffmpeg was found.
- **Outside the Store**: Azure Artifact Signing, about US$10 a month, for individuals in
  the United States and Canada only; Certum's open-source certificate, about EUR 49 a
  year; SignPath, free, for projects already released and known. Velopack 1.2.161
  (MIT) installs and updates from GitHub Releases.
- A packaged app's manifest can declare a start-at-sign-in task, a link scheme and
  firewall rules. New files under AppData are redirected to the package's own place
  and deleted when it is uninstalled.
- A per-user process is reachable only while its user is signed in and the PC is awake.
  A Windows service runs without a sign-in, but needs an administrator to install and
  runs as another account.
- **ffmpeg**: BtbN/FFmpeg-Builds publishes `lgpl-shared` builds for Windows (LGPLv3;
  SVT-AV1, libopus, libwebp and dav1d; about 83 MB zipped, n9.1). It keeps the last
  build of each month for two years. gyan.dev's builds are all GPL.

## Decision

Owner's choices, 2026-12-23:

- **An MSIX delivered through the Microsoft Store**, over a signed or unsigned installer
  on GitHub Releases and over both.
- **If the Store refuses the app, what to do is decided then**, over keeping the app
  able to run outside a package from the start.
- **The library is removed with the app**, as the GNOME app's is, so that the apps
  behave alike. The owner wants the app to warn of it where it can, and the rule looked
  at again later (issue #322).
- **The app stays in the notification area and can start at sign-in**, supervising the
  server as the GNOME app does, over a Windows service and over a server that stops
  with the window.
- **BtbN's `lgpl-shared` ffmpeg is bundled**, a month-end build pinned by hash with its
  source mirrored beside each release, over building ffmpeg in CI and over asking the
  user to install one.

## Consequences

- No certificate, no cost and no warning, if the Store certifies the app. That is not
  known until a build is submitted; each release is reviewed, which slows a fix.
- A trial submission comes before anything is built on the Store's answer.
- A developer account, a privacy policy page and a listing are the owner's to set up.
  An individual's account has its identity checked, and the listing shows a publisher
  name, which the owner chooses.
- A friend who uninstalls the app loses the library it hosted. A packaged app runs no
  code when it is uninstalled, so it cannot warn at that moment
  ([windows.md](../design/windows.md#packaging)).
- Which networks the firewall rules open the listener on is still the owner's to
  decide.
- A library on a PC that sleeps is unreachable, and the app has to say so.
- Each release owes ffmpeg's licence: the texts, the credit, and the exact source.
