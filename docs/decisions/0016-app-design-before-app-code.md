# 0016: Each app's screens and interaction are designed and approved before they are built

- Date: 2026-12-08
- Status: Accepted

## Context

The roadmap went from M1 (server and core) straight to M2 (building both basic apps),
and the design index left screen layouts to "the slice that builds the thing". The
design files fix some interaction already (the query box and chips, flat and
hierarchical views, the viewer, the bundled server's lifetime), but no navigation,
screens or flows. Nothing set aside time to work those out before app code was written.

The owner asked on 2026-12-08 for that time, "before committing to building either
app". Three things were put to them: where it sits, what they review, and how much the
first pass covers.

## Decision

- **Design runs alongside the server work, as slices of M1**, each in its own session
  and ending in a design document the owner approves.
- **Two gates.** The interaction model both apps share is approved before the core's
  view-models are written. Each app's design is approved before any of that app's M2
  slices starts. No app code is written without an approved design.
- **What the owner reviews** is a written interaction model (navigation, what each
  screen is for, gestures and keyboard, empty and error states) with rendered mockups of
  the key screens.
- **The first pass** lays out the whole of v1 coarsely, every area and how the user
  moves between them, and details only what M2 builds.

The alternatives the owner turned down:

- a design milestone before M1, which would hold up server work that does not depend on
  the UI;
- designing each app just before building it, by which time the view-models and the API
  exist;
- written documents without mockups, and clickable prototypes in GTK and Compose on top
  of them;
- a first pass covering only what M2 builds, and one covering all of v1 in detail.

## Consequences

- Server slices that do not depend on the UI start without waiting. The view-model
  slices wait, so the interaction model is among M1's first slices.
- The same gate holds for M3 and M4: their screens and flows are detailed and approved
  before they are built. Their design slices are cut with the milestone.
- What the design files already say about interaction is where a design session starts.
  Changing it is a pivot like any other.
- A design approved on paper can still prove wrong in use. Using the basic apps is
  expected to change what M3 and M4 need.
- Mockups are a new kind of file in the repository. Their format and where they are
  kept are chosen in the first design slice.
- The Android skeleton's one placeholder screen predates this record. It stays until
  the designed app replaces it.
