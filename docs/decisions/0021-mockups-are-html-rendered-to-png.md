# 0021: Mockups are HTML and CSS, rendered to PNG beside their sources

- Date: 2026-12-08
- Status: Accepted

## Context

[Decision 0016](0016-app-design-before-app-code.md) asks for rendered mockups of the key
screens and left their format to the first design slice. The format has to serve every
later design slice, be written and changed by a session that cannot see a screen, be
looked at and marked up by the owner, and need nothing installed on the host, which is
an immutable system.

Considered: HTML and CSS rendered to pictures; SVG drawn by hand; a design tool's files
(Penpot, Figma), which a session cannot edit and the repository cannot diff; the real
toolkits (a GTK Blueprint, a Compose preview), which is app code that the gate forbids
before approval and needs each app's build to render.

## Decision

The owner chose, on 2026-12-08:

- **Format:** one HTML file per screen or state, over shared stylesheets that imitate
  libadwaita and Material 3, with flat placeholders for media. Each is rendered to a PNG
  committed beside it, and a generated gallery shows them all with their legends.
- **Fidelity:** close enough to the toolkit to judge a layout. A mockup does not fix
  spacing, wording or icons.
- **Place:** `docs/design/mockups/`, beside the design files that cite them.
- **Renderer:** Playwright's headless Chromium in a virtual environment in the home
  directory, over the host's Chromium Flatpak (which needs the host) and over committing
  no pictures (which leaves a reader to render them).
- **Marking up:** numbered callouts on every mockup, so a part can be named in words;
  and a private Claude page showing the gallery, on which the owner comments.

How to write and render one: [mockups/README.md](../design/mockups/README.md).

## Consequences

- Sources are text: a session edits them, a pull request shows their diff, and GitHub
  shows the pictures.
- The stylesheets are approximations kept by hand. They drift from the real toolkits
  and are corrected when a picture misleads, not kept in step for its own sake.
- Binary pictures are committed and change whenever their source does. They are small
  (under 3 MB for the first twenty-eight) because the placeholders are flat colour.
- Playwright is a tool the repository names but no check runs. A render differs
  slightly between machines by its fonts.
- The review page lives outside the repository. Nothing may exist only there.
