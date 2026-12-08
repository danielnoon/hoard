# 0016: Each app's screens and interaction are designed and approved before they are built

- Date: 2026-12-08
- Status: Accepted

## Context

The roadmap went from M1 (server and core) straight to M2 (building both basic apps).
The design files for the two apps fixed their plumbing (packaging, HTTP, players, the
grid's model) and left screen layouts to "the slice that builds the thing". Nothing set
aside time to work out navigation, screens and interaction before app code was written.

The owner asked on 2026-12-08 for that time, before committing to building either app.
Three things were put to them: where it sits, what they review, and how much the first
pass covers.

## Decision

- **A design track runs alongside M1**, in its own sessions. No app code is written for
  a screen or flow whose design the owner has not approved.
- **Two gates.** The interaction model both apps share is approved before the core's
  view-models are written. Each app's design is approved before that app's first slice.
- **What the owner reviews** is a written interaction model (navigation, what each
  screen is for, gestures and keyboard, empty and error states) with rendered mockups of
  the key screens.
- **The first pass** lays out the whole of v1 coarsely, every area and how the user
  moves between them, and details only what M2 builds: pairing, browsing, search,
  viewing and adding. Later milestones are designed in detail before their slices are
  cut.

The alternatives the owner turned down: a design milestone before M1, which would hold
up server work that does not depend on the UI; designing each app just before building
it, by which time the view-models and the API exist; written documents without mockups;
clickable prototypes in GTK and Compose; and designing all of v1 in detail up front.

## Consequences

- Server slices that do not depend on the UI start without waiting.
- The view-model slices in M1 wait for the first design session, so that session comes
  early in M1.
- A design approved on paper can still prove wrong in use. Using the basic apps is
  expected to change the designs of M3 and M4, which is why those stay coarse.
- Mockups are a new kind of file in the repository. Their format and where they are
  kept are chosen in the first design session.
