# 0094: The Windows app draws its search box, its player's bar and its short messages itself, and keeps GNOME's keys

- Date: 2026-12-23
- Status: Accepted

## Context

The apps behave alike wherever the platform allows (owner, 2026-12-23). In three places
WinUI 3's stock control cannot do what the GNOME app does (read 2026-12-23,
[windows-screens.md](../design/windows-screens.md#findings-this-rests-on)):

- `AutoSuggestBox` has no key that completes one word of a longer query, and cannot
  mark a part of its text, where GNOME's entry completes on Tab and underlines a
  mistake.
- `MediaTransportControls` has its full-window button compiled out.
- WinUI has no short message of the app's own. `InfoBar` takes room in the layout, and
  Windows' guidance keeps it for a state that lasts.

Windows' own conventions also differ from GNOME's in some keys.

## Decision

The owner chose, on 2026-12-23, each as recommended:

- **The search box is the app's own**, behaving as GNOME's.
- **The player's control bar is the app's own**, as GNOME's.
- **Short messages are the app's own**: at the foot of the window, five seconds, one at
  a time, with one button such as Undo or Show. Over an `InfoBar` across the top and over no message.
- **The viewer's buttons are in the window's title bar**, over a command bar with
  labels under it.
- **The keys are GNOME's, with Windows' own added**: Ctrl+E also searches, Ctrl+Z
  undoes while a message shows, F6 moves between panes, Shift+F10 opens a menu, and the
  details are Alt+Enter and Ctrl+I, since Windows gives F10 to menus and has no key for
  a side pane. Over Windows' conventions first.

## Consequences

- Three custom controls to build and to make accessible, none of them seen on Windows:
  [windows-screens.md](../design/windows-screens.md#left-to-the-slices-that-build-it)
  lists what each must be shown to do.
- A question that destroys keeps Windows' own form: the button that acts at the left,
  and Cancel the default.
- The keyboard shortcuts' list is the same in both desktop apps but for six lines.
