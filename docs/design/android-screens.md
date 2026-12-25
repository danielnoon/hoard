# Android app: screens

Every screen of the basic Android app that M2 builds (pair, browse, search, view), at
the level a slice builds from: the component of each part, the layout from a phone held
upright to a wide window, touch, back and keys, every state, the icons and the starting
copy.

- What the screens are for, and how a person moves between them, is in
  [interaction.md](interaction.md#android-the-m2-flows). This file does not repeat it;
  it settles what that file leaves to the app.
- The build, the HTTP client, permissions and what was observed on a phone are in
  [android.md](android.md).
- Mockups are in [`mockups/android/`](mockups/README.md). A reference such as
  [library](mockups/android/library.png) (4) means callout 4 on that picture. A mockup
  shows the layout, the copy and what each icon stands for. Its pixels are not a
  specification: the components named here are.
- M4's areas (adding, selecting, editing, the Trash, administration) are not here.
  The screens leave room for them as [interaction.md](interaction.md#every-area-of-v1)
  lays them out.

## Reading this file

- **Components** are Compose Material 3 1.5 with Compose 1.13 (the BOM of December
  2026), unless another library is named. A part with no stock component is called
  **custom**, with what it is made of. A component that is still experimental in that
  release is marked so, and [Left to the slices that build it](#left-to-the-slices-that-build-it)
  says what happens if it cannot be used.
- **Sizes** are in dp. **Width** always means the width of the app's window, which on a
  phone is the screen and on a tablet, a folded-out phone or a desktop may be any part
  of it.
- **Copy** is starting copy. Each string enters the strings catalog with the slice that
  builds its screen and may be polished there ([strings.md](strings.md)). It follows
  Material's writing guidance: sentence case everywhere, headings and buttons
  included; no full stop at the end of a label or of a body that is one sentence; no
  ellipsis on a button or a menu item. Where the GNOME app says the same thing it uses
  the same words with GNOME's capitals and, on a label that opens a dialog, GNOME's
  ellipsis ("Open in Another App…", "Open in another app").
- The copy says "device", never "phone", since the app also runs on tablets and in
  desktop windows (owner, 2026-12-09). This file's own prose says phone where it means
  one.
- **Icons** are named as Material Symbols. [Icons](#icons) lists them.
- Every button that shows only an icon has a content description, given with it as
  "says". It is also its tooltip where a pointer can hover.

## The window

The app is one activity, drawn edge to edge, with Navigation 3 holding the screens and
the back stack (owner, 2026-12-09; [dependencies.md](dependencies.md#android)).

### What changes with width

Two widths change the layout, 600 dp and 840 dp, which are Material's medium and
expanded window size classes. One height does, 480 dp. Nothing else is keyed to the
device: a phone on its side is a window 600 dp or wider like any other.

| Part | Under 600 dp wide | From 600 dp | From 840 dp |
|---|---|---|---|
| The four places | Navigation bar at the bottom | Navigation rail at the start, 80 dp | The same |
| The search bar | Fills the width inside 16 dp margins | 720 dp at most, centred | The same |
| Search while typing | The whole screen | A panel under the bar, when the window is also 480 dp high or more; otherwise the whole screen | The same |
| View options, the account list | A sheet from the bottom | A card under the button that opened it | The same |
| The grid | Fills the width | Fills the width beside the rail | The same |
| Details in the viewer | A sheet from the bottom | A sheet, 640 dp wide at most | A pane at the end, 360 dp |
| Pairing, Settings, About | Fill the width | A column in the middle: 480 dp for pairing, 600 dp for Settings and About | The same |

- The navigation is a `NavigationSuiteScaffold` with its layout type set by the app:
  `NavigationBar` (80 dp high) under 600 dp, `NavigationRail` (80 dp wide) from 600 dp.
  The scaffold's own choice keeps a bar in a short window, which on a phone held on its
  side would take 64 dp of the 412 dp it has, and its rail is the 96 dp one (owner,
  2026-12-09; [library](mockups/android/library.png) (8)).
- The rail and the bar hold the same four items in the same order. Nothing is added to
  the rail in M2.
- The window can be any size Android allows, down to 220 dp either way in split
  screen. Under 360 dp wide nothing is redesigned: the grid drops columns and long
  labels end in an ellipsis.
- Turning the phone, folding and resizing keep everything: the place, the scroll
  position, an open sheet or card (which becomes the other where the width crosses
  600 dp), the text being typed, the viewer's item and its zoom.

### Colours

- The app takes the system's dynamic colours (`dynamicLightColorScheme`,
  `dynamicDarkColorScheme`) and follows the system's light and dark setting (owner,
  2026-12-09). There is no theme setting. The mockups are drawn in Material's baseline
  purple, which a phone will rarely show.
- **The viewer is always dark**, as on the desktop: the dark dynamic scheme, with black
  behind the media. The scanner is dark too.

### Back

Back is Android's: the gesture, or the arrow at the start of a top bar. Predictive back
is on, so a back gesture shows what it returns to before it is let go.

Moving between pages is Android's own transition between activities, as AOSP draws it
(owner, 2026-12-11; the values are AOSP's):

- **A page opened** comes in from the end on top, 96 dp away, fading in over its first
  83 ms; the page under it moves 96 dp towards the start and stays opaque. Both move for
  450 ms on Android's emphasized curve (`fast_out_extra_slow_in`).
- **Back** without a gesture (the top bar's arrow, a key) runs it the other way: the page
  closed stays on top, moves 96 dp towards the end and fades out quickly, and the one
  under it comes back from the start.
- **The back gesture** is Window Manager Shell's cross-activity animation. While the
  finger is down, the page closing shrinks towards 90 % with the screen's corner radius
  (about its centre for a gesture from the right edge, against the right edge for one from
  the left), and the page returned to, starting 96 dp to the left, shrinks with it under
  a black scrim (20 % in a light theme, 80 % in a dark one); both follow the finger up and
  down, never closer than 8 dp to the window's edge. Let go, the page returned to grows
  back into the window in 450 ms on the emphasized curve, while the page closed moves
  96 dp further right and fades out in the first fifth of that, and the scrim fades.
  Cancelled, both go back. Not drawn: the bounce after a fast fling, and the status bar's
  colour following the page.

Going into a collection or tag and back out is the same move and the same gesture,
drawn in the place's area only: the navigation bar or rail stays still (owner,
2026-12-11).

Opened and back mirror in right-to-left languages; the gesture, like Android's, does not.

| From | Back goes to |
|---|---|
| A sheet, a card, a menu, a dialog, search while typing | Closes it |
| Inside a collection or tag | Up one level |
| Search results | Where the search was started |
| The viewer | The grid, at the item last shown. With the details sheet open, the first back closes the sheet |
| The top of Inbox, Collections or Tags | All |
| All | Out of the app |
| Settings, About, Pair with another library | Where the account list was opened |

### Keyboard and mouse

A wide window often has them. M2 gives them what follows, and what
[the viewer's own table](#the-viewer-with-a-mouse) adds.

- Tab and the arrow keys move focus through every control, in reading order, with
  Compose's focus ring. Enter or Space activates.
- Escape does what back does.
- A mouse wheel scrolls; a click is a tap; a right click and a long press do nothing
  in M2.

## Pairing

Pictures: [pairing](mockups/android/pairing.png),
[pairing-permissions](mockups/android/pairing-permissions.png),
[pairing-errors](mockups/android/pairing-errors.png).

Pairing is the whole app until it has succeeded once, and the same screens serve Pair
with another library later. Each screen is a `Scaffold`; from 600 dp wide its content
is a column 480 dp wide in the middle ([pairing](mockups/android/pairing.png) (10)).

### The first screen

([pairing](mockups/android/pairing.png) (1, 2))

Bottom-aligned, so both buttons are under the thumb:

| Part | Component | Copy |
|---|---|---|
| Name | Text, display size | Hoard |
| Body | Text | Pair this device with a library to browse it. Scan the code shown by a device that is already paired, or by an invite. |
| Scan | `Button`, filled, full width, 56 dp, with `qr_code_scanner` | Scan a code |
| Link | `TextButton` | Paste a link instead |

Opened from the account list it also has a top bar with a close button (`close`, says
"Close") ([account](mockups/android/account.png) (5)).

On a device with no camera Scan a code is absent, the body's second sentence reads
"Paste the link that came with an invite, or Copy link on a paired device", and the
link is the filled button, "Pair with a link".

### Scanning

([pairing](mockups/android/pairing.png) (3, 4))

- Tapping Scan a code asks Android for the camera, the first time, and opens the
  scanner: the camera's picture over the whole screen (CameraX's `CameraXViewfinder`),
  dark, with a square frame 250 dp wide drawn over its middle and "Point the camera at
  the pairing code" beneath. Tap to focus and pinch to zoom are the viewfinder's own.
  It fills the window at every width; it is the one pairing screen that does not keep
  to the column.
- Top bar over the picture: `close` (says "Close") at the start, back to where the
  scanner was opened; `flashlight_on` / `flashlight_off` (says "Torch") at the end,
  when the phone has a torch.
- Any QR code in view is read (zxing-cpp). One that is a pairing link is acted on at
  once, with a short vibration. Any other code shows "This isn’t a Hoard pairing code"
  under the frame for three seconds and scanning goes on.
- **While the code is checked** the picture dims under a progress ring and "Checking
  the code…" (4). The library is asked what the code is for; nothing is used up.
- **The camera refused** ([pairing-permissions](mockups/android/pairing-permissions.png)
  (4)): the scanner shows a page in place of the picture: `photo_camera`, "Hoard can’t
  use the camera", "Allow the camera to scan a code, or pair with a link", a filled
  button "Allow camera" and a text button "Paste a link instead". Allow camera asks
  again; once Android no longer shows its prompt (after two refusals) it reads "Open
  settings" and opens Hoard's page in Android's settings. Returning with the camera
  allowed starts the scanner.
- **The camera can't be opened** (no camera matches, or CameraX fails to open it): a
  page in place of the picture, laid out as the refused one: `no_photography`, "The
  camera can’t be opened", "Another app may be using it. Try again, or pair with a
  link", a filled button "Try again", which opens the camera again, and a text button
  "Paste a link instead" (owner, 2026-12-18, issue #177).
- **Legible over any picture:** a black gradient, 60% black through the status bar and the whole top bar, clear 32 dp below it, lies
  under the top bar, and a soft dark band behind the hint and the note, so Close, Torch
  and the hint can be read over a bright picture such as a code on a white page (owner,
  2026-12-18, issue #174).
- **A code is acted on once:** the code last acted on is not acted on again until it has
  been out of view for a second (owner, 2026-12-22: one frame may only be blurred), so
  returning to the scanner with a used or expired
  code still in view does not bring its page straight back; a different code is acted
  on at once (owner, 2026-12-18, issue #175). A rotation does not act on it again, nor
  vibrate again. The vibration follows the system's touch feedback: with it off there
  is none.
- **A short window** (under about 330 dp high, as in split screen): the frame shrinks
  to fit between the top bar and the hint, never below 96 dp, and the hint stays
  inside the window, above the navigation bar.

### Pair with a link

([pairing](mockups/android/pairing.png) (5))

A screen with a top bar (back, "Pair with a link") and one `OutlinedTextField`:

| Part | Copy |
|---|---|
| Label | Pairing link |
| Supporting text | The link that came with the invite, or Copy link on a paired device |
| Trailing button, `content_paste` | Paste |
| Button under the field, filled, at the end | Continue |
| Error, in place of the supporting text | This isn’t a Hoard pairing link |

- The field has focus and the keyboard is up. Paste puts the clipboard's text in the
  field; Android shows its own notice that the clipboard was read. The app does not
  read the clipboard before Paste is tapped.
- Continue is available once the text is a pairing link. Any other text shows the
  error after Paste, or when the keyboard's Done key is used, and the error clears on
  the next edit.
- While the code is checked Continue shows a progress ring in place of its label and
  the field is read-only.
- **A pairing link opened from another app** (`hoard://pair?…`,
  [decision 0036](../decisions/0036-pairing-links-use-the-apps-own-scheme.md)) skips this
  screen and goes straight to checking the code, whether the app was running or not.
  The check shows as a progress ring and "Checking the code…" over the first pairing
  screen when no library is paired, and over the library otherwise. While a library
  is shown, the confirmation is pushed over it and back returns.

### The confirmation

([pairing](mockups/android/pairing.png) (6 to 9))

Top bar: back, "Pair with this library?". Then:

| Part | Component | Holds |
|---|---|---|
| What the code says | A tonal card of two `ListItem`s | `dns`, the library's name, and the address that answered as "100.101.12.7, port 4673". `person`, the user's name, and under it "This device becomes one of Daniel’s devices" for a code from a device, or "You’ll join as a new user, an editor" for an invite ("a viewer", "an admin"; with a role the app does not know, "You’ll join as a new user") |
| Already paired ([pairing-errors](mockups/android/pairing-errors.png) (6)) | `info` and text, only when this phone is already paired with that library | This device is already paired with Home library as Daniel. Pairing again replaces that. |
| The device's name | `OutlinedTextField`, label "Name of this device", filled in with the phone's model (`Build.MODEL`) | Supporting text: How this device is listed among the library’s devices |
| Pair | `Button`, filled, full width, at the bottom | Pair |

- Pair is unavailable while the name is empty. While it works the button shows a
  progress ring in place of its label and the field is read-only.
- On success the app shows the library at All. Pairing from the account list switches
  to the new library.
- A device name the library refuses is said under the field ("Home library can’t use
  that name. Try another.") and the code stays unused
  ([pairing-errors](mockups/android/pairing-errors.png) (5)).
- A code of a kind this app does not know is treated as a library newer than the app:
  "Update Hoard to pair".

### The local network

([pairing-permissions](mockups/android/pairing-permissions.png) (1 to 3); issue #14)

Android 17 lets an app reach an address on the local network only with the user's
permission, and a refusal looks like a timeout ([android.md](android.md#network)).

- **When it is asked.** The app knows the addresses before it sends anything: they
  are in the code, usually a Tailscale one and a local one. The addresses that need no
  permission are asked first, for 3 seconds
  ([auth.md](auth.md#choosing-an-address)). When none of them answers, the code holds
  a local address and the app does not hold `ACCESS_LOCAL_NETWORK`, it asks Android
  for it then, and tries the local address once it is granted; a code that holds only
  local addresses is asked about before the first request. Android's prompt appears
  over the scanner, over Pair with a link, or over whatever a link from another app
  was opened on, while the code is checked (owner, 2026-12-09 and 2026-12-22). There
  is no screen of Hoard's own before it. Granted, the check carries on by itself.
  Someone who reaches their library over Tailscale is never asked.
- **Refused:** a page in place of the confirmation: `cloud_off`, "Hoard can’t reach
  your network", "Home library is on the local network, and Android lets Hoard reach it
  only with your permission" (with the address in place of the name when the name is
  not known yet), a filled button "Allow" and a text button "Scan another code". Allow
  shows Android's prompt again. Once Android no longer shows it (after a second
  refusal, by the rule for every runtime permission), the button reads "Open settings"
  and opens Hoard's page in Android's settings; returning with the permission granted
  carries on with the same code.
- **Later, not only in pairing.** Whenever a library answers at none of its addresses
  and a local one was not tried because the app does not hold the permission, the page
  above is shown in place of "Can’t reach Home library" or "No answer from the
  library", with its second button reading "Try again" outside pairing. It is shown in
  every place, one with a grid on screen included. There the second button reads "Not
  now" instead: it puts the grid back where it was, with a banner above it, "Hoard can’t
  reach your network" and a text button that does what the page's Allow does (and reads
  "Open settings" when that does). One Not now counts for every place that has shown
  something, until the library is reached again or the app starts anew; a place that has
  shown nothing keeps the page with Try again. The banner has the colour and position of
  [the plain one](#a-grids-states) and does not slide away as the grid scrolls, since it
  waits for the person. A place opened over the viewer shows the banner and never the
  page (owner, 2026-12-24;
  [decision 0098](../decisions/0098-the-local-networks-page-covers-every-place.md)).
  Android's prompt comes from Allow, not by itself. This is where someone who paired
  over Tailscale is first asked, at home with Tailscale off. A permission taken away
  in Android's settings is found this way too. The page is shown only while the phone
  is on Wi-Fi or Ethernet: on mobile data no local address can be the library's, and
  the page is Can’t reach. On someone else's Wi-Fi it is shown though allowing will
  not help there, which is accepted (owner, 2026-12-22, with
  [decision 0080](../decisions/0080-a-pairing-code-carries-every-address.md), over
  showing it whenever a local address was skipped and over a second button on Can’t
  reach).
- What counts as a local address is the rule `android-local-network` writes
  ([android.md](android.md#network)); this file needs only its answer.

### When pairing does not work

([pairing-errors](mockups/android/pairing-errors.png)) Each is a page in place of the
confirmation, with a back arrow that returns to where pairing was started: an icon,
a title, a body and buttons. Nothing was paired in any of them.

| What happened | Icon | Title | Body | Buttons |
|---|---|---|---|---|
| The code was used (1) | `warning` | This code can’t be used | It was used already. A code works once. | Scan another code |
| The code has expired | `warning` | This code can’t be used | It has expired. A code works for a short time. | Scan another code |
| A link that is not Hoard's, from another app | `warning` | This code can’t be used | This isn’t a Hoard pairing code | Scan another code |
| No answer (2) | `cloud_off` | No answer from the library | Nothing answered at 100.101.12.7 or 192.168.1.20, port 4673. Check that the library is running and shared, and that this device is on its network or has Tailscale on. | Try again; Scan another code |
| A code from a library older than the app, which has one address (`at`) | `update` | The library needs updating | It runs an older version of Hoard than this app works with | Scan another code |
| The library is newer than the app (3) | `update` | Update Hoard to pair | Home library is newer than this app | Scan another code |
| The library is older than the app | `update` | Home library needs updating | It runs an older version of Hoard than this app works with | Scan another code |
| An invite whose name was taken since (4) | `person` | Mika is already taken | Someone in Home library already has that name. Ask whoever invited you for a new invite. | Scan another code |
| This device couldn’t keep the pairing (owner, 2026-12-18: the code is spent) | `warning` | Couldn’t pair | This device couldn’t save the pairing | Scan another code |
| Anything else | `warning` | Couldn’t pair | The reason in a sentence | Try again; Scan another code |

- The first button is filled; a second is a text button. A page with one button that
  is not a way forward has it as a text button.
- "Scan another code" opens the scanner. Reached from Pair with a link it reads "Try
  another link" and returns to that screen with the field as it was. On a page of a
  link from another app it opens the scanner over what the link was opened on; on a
  device with no camera it reads "Try another link" there and opens Pair with a link
  (owner, 2026-12-10).
- No answer does not use the code up, so Try again can succeed. Its body names every
  address that was tried, because that is the one thing the person can check: the
  hosts joined by "or", and the port once when they share it ("at 100.101.12.7, port
  4673, or hoard.example, port 443" when they do not).
- "The reason in a sentence" is, for the core's `Unreadable` and `Failed`, one sentence:
  "The library answered in a way Hoard didn’t understand", with the core's detail
  written to the log (owner, 2026-12-10). `Storage` has its own row above.
- A scanned code or a pasted text that is not a pairing link never reaches these
  pages: the scanner and the field say so in place. An address where something other
  than Hoard answers is "Couldn’t pair", with its [reason](#reasons-in-words).

## The library

Pictures: [library](mockups/android/library.png),
[collections](mockups/android/collections.png),
[tile-sizes](mockups/android/tile-sizes.png),
[view-options](mockups/android/view-options.png),
[grid-states](mockups/android/grid-states.png).

### The top level

([library](mockups/android/library.png))

- **The search bar** (1 to 3) is a Material `SearchBar` with its state holder,
  `SearchBarDefaults.InputField` inside. Placeholder "Search". Leading icon `search`.
  Trailing: on All and the Inbox the view options button (`sort`, says "View
  options"), then the avatar (says "Account and libraries"). Material allows an avatar
  and one other trailing button, and this is that one.
- **The avatar** is a 32 dp circle in the primary container colour holding the first
  letter of the user's name in the library being shown. It opens
  [the account list](#the-account-list).
- **The navigation** (4, 5): All (`photo_library`), Inbox (`inbox`), Collections
  (`folder`), Tags (`sell`), each with its label always shown. The Inbox carries a
  `Badge` with its count while it holds anything, "999+" above 999.
- Each of the four keeps its own back stack and scroll position. Tapping the one
  already shown goes to its top level, and at the top level scrolls to the top.
- **Scrolling** (6): the search bar slides up out of view as the grid is scrolled down
  and comes back as soon as it is scrolled up, wherever the grid is (owner,
  2026-12-09). The navigation bar or rail stays. The grid draws under the status bar
  and the gesture bar, with its first and last rows inset so nothing is hidden at
  either end.

### Collections and Tags

([collections](mockups/android/collections.png))

- **The top level** of each is a grid of folder tiles with no items (1, 3) and no view
  options: folder tiles have one order, by name.
- **A folder tile** is the same square as an item tile ([Tiles](#tiles)), in the same
  columns for the tile size, with the same 3 dp gaps and no side margins, at the top
  levels as inside a place; the tile size option changes it as it changes items
  ([decision 0059](../decisions/0059-android-folder-tiles-are-the-item-tiles-square.md),
  as on GNOME). It holds, on the tinted well, the icon (`folder`, `filter_alt` for a
  smart collection, `sell` for a tag), the name on one line, ending in an ellipsis when
  it does not fit, and "86 items" beneath, counting what is in it and beneath it. The
  tile has the item tiles' 4 dp corners. On a tile 100 dp or wider the icon is 32 dp, the
  name `bodyLarge`, the count `bodySmall` and the padding 8 dp; on a narrower one (Small
  at five columns) the icon is 24 dp, the name `labelLarge`, the count `labelSmall` and the
  padding 4 dp, so nothing is clipped. The mockup draws folder tiles at an older, larger
  size.
- **Inside a place** (4 to 6) a `TopAppBar` replaces the search bar: back (says
  "Back"), the place's name with its parent's name beneath (nothing beneath at the
  first level), then `search` (says "Search in Anatomy") and `sort` (says "View
  options"). It slides away on scrolling down as the search bar does. Folder tiles
  come first, then the items directly there, starting on a new row, in one scroll.
- A smart collection has no folder tiles. A tag's children are its narrower tags.

### Tiles

- A tile is a square holding the thumbnail whole
  ([interaction.md](interaction.md#grids)), on a faintly tinted well with 4 dp corners.
  The gap between tiles is 3 dp and the grid has no side margins.
- **Four sizes**, each the most a tile's side may measure: small 90 dp, medium 120,
  large 180, extra large 240 (owner, 2026-12-09;
  [tile-sizes](mockups/android/tile-sizes.png)). A new install starts at medium. There
  is no pinch to change size.
- **Columns:** as few as keep a tile at or under its size. With `W` the grid's width
  and `S` the size, columns = ⌈(W + 3) / (S + 3)⌉, and the tiles share the width
  evenly. This is a custom `GridCells` of a few lines; `GridCells.Adaptive` does the
  opposite (a least size, not a greatest).

| Grid width | Small | Medium | Large | Extra large |
|---|---|---|---|---|
| 360 dp | 4 | 3 | 2 | 2 |
| 412 dp, a phone upright | 5 | 4 | 3 | 2 |
| 812 dp, that phone on its side, beside the rail | 9 | 7 | 5 | 4 |
| 920 dp, a 1000 dp window | 10 | 8 | 6 | 4 |

- **The grid** is a `LazyVerticalGrid` over the core's grid: its length is the item
  count, and a tile asks for its item by position.
- **Thumbnails** are loaded by Coil through the app's OkHttp client, at the size the
  server offers nearest above the tile's size in pixels.
- **Badge**, bottom start, for what is not a still image: `play_arrow` and the length
  for a video; `music_note` and the length for a sound; `content_copy` and the count
  for several pages; `gif` for an animated image.
- **A tile whose thumbnail is loading** is the empty well. Every item a grid shows has
  its thumbnail made, or has none ([server.md](server.md#media)), so a thumbnail the
  library does not have (a 404) is never asked for again: the tile shows its kind's
  icon in the well (`image`, `videocam` or `music_note`; `broken_image` for an item of
  no media kind), or `broken_image` when the thumbnail could not be loaded (any other
  failure).
- A tap opens the item in the viewer; the thumbnail grows into place
  ([The viewer](#the-viewer)). A long press does nothing in M2.
- For a screen reader a tile says its title or file name, then its kind and length
  when it is not a still image.

### The scroll handle

([library](mockups/android/library.png) (7)) Custom: Compose has no fast scroller.

- A handle 4 dp wide at the end edge, as long as the part of the grid in view, at
  least 48 dp, appears while the grid scrolls and fades a second and a half after it
  stops. It is not shown for a grid that fits on screen.
- Dragging it moves through the whole grid at once; tiles arrive as empty wells and
  fill. Its touch target is 48 dp wide.
- While it is dragged, a label beside it says where it is: the month and year for an
  order by a date ("March 2026"), the first letter for an order by title, and nothing
  for the other orders (owner, 2026-12-09). It is made from the value the item at the
  top of the view is sorted by, which the core gives with each loaded position, so it
  changes as the positions under the handle load and keeps its last text until then.

### Reloading and new items

- **Pull down at the top** reloads the place (`PullToRefreshBox`). When that fails the
  grid stays as it was and a `Snackbar` says "Couldn’t refresh" and the reason
  ([grid-states](mockups/android/grid-states.png) (9)).
- **New items** ([collections](mockups/android/collections.png) (7)): when another
  device changes what a grid shows and the grid is scrolled down, a pill appears over
  the top of the grid, centred: a filled, fully rounded button 40 dp high with
  `arrow_upward` and "New items". A tap reloads the place and goes to its top. It
  leaves when the grid is reloaded or the place is left. When it appears is
  [interaction.md](interaction.md#a-library-that-changes)'s.

### View options

([view-options](mockups/android/view-options.png))

One composable, shown in a `ModalBottomSheet` under 600 dp wide and in a card under
the view options button from 600 dp: a `Popup` holding a surface 360 dp wide with
28 dp corners, anchored to the button's end edge, with no dimming (6; owner,
2026-12-09).
A tap outside, back or Escape closes either. Neither closes at a choice.

- **Sort by** (1): a radio list of the sorts the place offers, as the core lists
  them: the built-in fields in the data model's order (Title, Description, Artist and
  the rest, to Pages; owner, 2026-12-11), then the library's custom fields by name,
  then Random. A regular collection
  adds "Collection order" first and starts on it (4). The list scrolls inside the
  sheet or card when it is long.
- **Direction** (2): a connected button group of two `ToggleButton`s worded for the field:
  "Newest first" and "Oldest first" for a date, "A to Z" and "Z to A" for text (the
  source included, owner, 2026-12-17), "Highest first" and "Lowest first" for a rating
  or another number, "Largest first" and "Smallest first" for a size, and "Ascending" and "Descending" for any other
  kind. Collection order has none. Random has a tonal button in their place,
  `refresh` and "Shuffle again" (5).
- **Tile size** (3): a connected button group of four `ToggleButton`s: Small, Medium,
  Large, Extra large.
- The groups are built as a `Row` of `ToggleButton`s with the connected leading, middle
  and trailing shapes and `ButtonGroupDefaults.ConnectedSpaceBetween`, not as
  `ButtonGroup`, which in Material 3 1.5.0 moves the items that do not fit into an
  overflow menu. Every label fits on one line in the card and the sheet.
- In a window too short for the card, the card moves up and the sort list keeps about
  three rows and scrolls.
- Choosing a sort or a direction reloads the grid from its top, behind the sheet.
  Choosing a tile size changes the grid at once and keeps the tile at the top of the
  view in view.
- The sort belongs to the place and is the core's to remember
  ([interaction.md](interaction.md#grids)). Tile size belongs to
  the app on this phone, for every place and library.

### A grid's states

([grid-states](mockups/android/grid-states.png)) A page is a custom composable in place
of the grid, centred: an icon 48 dp, a title in the headline style, a body, and up to
two buttons, the first filled and the second a text button. The search bar or top bar
and the navigation stay.

| State | Icon | Title | Body | Button |
|---|---|---|---|---|
| Counting takes over a second | A progress ring | | | |
| Loading (1) | | Empty wells at the grid's full size | | |
| Empty library (5) | `image` | Nothing here yet | Add files to this library from a computer that runs Hoard | |
| Empty Inbox (6) | `inbox` | Nothing in the Inbox | New items arrive here | |
| Empty collection (7) | `folder` | Empty collection | Nothing has been put in Hands | |
| Empty smart collection | `filter_alt` | Empty collection | Nothing matches this collection’s search | |
| A tag nothing carries | `sell` | No items | Nothing is tagged sketch yet | |
| No collections | `folder` | No collections | Collections made on a computer appear here | |
| No tags | `sell` | No tags | Tags appear here once items have them | |
| Could not load (8) | `warning` | Couldn’t load this place | The reason in a sentence | Try again, when trying again can help |
| The library does not answer, nothing on screen (3) | `cloud_off` | Can’t reach Home library | Nothing answered at 100.101.12.7, port 4673 | Try again |
| The library no longer accepts this phone (4) | `devices` | This device is no longer paired | Home library stopped accepting it. It may have been removed from the library’s devices. | Pair again; Forget this library |
| The library refuses this device otherwise | `warning` | Couldn’t open Home library | The library answered in a way Hoard didn’t understand | |

- **The connection drops with a grid on screen** (2): the grid stays, and a banner sits
  at the top of the page, above the bar, until the library answers again, whatever it was
  asked (a thumbnail that arrives is enough), and on every page alike, a place opened over
  the viewer included (owner, 2026-12-22): a custom row in
  the error container colour, which reaches up under the status bar, with `cloud_off` and
  "Can’t reach Home library. Trying again…". It slides away with the bar as the grid
  scrolls down and returns with it (owner, 2026-12-16;
  [decision 0073](../decisions/0073-the-android-connection-banner-sits-above-the-bar.md)).
  It has no button; the app keeps trying by itself, every few seconds while it is on
  screen, so the banner goes soon after the library is back with nothing touched (owner,
  2026-12-22). Tiles not yet loaded stay
  empty wells. When a local address was not tried because the permission is missing,
  [the local network's page](#the-local-network), or its own banner, is shown instead.
- **Can’t reach** (3) is shown on opening the app, or a library, that does not answer.
  The app keeps trying behind it, and Try again tries at once. The avatar still leads
  to the other libraries. When a local address was not tried because the permission is
  missing, [the local network's page](#the-local-network) is shown in its place.
- **No longer paired** (4) is shown when the library refuses this phone's token,
  because the phone was removed from the library's devices (owner, 2026-12-09). Pair
  again opens the scanner; pairing with the same library replaces the old pairing.
  Forget this library asks as [Settings](#settings) does.
- **Couldn’t open** is shown when the library ends the connection with a refusal
  other than refusing this device's token. It stays until another library is shown,
  so it has no button; the avatar leads to the other libraries, and the refusal is
  written to the log (owner, 2026-12-10).

## Search

Pictures: [search](mockups/android/search.png).

### Typing

- Tapping the search bar expands it into `ExpandedFullScreenSearchBar` under 600 dp
  wide or under 480 dp high, and into `ExpandedDockedSearchBar` otherwise (owner,
  2026-12-09): a panel under the bar, as wide as the bar, over the grid (10). The field
  has focus and the keyboard is up.
- Inside a collection or tag, `search` puts the search bar in the top bar's place,
  and it expands from there in the same way. Closing search brings the top bar back.
- The field: `arrow_back` (says "Back") closes search; `close` (says "Clear") empties
  the field, and is absent while it is empty. Placeholder "Search", or "Search in
  Anatomy" when the search has a scope. The keyboard's action key is Search.
- **Scope chips** (2), under the field, when search was opened in the Inbox or inside
  a collection or tag: two `FilterChip`s, "In Anatomy" ("In Inbox"), chosen, and
  "Everywhere". Opened in All, or at the top level of Collections or Tags, there are
  none and the search is of the whole library
  ([interaction.md](interaction.md#search)).
- **Suggestions** (3) fill the rest: what completes the word at the cursor, at most
  eight `ListItem`s. A row has `sell` for a tag and no icon for a field, the
  completion with the typed part in bold, a dimmed second part (a tag's parent as "in
  anatomy"; "also called sketchbook" when another name matched), and at its end how
  many items carry the tag. A tap completes the word and adds a space.
- **Nothing typed** (4): the heading "Recent" with a text button "Clear", then the last
  ten searches made in this library on this phone, newest first, each with `history`.
  A tap runs one again in the place and scope it was made in, whatever place search was
  opened in: its results' chips are that place's, and back returns to where search was
  opened (owner, 2026-12-11). With no recent searches the area is empty.
- **A mistake** (8): the wrong span is underlined in the field in the error colour
  (the field's `outputTransformation` adds the span style), and its reason takes the
  place of the suggestions: `warning` and a short phrase in the error colour, such as
  "“2026-13” is not a date". The keyboard's Search key does nothing until it is fixed.
  An unfinished query is not marked, and Search on one does nothing either.
- **A mistake only the library finds** (an unknown field, no such tag): Search keeps
  typing open until the library answers. A mistake is then marked as above, until the
  text changes; a good answer, or a failure to answer, shows the results (owner,
  2026-12-11). A recent search the library refuses leaves typing in the place and scope it
  was made in (its chips, placeholder and place name), so the text corrected runs there.
  Choosing the other scope while a search is out runs it again in that scope; back, or
  the field's own back, drops the search out and any answer that has not been shown, at
  once. Turning the device keeps typing as it is: the search out, the mistakes and the
  suggestions.

### Results

- Submitting shows the results screen (5 to 7) without a page move: the expanded search
  collapses into the results screen's bar, with the results already under it. Back from
  the results is the page move and back gesture of [Back](#back) (owner, 2026-12-11).
  The screen holds the search bar, collapsed, holding the
  query, with `arrow_back` (says "Back") and `close` (says "Clear search"), which both
  return to where the search started; the scope chips when the search began in a
  scoped place; at the end of that row an `AssistChip` with `sort` and the order in
  force, which opens [view options](#view-options); then "38 results" ("1
  result"), and the flat grid. The chip says the direction for Date added ("Newest
  first", "Oldest first") and the field's name for any other order ("Title", "Random")
  (owner, 2026-12-11).
- The navigation bar is not shown on a phone, since the keyboard and the results need
  the room; the rail stays in a wide window.
- Tapping the query opens typing again with the query in the field; back from there
  returns to the results as they were. Changing the scope reloads the results.
- Results are a grid like any other: tile size, the scroll handle, reloading, New
  items and the states apply. A search is not added to the recent list until it is
  submitted, and the same text is listed once.
- **No matches** (9): `search`, "No results", "Nothing in Anatomy matches this search"
  and a tonal button "Search everywhere"; for a search everywhere, "Nothing in the
  library matches this search" and no button.

## The viewer

Pictures: [viewer-image](mockups/android/viewer-image.png),
[viewer-details](mockups/android/viewer-details.png),
[viewer-media](mockups/android/viewer-media.png),
[viewer-states](mockups/android/viewer-states.png).

A screen of its own over the whole window, without the navigation bar or rail. Its
parts:

- a `HorizontalPager` over the grid's positions, one item a page, loaded as it comes
  near;
- over it, the [title bar](#the-title-bar) and, for a video or a sound, the
  [controls](#video);
- the [details](#details), a sheet over the lower part under 840 dp wide and a pane at
  the end from 840 dp.

Opening a tile grows its thumbnail into the page (moved by hand from the tile, which
stays drawn under the viewer; [Left to the slices](#left-to-the-slices-that-build-it)),
and leaving shrinks the picture back into its tile, with the grid
scrolled so that tile is in view; a [state page](#the-viewers-states) fades in place
instead. The thumbnail is shown at once, enlarged, and the
file replaces it when it has loaded.

### The title bar

([viewer-image](mockups/android/viewer-image.png) (1 to 4)) A `TopAppBar` drawn over
the media on a gradient, under the status bar:

| Part | Icon, says | Does |
|---|---|---|
| Back | `arrow_back`, "Back" | Back to the grid |
| Title | | The item's title, or its file name, on one line; under it "12 of 1,204". An item opened by itself has no second line |
| Details | `info`, "Details" | Opens and closes the details |
| Menu | `more_vert`, "More" | A `DropdownMenu`: [a video's or a sound's choices](#the-menu), then "Open in another app", and under it "Open original in another app" for an item with an original |

### Touch

| Do this | With |
|---|---|
| Previous, next | Swipe right, left |
| Back to the grid | Back, or swipe the media down: it follows the finger, shrinks, and past 56 dp, the distance at which Material lets go of a sheet, or with a flick it closes; let go sooner and it returns |
| Details | Swipe up on the media, or the button |
| Hide or show the bars | Tap |
| Zoom a picture | Pinch; double tap; drag to pan |

- **The bars** (5, 6): on a picture they are shown when the viewer opens and stay until
  a tap. A tap hides the title bar and Android's status bar and gesture bar together,
  leaving only the picture; another tap, or a swipe in from an edge of the screen,
  shows them all again (owner, 2026-12-09). Whether they are hidden carries from item
  to item. A video's and a sound's are [below](#video).
- **Zoom** (7): from fitting the screen up to four times the picture's full size (one
  picture pixel on four screen pixels each way), or twice the fit for a picture so small
  that this is more. A double tap zooms to full size at
  that point, or to twice the fit when full size is smaller than that, and a second
  double tap fits it again. A very large picture is loaded in tiles as it is zoomed
  (Telephoto's `ZoomableAsyncImage` over Coil).
- **Which gesture wins:**
  - While a picture is zoomed in, a drag only pans. It does not change item, close the
    viewer or open the details, at the picture's edge either. Pinching back to the fit
    gives the other gestures back.
  - A drag that starts sideways belongs to the pager; one that starts downwards closes;
    one that starts upwards opens the details. The first 8 dp decide, and the gesture
    keeps its meaning until the finger lifts: an up or down swipe that goes on sideways
    does not change item, and a sideways one that goes on up or down does nothing else.
    However a gesture ends, the media and the sheet come to rest open or closed, never in
    between (owner, 2026-12-22).
  - With the details sheet open, a drag on the sheet moves the sheet, and a swipe down
    on the media closes the sheet, not the viewer.
  - A drag that starts on a video's seek bar seeks.
  - A swipe from the very edge of the screen is Android's back gesture, as everywhere.
    On the viewer it is drawn as swiping the media down is: the media shrinks with the
    gesture's progress; let go, it shrinks back into its tile in the grid; cancelled, it
    returns. The page gesture of [Back](#back) is not used here (owner, 2026-12-13).
- Moving to another item starts it fitted, stops what was playing and starts the new
  item if it is a video or a sound.
- An animated image plays in a loop, with no controls, and is otherwise a picture.
- An item of several pages shows its first page in M2, and its details list the rest
  ([interaction.md](interaction.md#gnome-the-m2-flows)); the paged viewer is M4's.

### Video

([viewer-media](mockups/android/viewer-media.png) (1 to 5, 14, 15)) Media3's player
draws the picture (`ContentFrame` on a texture view); the controls are the app's, made of
Material components over the player's own listener.

| Part | Component | Icon, says |
|---|---|---|
| Play or pause | A round button 56 dp, in the middle of the media | `play_arrow` "Play", `pause` "Pause"; `replay` "Play again" at the end |
| Ten seconds back, forward | Round buttons 40 dp either side of it | `replay_10` "Back 10 seconds", `forward_10` "Forward 10 seconds" |
| Time played, seek, length | Text, a `Slider`, text, in one row at the bottom above the gesture bar | Dragging seeks, and the time follows the thumb |
| Turn | `IconButton` at the end of that row | `screen_rotation`, "Turn" |

- A video starts playing, with its sound, when its item is shown.
- **A tap** on the picture shows or hides the title bar and the controls together, and
  Android's bars with them. While it plays they hide by themselves after three
  seconds; while it is paused, while a menu is open and while the seek bar is held
  they stay.
- **A double tap** on the start or end half of the picture goes back or forward ten
  seconds, with the number shown briefly on that side. A video does not zoom in M2.
- **Turning** (4, 14): the video turns with the phone, and nothing is locked either
  way. The Turn button turns the screen to the other way up (on its side from upright,
  upright from its side) without turning the phone, and holds it there until it is
  pressed again or the viewer moves to another item or closes; then the phone's own
  turning applies again (owner, 2026-12-09). It is absent on a sound, and where
  Android does not let an app turn the screen: in a window that shares the screen, and
  on a device whose smallest width is 600 dp or more.
- The screen stays on while a video plays, and not while it is paused.
- A wait for the stream of more than a second shows a progress ring over the picture,
  at the start and whenever playing stalls.
- There is no volume slider and no mute button: volume is the phone's own keys.
  There is no picture-in-picture in M2.

### Sound

([viewer-media](mockups/android/viewer-media.png) (10, 11)) The cover attachment when
the item has one, otherwise `music_note` on a tinted square 280 dp wide with 16 dp
corners; under it the title and the description, two lines at most. The same controls
without Turn, with play, back and forward above the seek row. The title bar and the
controls do not hide.

### The menu

([viewer-media](mockups/android/viewer-media.png) (6 to 9)) The title bar's menu, for a
video or a sound:

| Item | Shows | Choosing it |
|---|---|---|
| Subtitles, when the video has any | The track in use, or "Off" | Lists "Off" and each track by its language or name |
| Speed | "Normal", or the speed | Lists 0.5×, 0.75×, Normal, 1.25×, 1.5×, 2×. For this item only |
| Audio track, when the file has more than one | The track in use | Lists each by its language or name |
| Repeat | A tick when on | Turns it on or off. Off in a new install, and remembered on this phone |
| Open in another app | | [As for any item](#open-in-another-app) |

- An item with an arrow (`chevron_right`) shows its choices in the same menu, under a
  first row that goes back (`arrow_back` and the item's name). The one in force has a
  tick. Choosing closes the menu.
- With Repeat off a video or a sound stops at its end, on its last frame, and the play
  button reads "Play again".
- The Subtitles list holds the tracks the video file carries and the item's subtitle
  attachments. No item has a subtitle attachment until the desktop can attach one, in M3.

### Playing with Hoard out of sight

([viewer-media](mockups/android/viewer-media.png) (12, 13))

- A sound keeps playing with the screen off or the app in the background, as long as
  its viewer is still the open screen. **So does a video's sound** (owner,
  2026-12-09): the picture stops being drawn and the sound carries on. Both stop when
  the viewer moves to another item or closes. There is no mini-player and no queue.
- While something plays or is paused in the viewer, Android shows its media controls
  in the notification shade and on the lock screen. They come from the app's media
  session: the title, the library's name beneath, the cover or the video's thumbnail,
  play and pause, ten seconds back and forward, and the seek bar. A tap on them
  returns to the viewer. They go when the viewer moves on or closes.
- Headphone and Bluetooth buttons play and pause. Unplugging headphones pauses.
  Another app taking the sound (a call, another player) pauses; after a call it
  resumes, after another player it does not.
- Going from the details to a tag or collection, and Open in another app, pause what
  is playing; returning to the viewer does not start it again by itself.
- Removing the app from the recent apps stops the sound.
- What the media controls show is all another app can learn from them: the system's
  session is readable by any app holding its token (Bluetooth, a car, an app allowed to
  read notifications). It carries the title, the library's name, the cover as a picture,
  the play state and the position, and never a file's address, the library's address or
  the device's token; the cover is fetched by the app, never by a link handed to the
  system. A controller coming through it may play, pause and seek, and nothing else; only
  the app itself gets more from the session (owner, 2026-12-15;
  [decision 0069](../decisions/0069-android-media-session-publishes-only-what-anyone-may-read.md)).
- The player lives in a `MediaSessionService` declared for media playback, which is
  what Android 17 requires of sound in the background; it asks for no notification
  permission, since a media session's controls are exempt.

### Open in another app

For any item, from the title bar's menu and from the pages of [the viewer's states](#the-viewers-states).
It hands over the file Hoard shows. An item whose file the library converted
([server.md](server.md#formats)) has a second entry under it, Open original in another
app, which hands over the file as it was added and works the same way
([viewer-states](mockups/android/viewer-states.png) (3)). The pages of the viewer's
states hand over the file Hoard shows only.

- The file is fetched into the app's cache, under a dialog with a progress
  bar, the file's name and a Cancel button, and then offered to Android with a view
  intent: Android shows its own chooser. A file already in the cache is offered at
  once. The shown file is kept at `open/<item id>/<file name>` and the original at
  `open/<item id>/original/<file name>`, so one is never taken for the other.
- While the core has no address in use it gives the file's request without the token.
  The dialog then waits, up to 10 seconds, for the request with it, and no request
  without it is sent; with none in that time, "Couldn’t fetch the file" and "The
  library did not answer". It ends at once, with "The library did not send the
  file", when the item is shown trashed or gone or that file of it is another one. Cancel
  ends the wait.
- Android is given the cached file's `content:` address, its type and the right to read
  it, never the library's address or the token.
- When no app on the phone opens that kind of file, a `Snackbar` says "No app on this
  device can open this file". When the fetch fails, "Couldn’t fetch the file" and the
  reason.
- The cache is the app's own and Android may clear it; nothing is saved to the
  phone's shared storage in M2.

### Details

([viewer-details](mockups/android/viewer-details.png))

The contents are one composable, scrolling as one:

| Section | Holds |
|---|---|
| (no heading) | The title, in the title style; the description under it. A part the item lacks is left out |
| Tags | A wrapping row of `AssistChip`s: `sell` and the name. A long press, or a pointer resting on it, shows the tag's whole path |
| Collections | The same, with `folder` or `filter_alt` and the path as "Reference › Anatomy" |
| Fields | A `ListItem` for each field that has a value, the built-in ones included (Rating as five `star`s, filled up to the rating; Source, Created, Added as "2 Dec 2026, Daniel"): the name at the start, the value at the end. A long press copies the value. A field the core gives a link opens it in the browser (a source or web address written without its scheme with `https://`); no other value opens |
| File | The same: Kind ("Image, PNG"), Size ("2480 × 3508, 2.4 MB"), Length for a video or a sound, Original for an item whose file the library converted ("JPEG XL, 3.1 MB", the size alone when the type has no name; the first page's). An item of several files adds a row for each kind it has: Pages, Versions, Attachments, with how many |

- A chip goes to that tag or collection as a place, over the viewer; back from there
  returns to the item. The place is a page of its own over the whole window: its bar
  (back, the name, the parent's name beneath) with view options and no search, and its
  grid, with no navigation bar or rail. A tile there opens another viewer over it, and a
  folder tile the next place; back steps back through them (owner, 2026-12-15).
- A section with nothing in it is left out, heading and all. In M2 nothing here can be
  edited. An item with nothing else still has its File section.
- The title comes with the item from the grid and shows at once. The rest is loaded
  when the item is shown; if that takes more than a second a progress ring stands in
  its place, and if it fails, "Couldn’t load the details" with a text button "Try
  again".
- Whether the details are open is remembered from item to item and from one visit to
  the next, on this phone.

**Under 840 dp wide** they are a bottom sheet that is not modal (1 to 4): the media
above is not dimmed, and swiping it sideways still changes item with the sheet open.

- It opens half way up the window. The media is fitted into what is left above it,
  and the title bar stays.
- Dragged up, it stops under the status bar and its contents scroll. Dragged down from
  half way, or with back, the details button or a swipe down on the media, it closes.
- It is 640 dp wide at most, centred.
- In a window under 480 dp high (a phone on its side that is narrower than 840 dp) it
  has no half-way stop: it opens to its full height.

**From 840 dp wide** they are a pane at the end, 360 dp wide, on the surface container
colour with rounded start corners, and the media is fitted beside it (5 to 8). It has
no bar of its own; the details button opens and closes it. It is a plain `Row` of the
pager and the pane. The title bar and the controls cover only the media's side.

### The viewer with a mouse

([viewer-details](mockups/android/viewer-details.png) (7))

| Do this | With |
|---|---|
| Previous, next | Left, Right; round buttons 48 dp at the middle of the start and end edges of the media, `chevron_left` "Previous" and `chevron_right` "Next", shown while the pointer moves and hidden with the bars. The one that has nowhere to go is absent |
| Back to the grid | Escape |
| Play or pause | Space; a click on the video |
| Show the bars | Moving the pointer. They hide three seconds after it stops, on a picture too |
| Zoom a picture | The wheel with Ctrl, at the pointer; a double click between fit and full size; drag to pan |
| Details | I |

A sideways drag with a mouse does not change item.

### The viewer's states

([viewer-states](mockups/android/viewer-states.png)) Each is the page of
[a grid's states](#a-grids-states), in the viewer's dark colours, where the media would be.
The title bar, swiping and the details stay in every one.

| State | Icon | Title | Body | Button |
|---|---|---|---|---|
| Waiting more than a second (1) | A progress ring over the enlarged thumbnail | | | |
| A file this phone cannot decode (2) | The kind's icon | Can’t play this video; Can’t show this image; Can’t play this sound | It uses AV1, which this device has no decoder for | Open in another app |
| Failed to load (4) | `warning` | Couldn’t load this item | The reason in a sentence | Try again |
| Deleted elsewhere while open (5) | `delete` | This item is gone | It was deleted from the library | Next item, or Back to the grid when there is none |

- Every item's file is in the [set](server.md#formats), which Android decodes, so the
  page for a file the phone cannot decode is a failure and not an expected state: a
  damaged file, or a video too heavy for the phone. There is no page for a file that is
  not media: the library takes none
  ([decision 0071](../decisions/0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)).
  An item of no media kind that did appear is "Can’t show this image" with
  `broken_image`.
- When the format's name is not known the body is "This device has no decoder for it".
- A decoder the device has that fails on the file is the same page, with the body
  "This device couldn’t decode its VP9" ("This device couldn’t decode it" when the
  format is not known) and no Try again: trying again would fail the same way (owner,
  2026-12-16).
- A video whose picture cannot be decoded but whose sound can plays as a sound, with
  `videocam_off` on the tinted square and "This device can’t show the picture" under
  the title.
- The buttons here are tonal, since the page is dark.

## The account list

([account](mockups/android/account.png))

One composable, shown in a `ModalBottomSheet` under 600 dp wide and, from 600 dp, in a
card under the avatar like [view options](#view-options)'s (6; owner, 2026-12-09). Top
to bottom:

| Part | Component | Holds |
|---|---|---|
| Who you are (1) | `ListItem` with the avatar at 40 dp | The user's name in the library being shown; under it the role and this phone's name there, as "Admin, on Pixel 11 Pro" ("Editor", "Viewer"; "On Pixel 11 Pro" for a role the app does not know) |
| Heading | | Libraries |
| Each paired library (2) | `ListItem` with `dns` | Its name; under it the address in use, or its first while none is; `check` at the end of the one being shown |
| Pair (3) | `ListItem` with `qr_code_scanner` | Pair with another library |
| A divider | | |
| Settings (4) | `ListItem` with `settings` | Settings |
| About | `ListItem` with `info` | About Hoard |

- A tap on a library closes the list and shows that library where it was left: its
  place, its scroll position. The one being shown only closes the list.
- Pair with another library opens [the first pairing screen](#the-first-screen) with
  its close button.
- Settings and About are screens; back from either returns to where the list was
  opened, with the list closed.
- A row's action starts at once, and the sheet slides away over what it opens. The card
  goes at once.
- M4 adds the Trash, Manage tags and Library settings above the divider for those
  whose role has them. In M2 the app only reads, so a role changes nothing but the
  word here.

## Settings

([settings](mockups/android/settings.png) (1 to 6))

A screen with a top bar (back, "Settings") and one group for each paired library, the
one being shown first (owner, 2026-12-09). There is no other setting in M2: the theme
follows the system, and tile size is in view options.

| Part | Component | Holds |
|---|---|---|
| Heading | | The library's name |
| Where and who (1) | `ListItem` with `dns`, not a button | The address in use, or its first while none is; under it "You are Daniel, an admin" ("an editor", "a viewer"; "You are Daniel" for a role the app does not know) |
| Name (2) | `ListItem` with `devices` | "This device’s name"; under it the name |
| Forget (3) | `ListItem` with `close`, in the error colour | Forget this library |

- **A library this device no longer holds the key of** (the core's `needs_pairing`):
  its group shows, in place of the name row, a `ListItem` with `qr_code_scanner`,
  "Pair again", and under it "This device is no longer paired"; it opens the scanner
  as the No longer paired page's Pair again does. Forget stays (owner, 2026-12-18,
  with `core-libraries`).

- **This device's name** (4) opens an `AlertDialog` titled "This device’s name": an
  `OutlinedTextField` labelled "Name", holding the name, with the supporting text
  "What Home library calls this device"; buttons "Cancel" and "Save". Save is
  unavailable while the field is empty or unchanged. The name is saved to the library:
  Save shows a progress ring, and a failure is said under the field with the dialog
  left open ("Home library did not answer"; "Home library can’t use that name. Try
  another.").
- **Forget this library** (5) opens an `AlertDialog` titled "Forget Home library?":
  "This device will no longer be paired with it. Nothing in the library is deleted. To
  come back you need a new code."; buttons "Cancel" and, in the error colour,
  "Forget".
  - Forgetting tells the library, when it can be reached, to stop accepting this
    phone. When it cannot, a `Snackbar` says so afterwards (6): "Home library couldn’t
    be told. This device stays in its list until an admin removes it."
  - Forgetting the library being shown switches to the next in the list. Forgetting
    the last one returns to the first pairing screen.
- M4 adds showing sensitive items on this phone, per library, when an admin allows it.

## About Hoard

([settings](mockups/android/settings.png) (7 to 10))

A screen with a top bar (back, "About Hoard"):

| Part | Holds |
|---|---|
| Head | The app's icon at 88 dp, "Hoard", "Version 0.2.0" |
| The library (8) | `dns`, the name of the library being shown, and under it "Hoard server 0.2.1"; absent while it has not answered |
| Website | `link`. Opens the project's page in the browser |
| Report a problem | `bug_report`. Opens the issue tracker in the browser |
| Copy details | `content_copy`. Copies the app's version, the library's version, the phone's model and its Android version, and says "Copied" in a `Snackbar` on Android 12, where the system does not say so itself |
| Licence | `description`, "MIT or Apache-2.0". Opens a screen with both licences' texts, `LICENSE-MIT` and `LICENSE-APACHE` copied from the repository into the app when it is built, so they work offline (owner, 2026-12-10) |
| Open-source licences | `description`. A screen listing what the app is built with, each with its licence: AboutLibraries' Material 3 list, made at build time from the Gradle dependencies and from the Rust crates the core ships, which `cargo xtask licences` writes from what `cargo tree` lists for the core on Android ([tooling.md](tooling.md#the-check-command); owner, 2026-12-10) |

## Opening the app

- With no library paired: [the first pairing screen](#the-first-screen).
- Otherwise the library last shown, at the place and scroll position it was left at
  ([interaction.md](interaction.md#viewer-and-details)). The viewer is not reopened:
  an app closed from the viewer opens at the grid, at that item. A place inside
  Collections or Tags opens with its ancestors beneath it, so back goes up through
  them; one that is gone, or that the user may no longer see, opens All (owner,
  2026-12-11, as on the desktop).
- While the library has not answered yet, the place is shown as it loads
  ([A grid's states](#a-grids-states)). A library that does not answer, or no longer accepts the phone,
  shows its page there.
- Android's splash screen is the app's icon on the theme's background, with nothing
  added.
- **Hoard couldn't start** (the core cannot be made: its runtime fails, or it cannot
  read its files): a page in place of everything, laid out as the pairing pages, with
  no top bar: `error`, "Hoard couldn’t start", "It couldn’t open its files on this
  phone. Try again, or restart the phone if this keeps happening.", and a filled button
  "Try again", which makes the core again. The core's detail is written to the log,
  not shown (owner, 2026-12-18, issue #152).

## Icons

Material Symbols, outlined, as vector drawables in the app (the `material-icons-extended`
library is no longer updated and is not used). The filled form is used for the chosen
item of the navigation bar or rail and for a rating's stars. Each is added by the slice
that first draws it:

`arrow_back`, `arrow_upward`, `broken_image`, `bug_report`, `check`, `chevron_left`,
`chevron_right`, `close`, `cloud_off`, `content_copy`, `content_paste`, `delete`,
`description`, `devices`, `dns`, `error`, `filter_alt`, `flashlight_off`, `flashlight_on`,
`folder`, `forward_10`, `gif`, `history`, `image`, `inbox`, `info`, `link`,
`more_vert`, `music_note`, `no_photography`, `pause`, `person`, `photo_camera`, `photo_library`,
`play_arrow`, `qr_code_scanner`, `refresh`, `replay`, `replay_10`, `screen_rotation`,
`search`, `sell`, `settings`, `sort`, `star`, `update`, `videocam`,
`videocam_off`, `warning`.

The mockups draw their own simple glyphs in these places, not the symbols themselves.
The app's own icon is not designed here (issue #46).

## Reasons in words

Wherever this file says "the reason", the core gives a typed reason and the app has
one sentence for it in the strings catalog, written to the pattern of
[the desktop's](gnome-screens.md#reasons-in-words): what is wrong, in plain words,
without a code and without blame.

| Where | For instance |
|---|---|
| A query | Rating needs a number from 0 to 5; No field is called “raiting”; “2026-13” is not a date |
| Loading a place, an item or its details | The library did not answer; The connection was lost |
| Pairing | The library answered in a way Hoard did not understand; This device couldn’t save the pairing |
| Fetching a file for another app | The device has no room left; The library did not answer |

## What this adds to what the core and the server are asked for

Beyond [interaction.md](interaction.md#what-each-screen-needs-from-the-core):

| Of | What |
|---|---|
| `vm-shell` | The connection tells apart a library that does not answer from one that answers and refuses this device's token, so the app can say "This device is no longer paired". The version of the library being shown, for About. The user's role in each paired library, kept with its entry and refreshed when the library is shown, so Settings can say it of a library that is not being shown; until one is known the line is "You are Daniel". Renaming this device says when the library refused the name, apart from not answering |
| `vm-search` | The recent searches it already keeps are the last ten submitted in each library, each with its scope, the same text listed once, with a command that forgets them |
| `vm-item` | A file's type's name ([the desktop asks the same](gnome-screens.md#what-this-adds-to-what-the-core-and-the-server-are-asked-for)) |
| `vm-formats` | For an item whose file the library converted, its original: where to fetch it, its name, its type's name and its size |
| `vm-libraries` | Nothing new for pairing: looking at a code says which paired library pairing would replace, if any (`replaces`), which is "already paired". What Settings needs beyond it is `vm-shell`'s row, since this slice is built |
| The strings catalog | A text in sentence case, GNOME's capitals derived from it, with an override where the rule is wrong ([strings.md](strings.md#capitals); settled in `android-foundation`) |
| The Android app | Tile size, whether the details are open and Repeat belong to the app and are kept in Android's own preferences, which need no library. A slice that wants one for it asks, as for any dependency |
| `android-release-build` | Google Play asks for a declaration for `ACCESS_LOCAL_NETWORK` from apps that target Android 17 |

## Left to the slices that build it

Each is a fact to find with the real component, not a decision about what a person
sees. A slice that finds the design cannot be built as written stops and says so.

- **Experimental in Material 3 1.5:** `ModalBottomSheet` and `BottomSheetScaffold`
  (the sheets), `TooltipBox` (tooltips), and the search bar's own scroll behaviour,
  which belongs to `AppBarWithSearch`. Each is used behind an opt-in if it is still
  experimental when its slice is built. If the search bar cannot be made to slide away
  without `AppBarWithSearch`, a nested scroll connection moves it by hand. Material's
  adaptive pane scaffolds are experimental too and are not used: the details pane is a
  `Row`.
- **The details sheet that is not modal** (`android-details`, emulator, 2026-12-15). Custom,
  over `AnchoredDraggable` (`DetailsPanel.kt`): anchors `Closed`, `Half` (from 480 dp high)
  and `Full` under the status bar; the media is laid out above the sheet's top, so it is
  fitted into what is left; the contents' scroll and the sheet's drag are joined by a nested
  scroll connection and `AnchoredDraggableDefaults.flingBehavior`. `BottomSheetScaffold` was
  not tried: its half-way stop is its peek height, which also pads the content the whole
  time, so closing it completely and fitting the media only while it is open would have
  needed the peek height changed by hand. Seen on the phone upright, in a 700 dp and a 411 dp
  window, in a 743 × 400 dp window (opens full, no half-way stop) and in a 1371 × 617 dp one
  (the pane). Navigation 3 (1.2.2) draws one overlay scene only: a place opened over the
  viewer as a second overlay was composed but never seen, so `PlaceOver` is a page of the
  stack, which covers the viewer (its entry stays on the stack) and returns to it.
  Each `PlaceOver` has its own grid (`GridsViewModel.overHolder`), kept while its page is on the
  stack and made again at the position it was scrolled to after process death, so it shares no
  scroll or order with the library's page of the same place; a viewer opened from it is over
  that grid (`GridRef.OfOver`). The core's `DetailsCollection` does not say which collections are smart,
  so a smart collection's chip shows `folder` until it does.
- **The tile growing into the viewer** (`android-viewer`, emulator, 2026-12-13). Built
  without shared elements: the viewer is drawn as an overlay over the library, which stays
  composed under it, and the media is moved by hand from the tile's bounds in the window and
  its thumbnail's shape to the fitted picture, and back into the tile once popped, after the
  grid has scrolled the tile into view. Seen growing and shrinking cleanly on the emulator;
  after a scroll the shrink waits for the grid's next layout (about 175 ms on the emulator).
  When the tile or the shape is not known, the picture is zoomed in, or a state page is
  shown, the viewer fades in place: only media shrinks into its tile (owner, 2026-12-16).
  The server's thumbnail of a very wide or tall picture is cropped, so such a picture grows
  as its thumbnail and then shows whole.
- **Swiping down to close** (`android-viewer`, 2026-12-13). Telephoto's `FlickToDismiss`
  was not used: it takes upward drags too, turns the media rather than shrinking it, and
  judges the distance by the content's height. The viewer's own gesture follows this
  file's rule (`Gestures.kt`), seen on the emulator.
- **Telephoto at a zoomed picture's edge inside a pager** (`android-viewer`, emulator,
  2026-12-13). Enforced: while the picture is zoomed in the pager does not scroll and the
  swipe down is off, so a drag at the edge only pans, as seen on the emulator. It does not
  load GIF, SVG or AVIF in tiles, so a very large one of those is decoded at screen
  size.
- **The player's controls** (`android-playback`, emulator, API 37, 2026-12-16). The picture
  is media3-ui-compose's `ContentFrame` (1.11.1, `@UnstableApi`) on a texture view rather
  than a surface view, so it follows the transforms of the grow, the shrink and the swipe
  down; fitted, with the tile's thumbnail as its shutter until the first frame. The
  controls read the player through one `Player.Listener` of the app's (`PlayerState`)
  rather than Media3's state holders: one listener gives the play button, the seek row,
  the ring, the menu's tracks and the failure from the same events. Text subtitles are
  drawn by the app from the player's cues as plain text at the bottom (a styled subtitle shows
  as its text); a bitmap one (PGS, VobSub, DVB) is not offered in the menu. Media3 parses a
  file's subtitles as it reads it, and the track then reports Media3's own cues type, with the
  subtitle's type in `codecs`. Dragging the `Slider` moves the time with the thumb and seeks
  where it is let go, one network seek rather than one for each move; a drag that starts on
  it is the slider's alone.
- **A decoder failure's format name** (`android-playback`, emulator, API 37, 2026-12-16).
  What Media3 1.11.1 reports depends on whether a decoder is listed: for a format the
  device lists no decoder for (MPEG-2 and AC-3 on the emulator) it raises no error; the
  track comes back unsupported in `Tracks` (`isTrackSupported` false) and the player plays
  what it can, so the app reads the failure from the tracks: no picture or sound to play is
  "Can't play" named from the track's `sampleMimeType` ("It uses MPEG-2…", "It uses AC-3…"),
  and a picture that cannot play beside a sound that can plays as a sound with "This device
  can't show the picture". A listed decoder that then fails is an error (decoder init
  failed, format unsupported or exceeding capabilities); through a `MediaController` the
  error keeps its code and message but not its `rendererFormat`, so the MIME type is read
  from the `Format(…)` in the message. A decoding error during playback
  (`ERROR_CODE_DECODING_FAILED`) is "Can't play" with "This device couldn’t decode its…"
  (owner, 2026-12-16; it was Couldn't load with Try again before). The emulator's H.264
  decoder (`c2.goldfish.h264.decoder`) fails that way under its software GPU, and so does its
  VP8 one (`c2.goldfish.vp8.decoder`, 2026-12-16): test videos there that play are the ones
  with only a software decoder, such as AV1 and MPEG-4 part 2. VP9 Profile 1 (RGB 4:4:4) shows
  "This device couldn’t decode its VP9" on it.
- **A video's frame is fitted to the shape the player reports** (`android-viewer-fixes`,
  Pixel 11 Pro and emulator, API 37, 2026-12-16). Seen on the phone, on opening and on
  closing: the picture was drawn stretched over the whole page. Media3's `ContentFrame` sizes
  its texture view from the video size it is given, and takes the whole page when it has none:
  on closing the page loses the player (`player = null`) and the last frame is stretched over
  the page and shrinks so into the tile; on opening the first frame can be drawn before the
  size reaches the page. The frame is now in a box of the shape the player last reported for
  the item (`PlayerState.videoAspect`: width times pixel ratio over height, rotation already
  applied by Media3), which the page remembers per item so it survives the player being let
  go. Until it is known the texture view is a 1 dp dot under the middle of the enlarged
  thumbnail: the decoder's first frame reaches the screen before its size reaches the page
  (Media3 1.11.1 releases the buffer, then reports the size, which crosses the session and
  the controller), and the thumbnail, fitted and with nothing behind its edges, hides only its
  own band, so a page-sized surface showed that frame stretched around it for one frame. The
  thumbnail stays until the frame is laid out at its shape and a frame has been drawn. The
  file's stored width and height are not used: the server stores the coded size, without
  rotation or pixel shape. Recorded on the phone after the change, five openings and their
  closings with no stretched frame; the emulator never showed the flash.
- **Hiding Android's bars** (`android-viewer`, emulator, API 37, 2026-12-13).
  `WindowInsetsControllerCompat` with its default behaviour hides them, and a swipe from
  the edge brings them back to stay; the viewer reads `WindowInsets.areStatusBarsVisible`
  and shows its own bars with them. Android shows its "Viewing full screen" hint the first
  time.
- **Turning the screen from a button** (`android-playback`, emulator, API 37, 2026-12-16).
  `Activity.requestedOrientation` set to `SCREEN_ORIENTATION_SENSOR_LANDSCAPE` from upright
  or `SENSOR_PORTRAIT` from its side turns the window at once (the activity is recreated,
  and the item plays on at its place); `UNSPECIFIED` gives turning back to the phone.
  Android ignores an app's orientation in a window that shares the screen and, from Android
  16 for apps that target it, on a display whose smallest width is 600 dp or more, so Turn
  is not offered there (`isInMultiWindowMode`, `Configuration.smallestScreenWidthDp`); seen
  absent at a density that makes the emulator 600 dp wide.
- **Playing out of sight** (`android-background-playback`, emulator, API 37, 2026-12-15). A
  sound and a video's sound play on after Home and with the screen off (`dumpsys
  media_session` `PLAYING`, ExoPlayer's partial wake lock held), and the video's picture is
  there again on return. The shade's and the lock screen's controls show the title, the
  library's name, the cover or thumbnail (as a bitmap the app put in the item), play and
  pause, ten seconds back and forward from the media button preferences (Media3 turns
  player-command buttons into custom actions of the platform session) and the seek bar, and no
  previous or next; a tap on them brings the viewer back. `dumpsys media_session` and
  `dumpsys notification --noredact` showed no URL, address, port or header name.
  `KEYCODE_MEDIA_PLAY_PAUSE` and a single `KEYCODE_HEADSETHOOK` play and pause with the screen
  locked. Google Photos playing a video asks for transient focus, so Hoard paused and resumed
  when it closed; a player taking focus for good was not seen there. Removing the task from
  the recent apps while playing removed the session and the notification. Media3 starts the
  service when something plays and does not stop it when the item is cleared; the session
  stayed listed after the viewer closed until the service stopped itself (`PlaybackService`).
  The emulator's H.264 decoder still fails (Codec2 `queueCSDInputBuffer` error 14), so the
  test video was AV1. What the controls show on a phone that refuses Hoard notifications,
  and the picture coming back at once on a phone, are to be seen there.
- **The local-network prompt's wording** is settled: Android 17 (API 37, emulator,
  2026-12-10) shows its Nearby devices wording, "Allow Hoard to find, connect to, and
  determine the relative position of nearby devices?", with Allow and Don’t allow; the
  mockup's is from memory. Whether a request made after the permission is granted needs
  a new connection is to be seen.
- **When Android stops showing a prompt.** The rule of two refusals is the general
  one; Android's guide for the local network describes extra chances to ask and does
  not state the rule for it. The app tells from what Android reports after a refusal
  (`shouldShowRequestPermissionRationale`) whether another request would show
  anything, for both permissions.
- **The mistake's underline** in the search field is a span added by an
  `OutputTransformation` (`SearchBarDefaults.InputField` takes one, and
  `TextFieldBuffer.addStyle` adds the style), found in the library's API on 2026-12-11 by
  `android-search`, and seen drawing inside the field on the emulator (API 37, 2026-12-11). An empty span
  (something missing) underlines the character before it. The same field, one
  `SearchBarState` and one `TextFieldState` for the whole frame, serves the top-level bar,
  the place bar's replacement and the results screen's bar, each drawn as a `SearchBar`
  over the same state with its own icons; the expanded view is drawn by each, and only the
  bar on screen has one.
- **One search bar state for the frame** (`android-search`, emulator, 2026-12-11):
  `rememberSearchBarState(initial)` makes a new state whenever `initial` changes, so the
  initial value is read once; otherwise the frame's bar is replaced when it expands and
  whatever held the old one (the effect that collapses it after an answer) acts on a bar
  nobody draws, and the expanded view never closes. The docked panel is held to the width
  the collapsed bar measured, field and body included, for Material draws its content
  narrower than the surface it is given.
- **The results screen's entry without a page move** (found 2026-12-11, `android-search`): the
  results are one more entry on the tab's `NavDisplay`, carrying a metadata flag that its
  `transitionSpec` reads from the target scene's last entry to run no transition
  (`EnterTransition.None togetherWith ExitTransition.None`); popping it uses the usual
  `popTransitionSpec`. A results screen that is leaving has left the stacks already, so
  the area keeps what each one drew until it is gone. On the emulator (2026-12-11) the
  expanded bar collapses over the new page into its bar, and the keyboard goes down.
- **Telling the library's answer to a search from the place's** (`android-search`): a grid is
  made over its place and set to the search at once, so its tiles and status are the place's
  until the search's first page installs. The state's `search.answer` says how far the text
  is answered and `search.resultsShown` whether the tiles are a search's. Typing takes a
  pending search's answer from `answer` (Results or Failed show the results screen,
  Refused marks the mistakes) and the results screen draws the grid only while
  `resultsShown`: before it the loading page, or for a failed first read the failure's page
  (so a search grid remade after process death or a start over never shows the place's
  items as results).
- **Open in another app** needs a `FileProvider` for the cached file and a view intent
  that grants reading it; no app answering shows as `ActivityNotFoundException`.
- **Folder tiles and items in one scroll** is settled for Android (`android-grid-fixes`,
  after `android-places`): one `LazyVerticalGrid` in the item tiles' columns, one lazy item
  for each folder tile, then a filler item spanning the rest of the last row of folder
  tiles when it is short, so the items begin on a new row, then the items. The core's
  positions and the lazy indices are mapped by pure functions (`lazyToPosition`,
  `positionToLazy`, `positionsShown`). `gnome-places` finds its own.
- **The scroll handle** follows the sample in Now in Android. Its feel on a grid of
  100,000 items, and how far its label lags behind a fast drag, are to be measured on
  the owner's phone.
- **Keyboard and mouse:** that Escape reaches the app as back, and that a `Popup` card
  takes and returns focus properly, are to be checked on a device with a keyboard.

## Findings this rests on

Read on 2026-12-09 at the primary sources: the Android developer documentation and
reference, the Jetpack release notes, m3.material.io, the source of Compose Material 3
1.5.0, Navigation 3 1.2.2, Media3 1.11.1, Coil 3.7.0, Telephoto 0.19.0 and Now in
Android, and the Android 17 behaviour-change pages. Nothing was run; each is what the
source or the page says. What was observed on a phone is in
[android.md](android.md#observed-on-the-owners-phone).

**Writing**

- Material's writing guidance: sentence case for all text, titles, headings and
  buttons included; no full stop on a label or a single sentence; no ellipsis on a
  button or menu item that opens a dialog.

**Layout**

- Window size classes: widths at 600, 840, 1200 and 1600 dp; heights at 480 and
  900 dp.
- `NavigationSuiteScaffold` is stable. By default it shows a bar in a compact width
  and in a compact height, and a rail otherwise; the app can set the type. An item has
  a badge slot. Reselecting an item is the app's to handle. The navigation drawer is
  no longer recommended.
- A navigation bar is 80 dp high (the short one 64 dp), a rail 80 dp wide.
- Android 17 ignores an app's limits on orientation, resizing and aspect ratio on a
  display whose smallest width is 600 dp or more. Phones are exempt. The smallest
  window in multi-window is 220 dp.
- Edge to edge is enforced, and predictive back is on by default, for an app that
  targets API 36 or later.

**Components**

- Stable: the state-based `SearchBar`, `ExpandedFullScreenSearchBar`,
  `ExpandedDockedSearchBar`, `SearchBarDefaults.InputField` with leading and trailing
  slots and an `outputTransformation`; `PullToRefreshBox`; `ButtonGroup` and
  `ToggleButton`; chips; `DropdownMenu`; `OutlinedTextField` with supporting text and
  an error state; `Snackbar`; `Badge`; `HorizontalPager`; shared element transitions.
- Material's guidance for search: a docked panel on medium and expanded widths, the
  full screen on compact; the input field is 720 dp wide at most; an avatar may be
  combined with one other trailing icon button.
- Experimental: `AppBarWithSearch`, `ModalBottomSheet`, `BottomSheetScaffold`,
  `TooltipBox`, the adaptive pane scaffolds, `LoadingIndicator`.
- A sheet is 640 dp wide at most. A modal sheet is a dialog window; a standard sheet
  leaves the content behind it usable. Segmented buttons are no longer recommended;
  the button group replaces them.
- Material has no banner component, and Compose has no fast scroller; Now in Android
  carries one as a sample to copy.
- Shared elements do not pass into a dialog window, which a `Dialog`, a
  `ModalBottomSheet` and the full-screen search bar are.
- Dynamic colour is available from Android 12, the app's oldest. No guidance was found
  that a media viewer should be dark.
- `material-icons-extended` is frozen; Material Symbols as vector drawables is the
  recommended source, and every name in [Icons](#icons) exists there.

**Permissions**

- `ACCESS_LOCAL_NETWORK` is a runtime permission in the Nearby devices group, enforced
  for apps that target API 37. A blocked TCP connection "will typically result in a
  timeout error". The reference excludes mobile data and VPNs from the local network.
  The pages read on this date list no address ranges and do not mention Tailscale,
  where [decision 0013](../decisions/0013-local-network-permission-when-needed.md)
  records a list that included 100.64.0.0/10 two days earlier; `android-local-network`'s
  rule for a local address weighs both, and what the phone was seen to do.
- After two refusals of a runtime permission Android no longer shows its prompt, as
  a general rule.
  Android's guidance is not to send people to the system's settings to persuade them;
  this design does so only after the prompt can no longer be shown, from a button the
  person presses.
- The camera is asked for at the moment of use. `Settings.ACTION_APPLICATION_DETAILS_SETTINGS`
  opens the app's page. ML Kit's scanner needs Play Services, and no scanner an app
  can call was found in Android's reference. `Build.MODEL` needs no permission.
- Reading the clipboard's contents shows Android's notice; reading only its
  description does not.

**Pairing links, the camera, images**

- Navigation 3 handles deep links from 1.2.0; the activity still hands it the intent.
- CameraX 1.7's `CameraXViewfinder` is stable in Compose, with tap to focus and pinch
  to zoom built in. zxing-cpp's Android library is Apache-2.0.
- Coil 3 takes headers per request and can show an image already in memory as the
  placeholder of a larger one. It does not load a large image in tiles; Telephoto
  does, through the platform's region decoder, for formats other than GIF, SVG and
  AVIF, and gives pinch, double tap and a zoom limit.

**Playing**

- A media session's notification is exempt from the notification permission. The
  service needs the foreground-service permissions for media playback.
- Android 17's hardening of sound in the background requires a foreground service
  started while the app was visible; `MediaSessionService` covers the usual case.
- ExoPlayer does not handle audio focus, unplugged headphones or wake locks unless
  told to. Picture-in-picture is off unless declared.
- Media3's Compose UI modules are `@UnstableApi`.
- `Modifier.keepScreenOn()` keeps the screen on; `WindowInsetsControllerCompat` hides
  the system's bars.

**Not confirmed**

- From which date Play requires its declaration. Two refusals ended the prompt for
  this permission on the emulator (API 37), as for others.
- That no phone maker's app answers a scanning intent.
- What a media session shows without the notification permission.
- A pager with 100,000 pages; Telephoto's behaviour at a zoomed edge inside a pager.
- material.io's pages were read through a browser on that date, where
  [interaction.md](interaction.md#findings-that-bear-on-this) could not read them on
  2026-12-08.
