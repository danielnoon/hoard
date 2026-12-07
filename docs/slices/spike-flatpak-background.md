# Slice: spike-flatpak-background

- Milestone: M0
- Design areas: [gnome.md](../design/gnome.md),
  [decision 0002](../decisions/0002-app-supervises-bundled-server.md)
- Model: medium; the hardest decision is reading the owner's observations against
  decision 0002 and judging whether any of them contradicts it, which is bounded. Run on:
  Opus 5.5

## Goal

`docs/design/gnome.md` states, from an observation on the owner's Bazzite GNOME desktop
dated in the file, whether a windowless Flatpak app supervising a child process behaves
as decision 0002 assumes.

## Acceptance checks

Each is answered by the owner running the spike Flatpak on the host and reporting what
they saw; the answer, with its date, goes into `gnome.md`.

- [x] **Background Apps:** with the window closed and the child running, the spike
  appears in GNOME's Background Apps list (Quick Settings), or the owner reports that it
  does not.
- [x] **Stop:** pressing its close button in Background Apps ends the app process and the
  child; `flatpak ps` shows no instance and nothing answers on port 47800 afterwards. The
  spike's log says which path stopped it (the app's `quit` action, or a kill).
- [x] **Reattach:** launching the spike again while it runs windowless brings back the
  same instance's window (same process ids shown in the window and the log) and
  `flatpak ps` shows one instance.
- [x] **Tailscale:** another device on the owner's tailnet gets the child's response from
  `http://<bazzite-tailscale-address>:47800/`, or the owner reports the failure and
  which firewall zone `tailscale0` is in.
- [x] **Refusal:** with the background permission refused (through the portal's dialog if
  one appears, otherwise set with `flatpak permission-set`), the owner reports what the
  portal returned to the app, whether the app still appears in Background Apps once its
  window closes, and whether anything kills it.
- [x] Every answer above is written into `gnome.md` with the date; if any contradicts
  decision 0002, the `pivot` skill has been run.
- [x] The spike's code is deleted from the branch before the pull request.

## Out of scope

