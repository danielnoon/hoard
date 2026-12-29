# 0181: The editor turns, flips, straightens and crops

- Date: 2026-12-28
- Status: Accepted

## Context

The roadmap named rotate and crop. Scans and photographs also come mirrored and a few
degrees off level.

## Decision

The owner chose on 2026-12-28 that the editor has quarter turns, flips, a straighten
scale of 45 degrees either way, and a crop that is free or held to a ratio.

The recommendation was quarter turns and crop alone, with flip and straighten left as
an issue; the other option added flip only.

## Consequences

- Straightening resamples the picture, and the frame must stay inside a turned
  picture: the library and every app share that arithmetic, which the core holds.
- The editor is a widget of the app's own on each platform.
- The building slices are larger than rotate and crop alone would have been.
