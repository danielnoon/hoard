# 0078: A development copy of the GNOME app, for iterating; CI's Flatpak stays the check

- Date: 2026-12-17
- Status: Accepted

## Context

A change to the GNOME app reached the owner's eyes only through CI's Flatpak bundle,
installed by hand, or a session's screenshot. A session could not run a build of its
own on the desktop: the app id `dev.beaw.Hoard` belongs to the owner's installed
Flatpak, and a second process with that id raises the first one's window over the
session bus, which the session container shares with the desktop. Outside Flatpak,
every worktree's build would also share one set of `hoard` folders.

On a call on 2026-12-17 the owner asked for a second install beside the primary one,
holding only test libraries, and a loop in which a session edits and the owner sees the
result right away. They set a rule with it (their words, speech-recognised): the local
dev version is "just for quick iterations while you're working", "shouldn't be referred
to as a canonical way to test the app", "everything should go through CI", and it is
"for prototyping so that you can get feedback quicker from me".

## Decision

- **CI's Flatpak is the check; the development copy is never evidence.** It is where a
  session iterates and collects the owner's feedback. No document, skill or slice file
  names it as showing that something works. "Done means evidence" in `AGENTS.md` is
  unchanged.
- **A development copy** of the app has its own id (`dev.beaw.Hoard.Devel`), its own
  folders (`hoard-devel`), libadwaita's striped header bar, and a library a command
  fills with generated media. One command rebuilds it and restarts it where it was.
- **It runs in the session container** (owner's choice, 2026-12-17). cargo builds it
  there, as sessions already build, and its window shows on the desktop through the
  shared Wayland socket; the container has GNOME 51's GTK and libadwaita. The GNOME 51
  runtime was ruled out: a second build tree with the SDK's Rust, which lags the pin,
  and `distrobox-host-exec` at every build and launch.
- **The profile is chosen at build time**, by a cargo feature `devel` on `hoard-gnome`
  (owner's choice, 2026-12-17), so a launch cannot forget it and the Flatpak can never
  be built as the development copy. A run-time variable was ruled out for that reason.
- **It never runs in the background** (owner's choice, 2026-12-17). Outside the Flatpak
  the app still asks the Background portal, and an autostart entry for a cargo build is
  not wanted, whether or not a portal answers. Background behaviour is tried in CI's
  Flatpak.
- **Hot reload of widgets is ruled out.** The interface is built in Rust; moving it into
  layout files is a rewrite nobody asked for. Only `style.css` is reloaded live.

## Consequences

- One app id means one development copy on the desktop at a time, shared by every
  worktree: the last session to restart it wins, and it holds no library anyone keeps.
  Worktrees differ in their migrations, so the run command can start it on empty
  folders, and the seed fills them again.
- The seed empties libraries, so it takes only a local socket inside a `hoard-devel`
  folder, never a paired server's address.
- The development copy differs from the Flatpak in what the container provides: its
  `ffmpeg`, its GStreamer plugins, no portal sandbox. What it shows can mislead about
  formats and playback, which is one more reason CI's Flatpak is the check.
- Showing its window on the owner's desktop needs the owner's leave in the plan of the
  slice that does it, as `distrobox-host-exec` does.
- The `devel` feature is written with `cfg!()`, not `#[cfg]`, so CI's clippy and tests
  compile both profiles.
