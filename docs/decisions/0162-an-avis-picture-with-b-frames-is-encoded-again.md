# 0162: An AVI's picture with B-frames is encoded again

- Date: 2026-12-28
- Status: Accepted

## Context

A stream already in the set is copied into its new container, so an H.264 AVI was only
repackaged as MP4. AVI holds no presentation times. A picture with B-frames then keeps its
decoding times as its presentation times, and a player that trusts them shows the frames
out of order (issue #277). With ffmpeg 8.1.2, `-fflags +genpts` only moves every time by a
frame, which also delays the picture against the sound, and the `dts2pts` filter leaves
some frames out of order when the groups of pictures are short.

## Decision

The owner decided on 2026-12-28, in the slice `convert-gaps`: an AVI's picture whose
stream has B-frames is encoded as AV1, as one outside the set is. This over copying it with
wrong times. An AVI's picture without B-frames is still copied.

## Consequences

- Most H.264 AVIs take an encode's time, and lose a little quality in the conversion. The
  file as added is kept as the original.
- A way to make right times for a copy would let these be copied again.