- Starting windowless at login (the portal's autostart): not one of the questions here;
  the GNOME packaging slice in M2 exercises it.
- The real app, Rust, the Flatpak SDK's Rust extension and the open toolchain question in
  `tooling.md`: the GNOME packaging slice.
- Local-socket trust between app and server, pairing: M1.
- Anything beyond Bazzite's stock GNOME 51 (other desktops, other distributions).

## Plan

1. Write a throwaway spike in Python with PyGObject (both in the GNOME runtime) under
   `spikes/flatpak-background/`:
   - App ID `dev.beaw.HoardSpike`, so permission-store entries made while testing never
     attach to the real `dev.beaw.Hoard`.
   - A GTK4/libadwaita application, unique by D-Bus as GApplication is by default.
     Startup asks the Background portal for permission (`RequestBackground`, with a
     reason) and logs the reply, then spawns the child and holds the application while
     the child lives. The window hides on close. A `quit` action terminates the child,
     waits for it, and quits. Every step is appended to a log in the app's data
     directory with time and process ids; the window shows the app and child process
     ids and the portal's reply.
   - The child stands in for `hoard-server`: an HTTP listener on `0.0.0.0:47800` that
     answers with its process id and the time it started.
   - A manifest on `org.gnome.Platform//51` (the host runs GNOME 51 and has that runtime
     installed) with network, Wayland, fallback X11 and IPC access.
2. Check what can be checked in this container: the scripts compile, the child answers
   on the port, the manifest parses.
3. Build and install it on the host from this session through `distrobox-host-exec`,
   with the owner's `org.flatpak.Builder` (`--user --install
   --install-deps-from=flathub`, which pulls `org.gnome.Sdk//51`). Read what can be
   read from the host (`flatpak ps`, the `org.freedesktop.background.Monitor`
   `BackgroundApps` property, the spike's log, `ss`, firewall zones). Give the owner a
   checklist for what needs their eyes and hands: the Quick Settings list, its close
   button, relaunching, the other device, the refusal dialog.
4. Record what the owner reports in `gnome.md`, dated; compare with decision 0002 and run
   `pivot` if anything contradicts it.
5. Delete `spikes/`, then `finish-slice`.

## Decisions made here

- Plan and medium size approved, 2026-12-06.
- Spike in Python with PyGObject; its code is committed under `spikes/` and deleted
  before the pull request.
- The GNOME Flatpak is built in CI with flatpak/flatpak-github-actions v6.8: decision
  0009, `tooling.md`, `dependencies.md`, roadmap M2. The spike itself is built locally;
  the CI job arrives with the first slice that packages the real app.
- This session may run commands on the host through `distrobox-host-exec`.

## State

Plan approved; decision 0009 recorded. Spike written and built on the host on
2026-12-06 with `org.flatpak.Builder` (build dir `~/.cache/hoard-spike-build`), installed
as user Flatpak `dev.beaw.HoardSpike`. Host facts read the same day: GNOME Shell 51.1,
Bazzite 45; Tailscale address 100.86.205.45; `tailscale0` has no firewall zone of its
own, so it falls to the default `FedoraWorkstation`, which admits TCP 1025-65535. The
Background Apps list can be read from the session through `distrobox-host-exec gdbus
call --session --dest org.freedesktop.background.Monitor --object-path
/org/freedesktop/background/monitor --method org.freedesktop.DBus.Properties.Get
org.freedesktop.background.Monitor BackgroundApps`. The spike logs to
`~/.var/app/dev.beaw.HoardSpike/data/spike.log`.

Run A, 2026-12-06 (owner's report plus `spike.log`): no permission dialog appeared;
`RequestBackground` replied `response=0` with `background: True` within a second, and the
permission store then held `background background dev.beaw.HoardSpike yes`. With the
window closed the spike was listed in Background Apps. The owner's Pixel
(100.95.194.119) got the child's response on 100.86.205.45:47800 while windowless.
Relaunching activated the same instance (app pid 2 in the sandbox, `activate #2`). The
app runs as pid 2 under bwrap as pid 1, child pid 8. The quit at 22:29:36 came while the
window was open, so the close button was tested again: at 22:31:16, windowless, the
owner pressed close in Background Apps; the log shows `quit action activated`, the child
got SIGTERM and exited, the app shut down. Afterwards `flatpak ps` had no spike instance,
nothing listened on 47800, and the monitor's `BackgroundApps` no longer listed it. The
Shell took the `quit` action path, not a kill.

Run B: permission set to `no` with `flatpak permission-set background background
dev.beaw.HoardSpike no`. The owner launched from the app grid (no dialog), closed the
window and waited 30 s or more; the spike never appeared in Background Apps. Log:

    22:31:50 app[2] startup (primary instance), ppid=1
    22:31:50 app[2] child started pid=8
    22:31:50 app[2] RequestBackground reply: response=1 (cancelled by user)
             results={'background': False, 'autostart': False}
    22:31:50 child[8] listening on 0.0.0.0:47800, parent pid 2
    22:32:12 app[2] window closed (hidden); app keeps running
    (nothing further: no quit action, no signal handled, no shutdown, no child signal)

Afterwards `flatpak ps` had no spike instance, the monitor's `BackgroundApps` listed only
Calendar and Epiphany, nothing answered on 100.86.205.45:47800, and the permission store
still held `no`. The host's user journal shows no line about the kill. Upstream
xdg-desktop-portal `desktop-portal/background.c` (main, read 2026-12-06) checks 5 s and
10 s after a change and sends SIGKILL to windowless instances whose permission is `no`.

Independent review (Opus) found claims stated beyond the evidence and two design gaps
(a kill while already windowless; every request rewrites autostart); fixed in
gnome.md and decisions 0009 and 0010.

## Next step

Close out: delete this file, tick the roadmap, file issues, open the pull request.
