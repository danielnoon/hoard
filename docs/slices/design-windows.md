# Slice: design-windows

- Track: design-windows, milestone M3
- Design areas: [windows.md](../design/windows.md),
  [interaction.md](../design/interaction.md), [strings.md](../design/strings.md), the
  [mockups](../design/mockups/README.md); new: `docs/design/windows-screens.md`
- Issues taken: none
- Model: extra large. A design slice has no implementer: the track's session does the
  work, and the hardest decision is how a third desktop app, which also pairs and is
  given to people who are not developers, enters an interaction model written for two
  apps without reshaping what the other two built.

## Goal

The basic Windows app's screens and flows are written down and drawn, approved by the
owner, at the level from which its screens can be cut into slices, with what waits on
`spike-windows-grid` and `spike-windows-playback` marked open and nothing of them
presented as settled.

## Acceptance checks

- [ ] `docs/design/windows-screens.md` says, for everything the basic app does
      ([roadmap](../ROADMAP.md#windows-basic)): the control of each part, the layout and
      what changes with the window's width, pointer and keys, states, and starting
      copy, for a new install and getting in (a library of its own, pairing by link or
      typed code, both), the window and its navigation, a grid, search, the viewer for
      pictures, video and sound, the details and their editing, an item's state and the
      Trash, adding, sharing and adding a device, the paired libraries and switching,
      settings, the tray icon, background running and quitting. Behaviour that is the
      GNOME app's is cited from [gnome-screens.md](../design/gnome-screens.md), not
      repeated; what differs on Windows is stated. Shown by reading its sections
      against this list.
- [ ] Each point [windows.md](../design/windows.md) leaves to this slice has an answer
      in it or in `windows-screens.md`, with the owner's date: whether a new install
      starts a library or asks first; what closing the window does in an app that only
      pairs; whether the app may hold the PC awake; where the app warns that its
      library is removed with it; playing out of sight and the system's media controls.
      Shown by `grep -n 'design slice' docs/design/windows.md` finding none left open.
- [ ] The grid and the player are drawn and described as intended, and
      `windows-screens.md` lists, under a heading of its own, each point that
      `spike-windows-grid` or `spike-windows-playback` may change, naming the spike.
      Nothing about them is marked approved beyond what a person is meant to see.
- [ ] About twelve mockups are in `docs/design/mockups/windows/`, with `map/windows`,
      each with its render and its callouts cited from the text; `shared/fluent.css`
      holds the look; `render.py` and the mockups' README know the folder and say the
      pictures are drawings made on Linux, not screens seen on Windows. Shown by
      `git status` after `render.py` reporting nothing changed.
- [ ] [interaction.md](../design/interaction.md) names three apps where it said two:
      the shared model's wording, the table of every area with a Windows column, a
      section for the Windows flows, and what pairing and libraries on a desktop need
      from the core. Shown by `grep -n -i 'both apps\|two apps' docs/design/*.md`
      leaving only sentences that are true of two.
- [ ] [strings.md](../design/strings.md) gives the third generated file: its path and
      format, what code and XAML call, the `windows` override, capitals, keys the new
      language forbids, and what line endings do to the check; its "A third platform"
      point is gone from Open, and [windows.md](../design/windows.md#strings) agrees.
- [ ] The row "The Windows app's screens…" is gone from the open questions of
      [README.md](../design/README.md), its table of files lists `windows-screens.md`,
      and the paragraph saying the Windows app has no screens is brought up to date.
- [ ] Decision records hold what the owner chose, numbered after merging `main`.
- [ ] The owner has approved the text and the mockups, with the date in State.
- [ ] The diff from the commit before `Plan slice design-windows` touches only `docs/`.
      Shown by `git diff --stat`.
- [ ] Every job that runs for the pull request has passed on its head commit.

## Out of scope

- Any Windows code, the generator's third output, and every spike: the slices the
  roadmap names, cut when the spikes and this design are in.
- What M4's parity adds on Windows (selection, the tag manager, collections' management,
  slideshows, library settings, add by address): M4's design slices.
- What `spike-windows-package` and `server-on-windows` decide (firewall profiles, the
  pipe, how a build reaches a test machine): [windows.md](../design/windows.md#open).
- The app's icon (issue #46) and the Store listing's words and pictures.
- Whether a library should outlive its app (issue #322): this slice only places the
  warning.
- GNOME's own pairing and libraries screens (M3's GNOME design slices). What this
  slice writes into the shared model for a desktop that pairs, they start from.

## Plan

1. **Research**, by three subagents on the medium model, at primary sources: WinUI 3's
   controls and the Windows design guidance; the platform's behaviours (tray, start at
   sign-in, activation by link, notifications, taskbar, media controls, power, pickers,
   drop and paste, package data); string resources in C#. Their findings, checked where
   the design leans on them, become "Findings this rests on" in `windows-screens.md`.
2. **The mockups' look**: `mockups/shared/fluent.css` (window, title bar, navigation
   pane, command surfaces, flyouts, dialogs, info bars, the settings rows), the
   `windows` folder in `render.py`, the README's rows and a note on fonts and icons.
3. **Five rounds with the owner**, each: the area's design questions by the question
   tool with the area's mockups rendered and sent, then the area written into
   `windows-screens.md` and its mockups finished.
   1. The frame: a new install and getting in, pairing, the paired libraries, the
      window and its navigation. Mockups: `map/windows`, `first-run`, `pairing`,
      `library`.
   2. A grid and search. Mockups: `library` (with the grid's open points), `search`.
   3. The viewer, the player and the details. Mockups: `viewer`, `viewer-video`.
   4. An item's state, the Trash, adding. Mockups: `trash`, `adding`.
   5. Sharing, settings, the tray and the background, the strings file. Mockups:
      `share`, `settings`, `tray`.
4. **interaction.md**: three apps in the shared model; the Windows column; "Windows:
   the basic flows"; libraries and pairing on a desktop under what each screen needs
   from the core.
5. **strings.md, windows.md, README.md, ROADMAP.md**: the third file's format; the
   points this slice answers in `windows.md`, each replaced by its answer; the open
   questions; the roadmap's line for what follows, if the design changes how the app's
   slices are cut.
6. **Decision records** for the owner's choices, numbered against `main` after merging
   it in.
7. **Approval**: the owner reads the sections and the rendered mockups, on the private
   page the mockups' README describes.
8. **`finish-slice`**: the review on the extra-large model, its findings fixed, the
   slice closed.

## Decisions made here

The owner chose on 2026-12-23, by the question tool:

- **The document** is by reference: `windows-screens.md` is complete for what a person
  sees on Windows and cites `gnome-screens.md` for behaviour that is the same, stating
  only what differs. Over a standalone file that repeats every rule. (Recommended.)
- **Mockups of the key screens only**, about twelve; states and menus are in words,
  citing GNOME's picture of the same case where there is one. Over a picture of every
  screen, which was recommended, and over pictures of only what GNOME has none for.
- **Theme:** the library light, the viewer dark, as GNOME's mockups, with one picture
  of the library in the dark theme. Over dark throughout and over both for every
  screen. (Recommended.)
- **Review by area, in five rounds.** Over a round per mockup and over two halves.
  (Recommended.)
- **The mockups' form** is decision 0023's, unchanged: HTML rendered to PNG, with a
  stylesheet for the WinUI look. Segoe's font and icons cannot be committed or rendered
  on Linux, so drawings stand in for them.

Round 1 (the frame), the owner on 2026-12-23, by the question tool and in conversation:

- **A new install asks first:** a welcome page with Start a library on this PC and
  Connect to a library; nothing runs until one is chosen. A pairing link opened on a
  new install goes straight to pairing. Over starting a library as GNOME does.
  (Recommended.)
- **Pairing on a PC is by link only**, opened or pasted. `windows.md`'s "by typed code"
  is corrected: a code is 32 hex characters and every address
  ([auth.md](../design/auth.md#pairing)). Over a webcam scan and over a new, shorter
  code. (Recommended.)
- **The library shown, and the list of libraries, are at the head of the navigation
  pane.** The owner asked to see the title bar's button drawn, compared the two, and
  chose the pane. (Recommended.)
- **An app with no library on this PC quits when its window is closed**, with no tray
  icon and no start at sign-in; it asks first while files are being added.
  (Recommended.)
- **Add files is in the title bar**, at its end, not in the row above the grid (the
  owner's own point, on seeing the first drawing). Sort and view stays in that row.

Round 2 (a grid and search), the owner on 2026-12-23, by the question tool:

- **The search box is the app's own**, behaving as GNOME's: Tab completes, Enter
  completes and searches, a mistake is underlined in the text. Over WinUI's stock
  `AutoSuggestBox`, which completes on Enter only and cannot mark a span.
  (Recommended.)
- **The smallest window is 640 × 480 px.** The navigation pane narrows to icons under
  1008 px and never hides; there is no narrow layout. Over 480 × 360, which was
  recommended, and over GNOME's 360.
- **Keys are GNOME's, plus Windows' own:** Ctrl+E also searches, Ctrl+Z undoes the last
  move to the Trash or mark, F6 moves between panes, Shift+F10 opens a menu; the
  details are Alt+Enter and Ctrl+I, since Windows gives F10 to menus and has no F9
  convention. Over Windows' conventions first. (Recommended.)

Round 3 (the viewer, the player, the details), the owner on 2026-12-23, by the question
tool, the recommended option of each:

- **The player's control bar is the app's own**, as GNOME's, over Windows' stock
  transport controls extended (they have no working full screen button).
- **What plays shows in Windows' media controls, with play and pause only**; it keeps
  playing while the window is minimised or behind another and stops when the viewer
  moves on or the window is closed. Over previous and next there too, and over staying
  out of them.
- **The viewer's buttons are in the title bar**: Mark as triaged, Move to Trash,
  Details and the item's menu. Over a command bar with labels under it.

Round 4 (an item's state, the Trash, adding), the owner on 2026-12-23, by the question
tool, the recommended option of each:

- **Short messages are the app's own, at the window's foot**, five seconds, one at a
  time, with Undo or Show; Ctrl+Z undoes while one shows. Over an `InfoBar` across the
  top and over no message.
- **Adding uses Windows' surfaces too:** progress on the taskbar button, and a Windows
  notification for a batch that finishes out of sight. Over the notification alone and
  over neither.

Round 5 (sharing, settings, the tray, the strings file), the owner on 2026-12-24, by
the question tool, the recommended option of each:

- **Keep this PC awake while sharing is a switch, off in a new install.** On, Hoard
  holds off idle sleep only while sharing is on and the PC is plugged in. Over never
  asking Windows to stay awake and over always doing so while sharing.
- **The notification area's menu is Open Hoard, one line of status, and Quit Hoard.**
  Over "Exit", Windows' older word, and over a sharing toggle in the menu.
- **The catalog's third generated file is one C# class**, `Strings.g.cs`, with the text
  compiled in: a member per key, a method for a string with arguments or a plural.
  Over `.resw` resources, and over `.resw` with generated accessors. Whether XAML's
  `x:Bind` reads a static property directly is not confirmed; the first Windows slice
  checks it.

## State

Approved by the owner, 2026-12-23.

Planned on 2026-12-23. The owner answered the four questions above, then approved the
plan by the question tool.

Read for the track: `AGENTS.md`; the roadmap's M3; `docs/design/README.md`,
`windows.md`, `interaction.md`, `gnome-screens.md` (whole), `strings.md`, the mockups'
README, `render.py`, `mock.css` and `gnome/trash.html`; decisions 0084 and 0023; the
approved plan of `design-gnome-trash-inbox`, for the form of a design slice.

The session runs on the extra-large model, as a design slice's does. No `area:` label
for Windows exists on GitHub; issues this slice files will need one.

## Next step

Written on 2026-12-24: twelve mockups (`mockups/windows/` and `map/windows`),
`windows-screens.md`, the Windows parts of `interaction.md`, `strings.md`, `windows.md`
and the two READMEs, and decisions 0093 to 0096 (numbered against `main` at 0092; pull
request #324 is open and may take 0093 first, so check again before marking this one
ready). Next: the owner's approval of the text and the mockups, with the one point not
yet asked (whether Start when you sign in is off in a new install, as on GNOME, which
is what is written); then `finish-slice`.
