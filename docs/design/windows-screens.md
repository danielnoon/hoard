# Windows app: screens

Every screen of the basic Windows app, which M3 builds
([roadmap](../ROADMAP.md#windows-basic)): the control of each part, the layout, pointer
and keyboard, the states and the starting copy.

**No screen here has been seen on Windows**; only the player under one was tried, by a spike. It was written on 2026-12-23 and 2026-12-24
and approved by the owner on 2026-12-24, on Linux, from Microsoft's documentation and the WinUI source, and its pictures are
drawings. What is marked **Open** waits on a spike and is not settled:
[What the spikes may change](#what-the-spikes-may-change) lists it.

- The Windows app is the GNOME app in another toolkit: the apps behave alike wherever
  the platform allows (owner, 2026-12-23). **Where this file is silent, what
  [gnome-screens.md](gnome-screens.md) says of the same part holds**, with the control
  this file names in the widget's place and the label in sentence case. Each section
  names the GNOME section it stands on and states what differs.
- What the screens are for is in [interaction.md](interaction.md). The engineering
  (the package, the bundled server, pictures, the player) is in
  [windows.md](windows.md).
- Mockups are in [`mockups/windows/`](mockups/README.md), and the map of the app is
  [map/windows](mockups/map/windows.png). A reference such as
  [library](mockups/windows/library.png) (4) means callout 4 on that picture. A state
  or a menu with no Windows picture cites GNOME's picture of the same case. A mockup
  shows the layout and the copy; its font and its icons are stand-ins, since Segoe's
  cannot be rendered or committed here.
- What M4's parity adds (selection, the tag manager, managing collections, slideshows,
  library settings, adding by address) is not here.

## Reading this file

- **Controls** are WinUI 3's, in Windows App SDK 2.7. A part with no stock control is
  called **custom**, with what it is made of. A control from the Windows Community
  Toolkit is a dependency, asked of the owner by the slice that first wants it
  ([dependencies.md](dependencies.md)); this file names it as a candidate and says what
  the app draws instead.
- **Sizes** are in effective pixels, which Windows scales with the display's scale,
  the window's sizes included: the calls that size a window count the screen's own
  pixels, so the app multiplies by the window's scale.
- **Copy** is starting copy, in the strings catalog's sentence case, which is Windows'
  own ([strings.md](strings.md#capitals)): a capital on the first word and on a name
  (Hoard, the Inbox, the Trash, Windows). No full stop at the end of a label or of a
  body that is one sentence. An ellipsis on a menu item or button that needs more input
  before it acts. A string that GNOME shares is the same catalog key; where Windows
  needs other words ("this PC" for "this computer", "sign in" for "log in", "Settings"
  for "Preferences", "full screen" for "fullscreen") the key carries a `windows` form.
- **A short message** is this file's word for what gnome-screens.md calls a toast:
  [Short messages](#short-messages). On Windows "toast" is an old name for a system
  notification, so the word is not used.
- **Icons** are glyphs of Segoe Fluent Icons, the system's icon font, chosen by the
  slice that first draws each. An icon with no glyph there (the tag, the Inbox, a smart
  collection) is the app's own drawing.
- Every button that shows only an icon has a tooltip, given with it.

## The window

Pictures: [library](mockups/windows/library.png), [search](mockups/windows/search.png)
(7, 8). Stands on [gnome-screens.md, The window](gnome-screens.md#the-window).

One `Window`, its content extended into the title bar, holding two pages: the
**library** and the **viewer**. The viewer covers the navigation pane as well as the
grid, and leaving it returns to the library as it was. Over both is the layer
[short messages](#short-messages) show in. The window's backdrop is Mica.

### Size

| | |
|---|---|
| A new install opens at | 1200 × 760 px |
| Smallest | 640 × 480 px (owner, 2026-12-23; `OverlappedPresenter.PreferredMinimumWidth` and `PreferredMinimumHeight`) |
| Remembered | Size, position and whether it was maximised, saved by the app in its settings; full screen is not remembered. A remembered place that is no longer on any screen is not used |

### The title bar

A `TitleBar` control, 48 px high ([library](mockups/windows/library.png) (1, 2, 8)).
In order:

| Part | Control | Tooltip, key |
|---|---|---|
| Back | The title bar's back button. Unavailable with nowhere to go back to | "Back", Alt+Left |
| Pane button | The title bar's pane toggle | "Open navigation" or "Close navigation" |
| The app's icon and "Hoard" | | |
| Search | The custom box of [Search](#search), centred, 440 px wide at most; absent in the Trash and on [the welcome page](#a-new-install) | Ctrl+F, Ctrl+E |
| Add files | A `SplitButton` in the accent colour at the bar's end, before the window's buttons: a plus and "Add files"; the arrow opens [the add menu](#adding). A plus alone when the bar is short of room ([search](mockups/windows/search.png) (8)). Absent for a role that cannot add | "Add files" (Ctrl+O); the arrow, "More ways to add" |
| The window's buttons | Windows' own | |

- Add files is in the title bar, not in the row above the grid (owner, 2026-12-23), so
  it is there whatever the content shows.
- Back walks the places and searches visited, as Alt+Left does. There is no forward
  button; Alt+Right and the mouse's forward button go forward.
- The rest of the bar drags the window, and a double-click on it maximises.

### The navigation pane

A `NavigationView` with its own header and back button turned off
([library](mockups/windows/library.png) (3 to 7)). It is GNOME's
[sidebar](gnome-screens.md#the-sidebar) with these differences:

- **Head:** the library being shown, a custom item two lines high: the library's name,
  and under it "On this PC" or the name of the user it is signed in as there. A click
  opens [the list of libraries](#libraries) (owner, 2026-12-23, over a button in the
  title bar).
- **Places:** All, Inbox with its count as an `InfoBadge`, Tags, and Trash for someone
  who may see it.
- **Collections:** a heading with a plus at its end, tooltip "New collection", then the
  top-level collections. The heading and its plus stay when there are no collections.
- **Foot:** Share with other devices, only while the library shown is the one on this
  PC and the user administers it ([Share with other devices](#share-with-other-devices)),
  and Settings ([Settings](#settings)), the last item, where Windows puts it. Above
  them, the progress of files being added while there is any ([Progress](#progress)).
- There is no main menu. What GNOME's holds is here: sharing and Settings in the pane's
  foot, Keyboard shortcuts and About in Settings.

### What changes with width

One breakpoint and nothing else moves. It is the control's own for widening
(`ExpandedModeThresholdWidth`, 1008); the width under which the control would hide its
pane (`CompactModeThresholdWidth`, 641 by default) is set to nothing, since the
smallest window is narrower than it
([search](mockups/windows/search.png) (7, 8)).

| Window | Navigation pane | Details pane of the viewer |
|---|---|---|
| 1008 px and wider | Open beside the content, 280 px wide. The pane button narrows it to icons and widens it again, and the choice is remembered | Beside the media, 320 px |
| 640 to 1007 px | A strip of icons 48 px wide, each with its name as a tooltip. The pane button slides the whole pane over the grid; choosing a place, a click on the grid or Escape puts it away | The same |

- The pane never hides, so there is no narrow layout: no search button in place of the
  box, no sheet, no upload button in the title bar. GNOME's sections on a narrow window
  have no counterpart here.
- In the strip the library at the head is its icon; the Inbox's count is a dot on its
  icon; the Collections heading and its plus are absent, and New collection is in the
  add menu at every width; upload progress is a ring ([Progress](#progress)).
- A maximised window on a wide monitor is the same layout with more columns. The search
  box stays 440 px and centred.

### Colours

The library follows Windows' light or dark mode and its accent colour
([library-dark](mockups/windows/library-dark.png)). The viewer is
always dark, its title bar and the window's buttons included (`RequestedTheme` on the
page, and `AppWindowTitleBar.PreferredTheme` for the buttons Windows draws).

### Keys that work everywhere in the window

The keys are GNOME's, with Windows' own added (owner, 2026-12-23). The whole list is in
[interaction.md](interaction.md#windows-the-basic-flows); what differs from
[GNOME's table](gnome-screens.md#keys-that-work-everywhere-in-the-window):

| Do this | With |
|---|---|
| Move between the title bar, the navigation pane, the content and the details | F6, Shift+F6 |
| Open the menu of what has the focus | Shift+F10 or the Menu key |
| Settings | Ctrl+comma |
| Keyboard shortcuts | F1, Ctrl+? |
| Undo the last move to the Trash or mark as triaged, while its message shows | Ctrl+Z |
| Close the open dialog, or the window when there is none | Ctrl+W; Alt+F4 closes the window, as everywhere on Windows |
| Quit Hoard | Ctrl+Q |

F9 and F10 are not used: Windows gives F10 to menus and has no key for a side pane. The
details are Alt+Enter and Ctrl+I ([The viewer](#the-viewer)).

**One dialog at a time.** WinUI shows one `ContentDialog` and refuses a second, so:

- While a dialog is open, a key or a control that would open another does nothing (F1,
  Ctrl+O, Ctrl+comma, the navigation pane behind it).
- A pairing link that arrives while a dialog is open brings the window up and waits:
  its confirmation opens when that dialog is closed.
- Quitting while files are being added, with a dialog open, closes that dialog as
  Escape does and then [asks](#closing-while-files-are-being-added). What was typed in
  it is lost, as it is when Hoard quits.

When the window opens, focus is in the grid.

## Getting in

Stands on nothing in gnome-screens.md: the GNOME app of M2 has one library and never
asks. The steps are [interaction.md's](interaction.md#getting-in-and-libraries).

### A new install

Pictures: [first-run](mockups/windows/first-run.png) (1 to 4). Hoard opened with no
library, its own or paired, shows the **welcome page** (1) in place of the library: the title bar with
no search and no Add files, no navigation pane, and in the middle "Welcome to Hoard",
"Where would you like to keep your collection?", two choices (owner, 2026-12-23, over
starting a library unasked), and under them "You can do the other later, from the list
of libraries.":

| Choice | Under it | Does |
|---|---|---|
| **Start a library on this PC** | "Keep pictures, video and sound here. Your phone and other devices can reach it while this PC is on." and, apart, "The library is part of Hoard on this PC: uninstalling Hoard deletes it." (2) | Starts the bundled library and shows it, empty, with "Add your first files". From then on [the background](#background-and-quitting) applies |
| **Connect to a library** | "Use a library someone else runs, or one on another of your devices, with a pairing link." (3) | Goes to [pairing](#pairing) |

- Nothing is started and nothing runs until one is chosen. Closing the window quits.
- Neither choice closes the other (4): [the list of libraries](#libraries) has both.
- A pairing link opened on a new install goes straight to pairing's confirmation, and
  Cancel there returns to this page.
- The page is shown whenever Hoard is opened with no library, so again after the last
  paired library was forgotten on a PC with none of its own.

### Pairing

Pictures: [pairing](mockups/windows/pairing.png). By link only (owner, 2026-12-23): a
pairing code is 32 characters and every address
([auth.md](auth.md#pairing)), which nobody types, and a PC has no camera pointed at
another screen. On a new install the steps are the window's content; reached from the
list of libraries they are a `ContentDialog` over the library.

1. **The link** (1, 2): "Connect to a library", "Paste the pairing link you were sent.
   To use a library of your own from another device, make a link there: Share with
   other devices, then Copy link.", a `TextBox` "Pairing link" with the button "Paste" beside it, "Back" and
   the accent "Continue", unavailable while the field is empty. A Hoard link that is on
   the clipboard when the step opens is filled in already. A link opened from another
   app (`hoard://pair`, [windows.md](windows.md#packaging)) brings Hoard's window up at
   step 2.
2. **Confirmation** (3 to 5): "Pair with Atelier?", then "Library", "Address" and "You
   will be", read from the library without using the code up: "Robin, an editor" for a
   device being added, with "This PC becomes one of Robin's devices in that library."
   under them; "You will join as Robin, an editor" for an invite. A `TextBox` "This
   PC's name", filled in with the PC's name, and under it "How the library lists this
   PC among its devices.". "Cancel" and the accent "Pair",
   which uses the code and shows a `ProgressRing` while the library is asked.
   When this PC is already paired with that library (`CodeLook::replaces`), a line says so
   and that pairing again replaces that, as Android's confirmation does; its words are
   the owner's to approve with the slice.
3. The window shows the new library at All.

As a dialog, step 1 has "Cancel" where the page has "Back", and Cancel at either step
closes the dialog and leaves the library that was shown.

What can go wrong shows in an `InfoBar` under the field, at step 1 on Continue or at
step 2 on Pair (6): a link that was used, has run out or is not Hoard's; no answer from
any of its addresses, "The library did not answer", naming the addresses tried, with
"Try again" in Continue's place, which does not use the code up; an app or a library too old for the other; a device name the library
does not take.

### Libraries

[library](mockups/windows/library.png) (3, 4). A `Flyout` from the head of the
navigation pane:

- A row for each library, the one on this PC first, then each paired one in the order
  it was paired: its name, and under it "On this PC" or "Signed in as Robin, editor".
  The one shown has a check mark. Choosing another shows it, at the place it was left.
- "Pair with another library…", which opens [pairing](#pairing) as a dialog.
- "Start a library on this PC", only while this PC has none.
- "Manage libraries", which opens [Settings](#settings) at its libraries.

Forgetting the library being shown ([Settings](#settings)) shows the library on this
PC, or with none the paired library first in the list, or with none left
[the welcome page](#a-new-install).

One window shows one library at a time. Everything in it (the places, the search, the
upload list, the title bar's Add files) belongs to the library named at the head.
Files being added to one library go on being added while another is shown, and the
pane's foot says so for whichever is adding.

### A paired library that cannot be reached

A paired library is somebody else's server, so GNOME's
[starting states](gnome-screens.md#starting) do not fit it. In their place:

| State | The content shows |
|---|---|
| Connecting | Nothing for the first second, then a `ProgressRing` and "Connecting to Atelier…" |
| No answer | "Atelier cannot be reached", the reason in a sentence, "Try again". The app goes on trying by itself |
| The connection is lost with a grid on screen | The grid stays, under an `InfoBar`: "Atelier cannot be reached. Trying again…" |
| The library no longer accepts this PC | "This PC is no longer paired with Atelier", "Its device was removed in the library.", "Forget this library" |

Two states have no row yet, and their words are the owner's to approve with the slice:

- **A library whose token this PC no longer holds** (the core's `needs_pairing`: its entry
  was deleted in Credential Manager, say). It arrives as the last row does, but its
  device was not removed in the library, and what helps is to pair again.
- **A library that refuses the connection for another reason** (`ConnectionEnd::Refused`).
  The core goes on trying, and the state leaves by itself once the library takes the
  connection; Android says "Couldn’t open" with the library's name.

The library on this PC has GNOME's states as they are, with "Start again" and "Copy
details", each an `InfoBar` where GNOME has a banner and a centred page where GNOME has
a status page.

## A grid

Pictures: [library](mockups/windows/library.png) (9, 10). Stands on
[gnome-screens.md, A grid](gnome-screens.md#a-grid): the tiles, the folder tiles, the
badges, the path bar, new items, the order and every state are GNOME's.

**Open: `spike-windows-grid`.** `ItemsView` with a uniform grid layout is the
candidate ([windows.md](windows.md#grid)). What a person is meant to see is written
here; which control gives it, how it scrolls and how it loads are the spike's.

What differs from GNOME:

- **The row above the grid** begins with the path bar, a `BreadcrumbBar`, or the
  place's name, then the counts, and ends with the button "Sort and view"
  ([library](mockups/windows/library.png) (9)), which opens a `Flyout` holding GNOME's
  [view options](gnome-screens.md#view-options): the order as `RadioButtons`, its
  direction, and the tile size as four linked toggle buttons. While a search is shown the
  order in force is written before the button ([search](mockups/windows/search.png)
  (3)).
- **Pointer:** a tile under the pointer is drawn with the control's own hover. A click
  opens; a right-click, or a press and hold, opens the tile's menu, a `MenuFlyout`.
- **Keys** are [GNOME's](gnome-screens.md#keyboard); Ctrl+E searches as Ctrl+F
  does, and Ctrl+I opens the focused item with its details as Alt+Enter does. Space does nothing, kept for M4's selection.
- **The tile's menu** is [GNOME's](gnome-screens.md#the-tiles-menu) in sentence case:
  Open, Details (Alt+Enter), Copy (Ctrl+C), Open in another app…, Open original in
  another app…, and for someone who may triage Mark as triaged (Ctrl+M) and Move to
  Trash (Delete). Open in another app hands the file to Windows' Open with dialog.
- **A count** is written as GNOME writes it, its digits ungrouped ("1204 items"): a
  number in the catalog may be a port as well as a count, so the generated file groups
  none ([strings.md](strings.md#the-windows-file)).
- **The states** (loading, nothing here, nothing found, a place that is gone, the
  library not answering) are GNOME's words on a centred page, with an `InfoBar` where
  GNOME has a banner.

## Search

Pictures: [search](mockups/windows/search.png). Stands on
[gnome-screens.md, Search](gnome-screens.md#search): the query, what completes, the
scope, the line above the results, a mistake and history are GNOME's.

- **The box is the app's own** (owner, 2026-12-23), a custom control around a
  `TextBox` with a `Popup` for the suggestions, over WinUI's `AutoSuggestBox`, which
  has no key that completes one word of a longer query and cannot mark part of its
  text. Ctrl+F, Ctrl+E or a printable key typed in the grid puts the cursor in it (1).
  Escape is [GNOME's](gnome-screens.md#the-entry): it closes the suggestions if they
  are open, and otherwise ends the search and returns to the place with the focus in
  the grid.
- **Suggestions** (2) hang from the box at its width. Up and Down choose, Tab
  completes, Enter completes and searches; a line at their foot says so: "Tab
  completes, Enter completes and searches".
- **Scope** (5): two linked toggle buttons at the start of the row above the grid, the
  place's name and "Everywhere", while a search that began inside a place is shown.
  Shift+Ctrl+F searches everywhere.
- **The line above the results** (3): "38 results", "in Reference › Anatomy", then the
  order.
- **A mistake** (4, 6) is underlined in the box where it is, a wavy line the app draws
  over the text; its reason takes the count's place, and the last good results stay,
  dimmed, and still open.
- **The Trash is not searched**: the title bar has no box while it is shown.

## The viewer

Pictures: [viewer](mockups/windows/viewer.png),
[viewer-video](mockups/windows/viewer-video.png). Stands on
[gnome-screens.md, The viewer](gnome-screens.md#the-viewer): what it shows for each
kind of item, stepping, zoom, the wheel, hiding the controls, and its states are
GNOME's.

### Title bar

The viewer has no bar of its own: its buttons are in the window's title bar (owner,
2026-12-23, over a command bar with labels under it), which is dark with the page
([viewer](mockups/windows/viewer.png) (1 to 5)).

| Part | Tooltip, key |
|---|---|
| Back | "Back"; Escape, Alt+Left |
| The item's title, or its file name, and under it "12 of 1204" | |
| Mark as triaged, for someone who may triage, while the item is in the Inbox | "Mark as triaged", Ctrl+M |
| Move to Trash, for someone who may triage | "Move to Trash", Delete |
| Restore, a button with its label, in [the Trash's viewer](#the-trash) | |
| Details, a toggle | "Details"; Alt+Enter, Ctrl+I |
| More, which opens the item's menu | "More" |
| The window's buttons | |

The item's menu (6), a `MenuFlyout`: Copy (Ctrl+C), Open in another app…, Open original
in another app… for an item the library converted, Full screen (F11), which reads Leave
full screen while it is, and for someone who may triage Mark as triaged and Move to
Trash again; in the Trash's viewer, Restore and for an admin Delete permanently….

**The title bar does not fade.** It is a dark strip above the media, not over it, and
it stays, with its buttons and Windows' own: the window's buttons are Windows' to
draw and cannot fade, and a bar that kept only those would look broken. What fades
after three seconds without the pointer moving is what lies over the media (the side
buttons, the zoom box, the player's bar), and over a playing video the pointer. This
differs from GNOME, whose header is over the media and fades with them. In full screen
the title bar is hidden with the rest and comes back with them when the pointer moves.

### Controls over the media

- **Previous and next** (7): two round buttons at the middle of the side edges; the one
  with nowhere to go is absent. Page Up and Page Down from anywhere, Left and Right on
  a picture, and the wheel while Settings' Scroll wheel is Previous and next.
- **A picture** (8) has a box at the bottom right: zoom out, the level, which fits the
  picture again, zoom in, full screen.
- **A video or a sound** has the app's own bar
  ([viewer-video](mockups/windows/viewer-video.png) (1 to 5); owner, 2026-12-23, over
  Windows' stock transport controls, whose full screen button does nothing in WinUI 3):
  play or pause, the time played, the seek bar, the length, volume with mute,
  subtitles when the item has any, playback options (Speed, Audio track, Repeat) and
  full screen. Its parts, its keys and its two menus are
  [GNOME's](gnome-screens.md#controls-over-the-media).
- **Full screen** is the window's own (`AppWindowPresenterKind.FullScreen`): F11, F on
  a video or a sound, a double-click on the media. It hides the window's buttons and
  keeps everything else.

The player fills the bar and both menus; volume and mute were not tried
([windows.md](windows.md#video-and-audio)). It does not say when it waits, so the ring
([viewer-video](mockups/windows/viewer-video.png) (7)) follows the app's own stream. A video
whose playing stops well before its length says that the rest could not be played (owner, 2026-12-30).

### Playing out of sight

Owner, 2026-12-23:

- A video or a sound **keeps playing while the window is minimised or behind another**.
  It stops when the viewer moves to another item or goes back to the grid, and when the
  window is closed, whether or not Hoard stays in the background.
- **Windows' media controls show what plays**
  ([viewer-video](mockups/windows/viewer-video.png) (6)): the item's title, "Hoard",
  its thumbnail, and play and pause. The keyboard's play and pause key does the same.
  They carry no previous and next: stepping through a grid is the viewer's, and a key
  that changed what the window shows from outside it would surprise.
- The title and the thumbnail there are the app's to set; the buttons come with
  Windows' own player.
- When nothing plays, Hoard is not in the media controls.

### Details

[viewer](mockups/windows/viewer.png) (9 to 11). A pane 320 px wide beside the media at
every width, in the dark theme with the page. There is no sheet. What it holds, how
each row edits and saves, and what happens to an edit that is not saved are
[GNOME's](gnome-screens.md#details), with these controls:

| Row | Control |
|---|---|
| Title, a text field, a web address | `TextBox` |
| Description | A `TextBox` of several lines |
| Tags | Custom: chips, each with a cross, and a `TextBox` with the suggestions of [Search](#search). The Toolkit's `TokenizingTextBox` is the candidate it is drawn instead of. Ctrl+T puts the cursor in it |
| A rating | `RatingControl`; a click on the present rating clears it |
| A number | `NumberBox` |
| A date | A `TextBox` that takes a typed date, with a button that opens a `CalendarView` in a `Flyout`, as [GNOME's](gnome-screens.md#a-date): `CalendarDatePicker` takes no typing |
| A yes or no | `ToggleSwitch` |
| A single choice | `ComboBox` |
| Added, Changed, the file | Text |

WinUI ships no input validation: a value the library refuses is said in a line under
its row, in the colour of an error.

## An item's state

Stands on [gnome-screens.md, An item's state](gnome-screens.md#an-items-state): where
Move to Trash and Mark as triaged are offered, to whom, what follows in a grid and in
the viewer, and each failure are GNOME's. What differs:

- The buttons are in [the viewer's title bar](#title-bar) and the two menus.
- What was done is said in a [short message](#short-messages) with Undo:
  "“hands-ref-07.png” moved to Trash", "“hands-ref-07.png” marked as triaged"
  ([trash](mockups/windows/trash.png) (8)).
- Ctrl+Z does what Undo does while the message shows, with the focus anywhere but in a
  text field, where it is the field's own.

### Short messages

Custom (owner, 2026-12-23, over an `InfoBar` across the top, which takes room from the
content and which Windows' guidance keeps for a state that lasts): a rounded box at the
foot of the window, centred, over the content, holding one line, at most one button
("Undo", "Show", or "Try again" on a failure that may pass) and a cross that puts it
away.

- Five seconds, one at a time; a newer one takes the place of the one before.
- It belongs to the window and not to a page, so one made in the viewer is still there
  in the grid.
- It does not take the focus. F6 reaches its button, and it is announced to a screen
  reader when it shows.
- It is the place of everything gnome-screens.md calls a toast: "Address copied to
  clipboard", "10 items added", an edit that could not be saved.

## The Trash

Pictures: [trash](mockups/windows/trash.png). Stands on
[gnome-screens.md, The Trash](gnome-screens.md#the-trash): who sees it, its grid, its
viewer, Restore, and the progress of an emptying are GNOME's. What differs:

- The Trash is the fourth place (1). The title bar has no search box (2). The row above
  the grid holds "Trash", the count and, for an admin, the button "Empty Trash…"
  (3, 4), with Sort and view after it. A tile's menu ends with Restore and, for an
  admin, Delete permanently… (5).
- **Delete permanently…** and **Empty Trash…** each ask in a `ContentDialog`, with
  GNOME's words. The first is drawn (6, 7): "Permanently delete “hands-ref-07.png”?",
  "It will be removed from the library with its files. This can't be undone.", with
  "Delete" and "Cancel". The second, not drawn: "Empty the Trash?", "Every item in the
  Trash will be permanently deleted with its files. This can't be undone.", with "Empty
  Trash" and "Cancel"; it gives no count, as on GNOME. The button that destroys is at the left, where Windows puts the action,
  and is named for what it does. **Cancel is the default** and Escape's, so Enter
  pressed at once deletes nothing.
- While the Trash is emptied the button's place holds a `ProgressRing` and "Emptying…
  500 of 2140" (9).

## Adding

Pictures: [adding](mockups/windows/adding.png). Stands on
[gnome-screens.md, Adding](gnome-screens.md#adding): where files go, Add with options,
the upload list's rows, a finished batch, and what closing does are GNOME's.

- **Add files** (1) opens Windows' file picker for several files, filtered to
  pictures, video and sound, with "All files" beside it. What is chosen starts
  uploading at once.
- **The add menu** (2), a `MenuFlyout` from the arrow: Add files… (Ctrl+O), Add
  folder…, Add with options… (Shift+Ctrl+O), and New collection… (Shift+Ctrl+N) for a
  role that can make one. Windows has no picker that takes files and folders together,
  so there are two items.
- **Add with options** and **New collection** are `ContentDialog`s holding what
  [GNOME's](gnome-screens.md#add-with-options) [dialogs](gnome-screens.md#making-a-collection)
  hold. The accent button, "Add" or "Create", is at the left and the default; "Cancel"
  at the right. A refusal keeps the dialog open with the reason under the field.
- **Drop and paste** (6): files or folders dropped anywhere on the window are added,
  under an overlay that says "Drop to add 12 files". Ctrl+V adds files or a picture
  from the clipboard.

### Progress

- **At the foot of the navigation pane** (3), while files are added or a failure has
  not been looked at: "Adding 7 of 12", "40 seconds left", and a `ProgressBar`. With
  the pane a strip of icons it is a `ProgressRing`. A click opens the upload list.
- **The upload list** (4, 5) is a `Flyout` from there: a row for each file with what it
  is doing and what can be done, and "Cancel all".
- **On the taskbar** (9; owner, 2026-12-23): Hoard's button carries the batch's
  progress while the window exists, and turns to the error colour while a failure has
  not been looked at.
- **A finished batch** with the window in front is a short message, "10 items added"
  with "Show" (7). With the window closed, minimised or behind another it is a Windows
  notification, once per batch (8): "12 items added", "They are in the Inbox.",
  "Show", which brings the window up at the Inbox. With failures: "2 files couldn't be
  added", "10 items were added", "Show details".

### Closing while files are being added

As [GNOME's](gnome-screens.md#closing-while-files-are-being-added): closing the window
hides it when Hoard stays in the background, and the files go on being added. When
closing quits, a `ContentDialog` asks first: "Stop adding files?", "5 of 12 files have
not been added yet. Closing Hoard now stops them, and they will have to be added
again.", with "Stop and close" at the left and "Keep open" the default and Escape's.
Quit Hoard asks the same, bringing the window up to ask.

## Share with other devices

Pictures: [share](mockups/windows/share.png). Stands on
[gnome-screens.md, Share With Other Devices](gnome-screens.md#share-with-other-devices):
the switch, the addresses, the code and its life, what goes wrong are GNOME's. A
`ContentDialog` 540 px wide with one button, "Close". Offered only for the library on
this PC, to its admin. What differs:

- **Share on the network** (1) says under it "Other devices can reach this library
  while you are signed in to Windows and this PC is awake": a PC sleeps, and its user
  signs out ([windows.md](windows.md#who-it-is-for)).
- **Keep this PC awake while sharing** (3), a switch, off in a new install (owner,
  2026-12-24): "Only while it is plugged in. Closing the lid or choosing Sleep still
  puts it to sleep." On, Hoard asks Windows not to sleep from idleness while sharing is
  on and the PC is on mains power, and stops asking when either ends. It does not keep
  the screen on. The same switch is in [Settings](#settings).
- **The addresses** (2), each with a Copy button, Tailscale's first.
- **Add a device** (4): the code for a phone to scan, and "Copy link", which is how
  another PC is paired ([Pairing](#pairing)): "Scan this with Hoard on the device, or
  send the link to it. It becomes one of your devices."
- **Close** (5) leaves sharing as it was set; the dialog stays open while devices are
  added one after another.
- Windows may ask, the first time sharing is turned on, whether to let Hoard through
  its firewall. Whether it does is [`spike-windows-package`'s](windows.md#packaging).

## Settings

Pictures: [settings](mockups/windows/settings.png). A page of the window, chosen from
the navigation pane's last item (9) or with Ctrl+comma, as Windows' guidance has it:
not a dialog. It is a place in Back's history like any other, but Hoard never reopens
at it: a new start shows the place last open. The title bar keeps its search box and
Add files, which belong to the library shown: a search typed here searches everywhere
in it and shows the results, and files added go where they go from All. Its rows are cards, each a title, a line under it and a control at its end (the
Toolkit's `SettingsCard` and `SettingsExpander` are the candidates). It holds what
GNOME's [Preferences](gnome-screens.md#preferences) holds, and the libraries.

**Library on this PC** (absent when this PC has none)

- **Status** (1): "Starting", "Running", or "Stopped" with the button "Start again".
- **Location** (2): where the library is kept, with a Copy button, and after the path
  "Uninstalling Hoard deletes this library". A packaged app runs no code when it is
  uninstalled, so it cannot warn then
  ([decision 0090](../decisions/0090-the-windows-apps-library-is-removed-with-the-app.md));
  it says so here and on [the welcome page](#a-new-install), before there is a library
  (approved by the owner with this file, 2026-12-24).
- **Share with other devices**: opens that dialog; under it "Off", or "On" and the
  first address.

**Background** (absent when this PC has no library)

- **Run in background** (3), on in a new install: "Keep the library reachable and
  finish adding files when the window is closed. Hoard stays in the notification
  area." Off, closing the window stops the library and quits.
- **Start when you sign in** (4), off in a new install, as on GNOME: "Start Hoard
  without a window when you sign in to Windows". It needs Run in background. When it
  was turned off in Windows' own settings the switch is off and unavailable, and the
  line reads "Turned off in Windows Settings › Apps › Startup": Hoard cannot turn it
  back on.
- **Keep this PC awake while sharing** (5): as in the sharing dialog, "Only while it is
  plugged in".

**Viewer**

- **Scroll wheel** (6), a `ComboBox`: "Previous and next", the default, or "Zoom".

**Libraries** (7)

- A card for each library, which opens: for a paired one, "This PC's name there" with
  "Rename", and "Forget this library", "Signs this PC out of it. The library and its
  items are not changed.", with "Forget", which asks first. The library on this PC has
  neither.
- "Pair with another library…", and while this PC has no library, "Start a library on
  this PC", with the welcome page's warning under it.

**About** (8), a card that opens: the version; "Keyboard shortcuts", which opens a
`ContentDialog` listing every key by the sections of
[GNOME's](gnome-screens.md#keyboard-shortcuts-and-about) (F1 and Ctrl+? open it from
anywhere); the licences, ffmpeg's among them ([windows.md](windows.md#ffmpeg)); links
to the website and the issue tracker; and "Copy details", which copies the versions of
the app and the library and the library's last lines of output.

## Background and quitting

Pictures: [tray](mockups/windows/tray.png). Stands on
[gnome-screens.md, Background and quitting](gnome-screens.md#background-and-quitting)
and [windows.md](windows.md#the-bundled-servers-lifetime).

**An app with a library on this PC:**

- **Closing the window** leaves Hoard running without one when Run in background is
  on, and quits it otherwise, and while the library is stopped.
- **The notification area** has Hoard's icon while Run in background is on (1). A click
  or a double-click opens the window. Resting the pointer on it shows "Hoard" and the
  line of status.
- **Its menu**, on a right-click (2 to 4; owner, 2026-12-24): "Open Hoard", in bold as
  the default; one line of status that only shows, GNOME's ("Library running", "Shared
  on the network", "Adding 5 files", "Starting the library", "Library stopped"); and
  "Quit Hoard". "Quit" is the word every Hoard app uses; Windows' older "Exit" is not
  (owner, 2026-12-24). The menu has no switch for sharing.
- **The first time closing the window leaves Hoard running**, a Windows notification
  says so, once (5): "Hoard is still running", "Your library stays reachable. Open or
  quit Hoard from its icon in the notification area." Windows keeps a new icon in the
  overflow, behind the arrow, until the user drags it out (6), so the icon alone would
  not be found.
- **Quitting** is Quit Hoard in that menu, or Ctrl+Q in the window. Both stop the
  library, as on GNOME.
- **Opening Hoard** again, from Start or by a pairing link, brings the window back.

**An app that only connects** runs nothing worth keeping (owner, 2026-12-23): closing
its window quits it, after [asking](#closing-while-files-are-being-added) while files
are being added. It has no icon in the notification area and does not start at sign-in,
and Settings has no Background group.

## What the spikes may change

Each line is what this file drew as the intended look, with what its spike may find
instead, or has found.

**`spike-windows-grid`** ([windows.md](windows.md#grid)):

| Drawn | May change |
|---|---|
| A grid of 100,000 square tiles in `ItemsView`, fetched by position | The control. `ItemsView` ignores the interfaces that load a list by range, and a jump to a far position was mended in its source only on 2026-12-23 and is in no release. A panel of the app's own is the fallback |
| Dragging the scroll bar to any position | How far a drag can jump, and what shows on the way: empty tinted squares are drawn |
| Four tile sizes, and the columns each gives | The steps, from what the layout measures |
| A click opens, Space does nothing, a focus ring on the keyboard's tile | `ItemsView` with no selection invokes on a click, Enter and Space alike; whether Space can be kept free |
| A tile that changes, moves or leaves is updated in place, and the "new items" pill | What the control does when its source changes under it |
| Pictures decoded in Rust appearing as the grid scrolls | The cost, and so the size of thumbnail asked for and how far ahead it loads |

**`spike-windows-playback`** ([windows.md](windows.md#video-and-audio)) has reported,
2026-12-30:

| Drawn | Found |
|---|---|
| Every format of the set plays, with seeking | Holds, with FFmpegInteropX under `MediaPlayerElement`. The app chooses AV1's decoder, or it is black on some PCs |
| Subtitles and Audio track in the bar's menus | Hold, from the playback item. Nameless subtitle tracks that appear while it plays are left out |
| Speed, and Repeat | Hold |
| The thumbnail until the first frame, a ring while it waits or seeks | Holds for a seek. The player says nothing of waiting: the app's stream does |
| Windows' media controls with play and pause | Hold, by themselves; the app sets the title. A thumbnail there is untried |
| The app's own control bar and full screen | Nothing: they do not lean on the player |

## What this adds to what the core and the server are asked for

Beyond [interaction.md](interaction.md#what-each-screen-needs-from-the-core):

| Of | What |
|---|---|
| The paired libraries | That a list can have no bundled library, and gain one later; the state of each library's connection apart from the one shown; that a library no longer accepts this device, told from one that does not answer |
| Pairing | Looking at a link's code and pairing with a device name, on a desktop as on Android: already the core's |
| The Windows app | The power request, the notification area, the taskbar's progress, Windows' media controls and its notifications are the platform's and stay in the app |

## Left to the slices that build it

Each is a fact to find on Windows, not a decision about what a person sees. A slice
that finds the design cannot be built as written stops and says so.

- Everything, in the plain sense: no control named here has been run. The first slice
  with a window checks the frame (`TitleBar` with a search box and a split button in
  it, `NavigationView` under it, the viewer's page over both, Mica) before the rest is
  built on it.
- The search box: drawing a wavy line under part of a `TextBox`'s text from the
  rectangles it reports for its characters; the suggestions' `Popup` keeping the
  keyboard in the box; Tab taken by the box while suggestions show.
- A short message: its layer over a `ContentDialog`, its announcement to a screen
  reader, and F6 reaching it.
- The dark viewer: the title bar's own buttons and Windows' caption buttons following
  the page's theme, and a `MenuFlyout` opened from it.
- Whether a `ContentDialog`'s left button can be the destructive one without the accent
  colour, and its default set to the close button.
- The notification area: which of H.NotifyIcon.WinUI and the Win32 call draws the icon
  ([windows.md](windows.md#the-bundled-servers-lifetime)); a bold default item in its
  menu; and, with that library, its efficiency mode turned off, since it lowers the
  process's priority and the bundled server is the process's child.
- Start at sign-in: what the app is given to know it was started that way, and what the
  switch reads after the user turned it off in Windows.
- The power request: that it ends with sharing, with mains power and with the app, and
  what Windows does with it on a laptop in Modern Standby.
- Taskbar progress, which has no call in Windows App SDK and is Win32's.
- Windows' pickers remembering their last folder; a folder read through to its files.
- Copy and Open in another app: what Windows' clipboard and its Open with dialog need
  of a file the app holds only as bytes.
- A notification's button bringing up a window that is hidden, and a notification
  withdrawn when the window comes to the front.
- Remembering the window's place across monitors that change.
- The window's smallest size in effective pixels, on a monitor whose scale is not 100%
  and when the window moves between monitors of different scales; and the navigation
  pane staying a strip at 640 px.
- `x:Bind` to the generated strings where there is no page behind the XAML (a style, a
  bare resource dictionary): [strings.md](strings.md#the-windows-file).

## Findings this rests on

Read on 2026-12-23, by three research passes at primary sources: Microsoft Learn's
pages for Windows App SDK 2.7 and WinUI 3, the design and writing guidance for Windows
apps, the microsoft-ui-xaml repository's source and issues, the Windows Community
Toolkit's and H.NotifyIcon's repositories, the Store's policies, and Hoard's own
`xtask`. Nothing was run; each is what the page or the source says.

**Frame**

- `NavigationView`: its pane is 320 px by default and 48 px compact; it goes compact
  under 1008 px and to a hidden pane under 641 px by default, both thresholds the
  app's to set. A group's heading is not drawn while the pane is compact. It has footer
  items and a footer area, and an `InfoBadge` for a count.
- `TitleBar` is a control of Windows App SDK: 48 px with content in it, a back button
  and a pane toggle of its own, room for content in the middle and at its end. The
  guidance centres search in it. The caption buttons are Windows' and take their theme
  from `AppWindowTitleBar.PreferredTheme`, not from XAML.
- A window's smallest size is `OverlappedPresenter`'s `PreferredMinimumWidth` and
  `PreferredMinimumHeight`. Saving a window's placement for the app is experimental in
  the SDK, so the app saves it. Full screen is a presenter kind.

**Controls**

- `ItemsView`: with selection off, a click, Enter and Space each invoke an item. It
  does not use `ISupportIncrementalLoading` or `IItemsRangeInfo`. Its issue 13379, a
  scroll to a far index landing wrongly, was fixed in source on 2026-12-23.
- `AutoSuggestBox` puts a suggestion chosen with Up or Down into the box and submits
  on Enter; it has no key that completes the word at the cursor and leaves the rest of
  the text, and no way to style part of its text. `RichEditBox` can underline a span but not colour the line.
  `TextBox.GetRectFromCharacterIndex` gives where a character is drawn.
- WinUI has no transient message of the app's own. `InfoBar` takes room in the layout,
  and the guidance keeps it for a state of the app, not the confirmation of an action.
  The guidance prefers undo to asking before a delete that can be undone.
- `ContentDialog`: the primary button at the left and the close button at the right;
  Escape is the close button; a default button can be named; one at a time; its
  closing can be refused, which keeps it open for a reason. It has no destructive
  style.
- `MediaTransportControls`' full-window button is compiled out of WinUI 3 (issue
  10418). `MediaPlayerElement` over Windows' `MediaPlayer` gives the system's media
  controls their buttons by itself; the title and the thumbnail are the app's to set. FFmpegInteropX 2.1.0 lists subtitle and audio tracks through
  `CreateMediaPlaybackItem()`.
- `CalendarDatePicker` takes no typed date. `RatingControl` clears on a click on the
  present value. `NumberBox` exists. No input validation ships in WinUI 3.
- The Community Toolkit (8.3, MIT) has `SettingsCard`, `SettingsExpander`,
  `TokenizingTextBox`, with bugs open, and `Segmented`.
- Segoe Fluent Icons is Windows' own and cannot be shipped to another platform or
  committed here.

**Windows' conventions**

- Keys: Ctrl+F and Ctrl+E search; Alt+Left and Alt+Right; F5; Shift+F10 for a menu;
  Alt+Enter for properties; Delete; F6 between panes; F11. Nothing is set down for a
  list of shortcuts or for Settings.
- Writing: sentence case throughout. The ellipsis rule (a command that needs more
  before it acts) is in the older Win32 guide and is kept.
- Settings is a full page, reached from the navigation pane's foot, with About last.
- The notification area's guidance dates from Windows 7: a left click does the most
  useful thing, a right click opens a menu whose default is first and bold, and the
  last item leaves the program. A new icon goes to the overflow and only the user
  brings it out. No guidance was found for what to say the first time a window closes
  to it.
- The Store's policy asks that an app's value be clear on first run; it says nothing
  of running in the background, of starting at sign-in or of holding a PC awake.

**The platform**

- A packaged desktop app's startup task shows no consent dialog; once the user turns
  it off in Windows, the app cannot turn it on.
- A power request can hold off sleep from idleness. It does not hold off the lid, the
  power button or Sleep. On battery in Modern Standby Windows ends it five minutes
  after the sleep timeout; on mains power it lasts.
- Progress on a taskbar button is `ITaskbarList3`, with no wrapper in the SDK, and
  needs a window.
- The SDK's pickers take several files or several folders, with filters; none takes
  both.
- An app notification holds up to three lines of text and buttons, and its button
  starts or reaches the app.
- Uninstalling, and Reset in Windows' settings, delete a packaged app's data. Repair
  keeps it.
