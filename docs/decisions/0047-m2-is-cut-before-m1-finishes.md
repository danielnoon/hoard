# 0047: M2 is cut into slices before M1 finishes, and its free slices start at once

- Date: 2026-12-09
- Status: Accepted

## Context

The roadmap broke only the current milestone into slices and tracks. A later milestone
stayed coarse until the one before it finished, so that a change of direction had little
to invalidate, and the hygiene pass at a milestone's end cut the next one.

On 2026-12-09 M1 stood like this:

- Six of its tracks had merged, `core-client` and `shell-and-query` among them, so the
  view-models for the paired libraries, pairing, sharing, the shell and query editing
  were on `main`.
- Both app designs were approved: `design-gnome` on 2026-12-08 and `design-android` on
  2026-12-09. The gates of [decision 0016](0016-app-design-before-app-code.md) on M2
  were met.
- One track was running, `ingest`, on its last slice. Every track not yet started
  (`serving-and-purge`, `core-uploads`, `view-models`) waited on it. Nothing on the
  roadmap could start beside it.

Part of M2 needs none of what was left: packaging the GNOME app, supervising its
bundled server, its window and sharing dialog, and the Android app's pairing, frame and
settings stand only on what had merged.

## Decision

The owner chose, on 2026-12-09:

- **M2 is cut into slices and tracks now**, while M1's last tracks run: 32 slices in ten
  tracks, five for each app, on the [roadmap](../ROADMAP.md#m2-basic-clients). Each
  slice's line gives its goal, its proposed size and the slices it stands on, M1's
  among them.
- **An M2 slice starts when every slice on its "after" list has merged**, whether or
  not M1 has finished. A track's "Starts after" names M1's tracks where it waits on
  them.
- **This is one exception, for M2.** The rule stays for M3 and later: each stays coarse
  until the milestone before it finishes. The alternative put to the owner, a general
  rule that a milestone is cut as soon as its designs are approved, was turned down.

M2's cut was made the way the hygiene pass makes one, from the two design files,
checked against the code on `main`.

## Consequences

- `gnome-app` and `android-pairing` are free to start at once, and
  `gnome-background-and-sharing` and `android-frame` follow them with nothing of M1 in
  the way. The other six tracks wait for `vm-library`, `vm-item` or `vm-upload-queue`.
- M1 stays the current milestone and M2's tracks run beside it. A track is free when
  its "Starts after" have merged, whichever of the two it is in.
- The hygiene pass after M1 finds M2 already cut. It checks the cut against what M1
  ended up building and corrects it, where it would have made it.
- The cut was made before `vm-library`, `vm-item` and `vm-upload-queue` exist. Their
  slices may move what an app slice can stand on; the slice lines are corrected when
  they do.
- App tracks meet M1's tracks in the shared files (the roadmap, the decision index,
  `Cargo.lock`, `dependencies.md`, the strings catalog), in what the server needs
  wherever it is built, the Flatpak now included, in the check command once the GNOME
  app links GTK, and in `hoard-core`'s surface, which M1's last tracks still change
  under app code. Two tracks of one app meet in that app's code.
- What the rule protected against is now possible for M2: a change of direction in
  M1's last tracks can invalidate M2 slice lines already written.
- The owner's attention is again spread over more windows, which
  [decision 0032](0032-slices-run-in-tracks.md) set out to reduce. How many tracks run
  at once stays the owner's call.
