# 0095: Outside its window the Windows app shows media controls, taskbar progress, a tray menu of three items, and can keep the PC awake

- Date: 2026-12-24
- Status: Accepted

## Context

[windows.md](../design/windows.md) left to the `design-windows` slice what plays out of
sight, whether the system's media controls are used, and whether the app may hold the
PC awake while it shares a library. Windows also offers surfaces GNOME has no like of:
progress on a taskbar button, and an icon in the notification area with a menu.

## Decision

The owner chose, on 2026-12-23 and 2026-12-24, each as recommended:

- **What plays shows in Windows' media controls, with play and pause only.** It keeps
  playing while the window is minimised or behind another, and stops when the viewer
  moves on or the window is closed. Over previous and next there too, and over staying
  out of the media controls.
- **Adding shows on the taskbar button, and a batch that finishes out of sight is a
  Windows notification.** Over the notification alone and over neither.
- **The notification area's menu is Open Hoard, one line of status, and Quit Hoard.**
  Over "Exit", the word Windows' older guidance uses, and over a switch for sharing in
  the menu.
- **Keep this PC awake while sharing is a switch, off in a new install.** On, Hoard
  holds off sleep from idleness only while sharing is on and the PC is on mains power.
  Over never asking Windows to stay awake, and over always doing so while sharing.

## Consequences

- If `spike-windows-playback` chooses LibVLCSharp, the media controls do not come by
  themselves and the app would fill them; the design keeps them only if that is small
  ([windows-screens.md](../design/windows-screens.md#what-the-spikes-may-change)).
- Taskbar progress is a Win32 call with no wrapper in Windows App SDK.
- The first time the window closes to the notification area, a notification says so:
  Windows hides a new icon in the overflow.
- A library on a laptop still sleeps with the lid. The sharing dialog says when the
  library is reachable, and the switch's own line says what it does not do.
