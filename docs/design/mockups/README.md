# Mockups

Pictures of Hoard's screens, drawn before the screens are built
([decision 0023](../../decisions/0023-mockups-are-html-rendered-to-png.md)). The words
that go with them are in [interaction.md](../interaction.md) and in each app's design
file.

A mockup shows what is on a screen and where. It looks like the toolkit (libadwaita,
Material 3, WinUI 3) closely enough to judge a layout, with flat coloured rectangles standing in
for media. It does not fix spacing, wording or icons.

## What is here

| Path | Holds |
|---|---|
| `map/` | The areas of each app and the ways between them |
| `gnome/`, `android/`, `windows/` | One mockup per screen or state: `name.html` is the source, `name.png` its render |
| `options/` | Alternatives drawn for a question to the owner. Deleted once the question is answered |
| `shared/mock.css`, `mock.js` | The stage, callouts, the grid of placeholder tiles, the icons |
| `shared/adwaita.css` | The libadwaita look: window, header bar, sidebar, rows, dialogs, popovers |
| `shared/material.css` | The Material 3 look: a 412 × 892 dp phone, bars, sheets, chips |
| `shared/fluent.css` | The WinUI 3 look: window, title bar, navigation pane, flyouts, dialogs, settings cards, the taskbar |
| `shared/map.css` | The map's cards |
| `render.py` | Renders every source to its PNG and regenerates `index.html` |
| `index.html` | The gallery: every picture with its legend. Generated; not edited by hand |

## Looking at them

Open `index.html` in a browser, or any `.png` directly. GitHub shows the PNGs in a pull
request.

## Writing one

Copy the nearest existing `.html`. The rules a source follows:

- Everything to be pictured is inside `<div class="stage">`. The render is a screenshot
  of that element.
- `<title>` is the mockup's name in the gallery: the app, a colon, what it shows.
- `<body data-order="N">` places it in the gallery; lower comes first.
- Icons are `<i data-i="name"></i>`, drawn by `mock.js`. A new icon is added to its
  `ICONS` table as a 16 × 16 stroked path.
- A grid of placeholder tiles is
  `<div class="grid" style="--cols:6" data-tiles="30" data-seed="2"></div>`. The same
  seed draws the same tiles every time. `data-loading="12-29"` leaves those empty.
- **Every part the text refers to has a callout:** `<b class="co">3</b>`, positioned
  over the part, and one `<li>` in `<ol class="notes">` after the stage, in the same
  order. Documents cite a mockup by its path and callout number.
- GNOME mockups are drawn at 1 CSS pixel to 1 pixel. Android mockups at 1 dp to 1 CSS
  pixel, rendered at twice that.

Colours, sizes and class names in the shared stylesheets are approximations made for
these pictures. They are not a specification of either toolkit and nothing in the apps
is generated from them.

## Rendering

The renderer is [Playwright](https://playwright.dev/python/) driving its own headless
Chromium, both inside the home directory, so nothing touches the host. Set up once, in
the development container:

```bash
python3 -m venv --without-pip ~/.local/share/hoard-mockups/venv
curl -sS https://bootstrap.pypa.io/get-pip.py | ~/.local/share/hoard-mockups/venv/bin/python
~/.local/share/hoard-mockups/venv/bin/pip install playwright==1.65.3
~/.local/share/hoard-mockups/venv/bin/playwright install chromium-headless-shell
```

`--without-pip` and the bootstrap are needed because the container's Python has no
`ensurepip`. The browser lands in `~/.cache/ms-playwright`, and installing it removes
other Playwright browser builds cached there. Playwright warns that the container's
system is not officially supported and uses a fallback build; that build renders
correctly (seen 2026-12-08).

Then, from this directory:

```bash
~/.local/share/hoard-mockups/venv/bin/python render.py          # everything
~/.local/share/hoard-mockups/venv/bin/python render.py viewer   # sources whose path contains "viewer"
```

Either form rewrites `index.html`. The PNGs are committed beside their sources, so a
reader needs no renderer. A change to a source and its re-rendered PNG go in the same
commit. Fonts are the container's Adwaita Sans and Noto Sans; a render elsewhere may
differ by a pixel, which is not a reason to commit it again.

The Windows mockups are drawings made on Linux of an app that is not built: nobody has
seen these screens on Windows. Segoe UI Variable and Segoe Fluent Icons are Windows'
own and are not here, so the text is in the container's fonts and the icons are
`mock.js`'s. A part that waits on a spike is inside a dashed box with the spike's name
(`open-mark` in `fluent.css`).

`cargo xtask check` does not render or compare mockups.

## Review by the owner

The owner comments on a private Claude page that shows the gallery. A design session
publishes `index.html` and every PNG to it, at the same relative paths, and reads the
comments left there. The page is a convenience for the conversation and holds nothing
the repository lacks: what a comment decides is written into the design file, and the
page can be thrown away.
