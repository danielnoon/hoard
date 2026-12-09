# 0031: GNOME has four tile sizes, gathers files in Add With Options, and makes collections in M2

- Date: 2026-12-08
- Status: Accepted

## Context

The interaction model ([interaction.md](../design/interaction.md)) was approved on
2026-12-08. Designing the GNOME app's screens from it the same day
([gnome-screens.md](../design/gnome-screens.md)) ran into three things it said that the
detail could not keep. The owner agreed to each change as it came up, and to one record
for the three.

- **Tile size** had three steps in both apps. On the owner's 3440 px monitor a
  maximised window shows sixteen medium tiles across, and the owner wanted the grid to
  fill the window and a size larger than large to exist.
- **Add With Options** was the file chooser, then a dialog for tags and collections.
  The system's file chooser opens for files or for folders, never both
  (xdg-desktop-portal's `directory` option, read 2026-12-08). Keeping the chooser first
  would have meant two menu items, one for files and one for a folder, and a batch
  could not mix them.
- **Making a collection** was M3's. Nothing in M2 could make one, so the sidebar's
  Collections section and the collection screens of both M2 apps would have had nothing
  to show until M3.

## Decision

The owner chose, on 2026-12-08:

- The number of tile sizes is each app's own. GNOME has four: small, medium, large and
  extra large. Android's are `design-android`'s.
- Add With Options opens its dialog first. The dialog gathers files and folders itself,
  through the system's choosers, a drop or a paste, and then takes the options.
- New Collection is in GNOME's M2: a dialog for the name, from the add menu and from a
  plus on the sidebar's Collections heading. Renaming, moving, ordering, deleting,
  drag and drop and smart collections stay in M3.

## Consequences

- `vm-shell` gains a command that makes a regular collection, and the roadmap's M2 line
  for GNOME gains making one. The `collections` slice already provides the server's
  side.
- The upload list takes files and folders in any mix, and the add menu has Add Folder
  beside Add Files.
- Extra large tiles are drawn from the 512 px thumbnail, which the grid spike measured
  as costing frames in a very fast scroll and 1.9 GB of memory
  ([gnome.md](../design/gnome.md#grid-measured-on-the-owners-desktop)). M2's
  measurements (issue #18) say whether that holds on the real grid.
- M3's collections design starts from a sidebar and an add menu that already make
  collections.
- Settled in the same slice without changing what the interaction model said, and
  recorded in the design files, not here: narrow windows; that an upload is not resumed
  after the app was quit and the app warns first; the sharing dialog's detail; the
  app's own Run in Background switch; and the labels "Share With Other Devices", "Add
  With Options" and "Add From an Address", capitalised as GNOME's guidelines have
  them where earlier records wrote a small "with" and "from".
