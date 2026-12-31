# 0205: The Windows player is watched by the app

- Date: 2026-12-30
- Status: Accepted

## Context

`spike-windows-playback` played the whole set through FFmpegInteropX and a stream of ours.
The player also said that all was well when it was not: a black AV1 picture on a machine
with no graphics card, a stalled
stream, a broken stream and a damaged file were all "playing" or "ended". The owner saw the
black pictures; the report did not. The plan had asked that a damaged file end in an error
the app can show.

LibVLC, the fallback, was asked about the damaged file at the owner's word. It plays the file
to its full length with pictures missing and ends it as any other, and ends a stream that
breaks midway, and a text file named `.mp4`, the same way.

## Decision

FFmpegInteropX stays the player (owner's choice of 2026-12-23, now tried). The app does not
take its word:

- the app's stream says when a read waits and when it has failed;
- a video that ends well before its length, counted from the last seek by the time played since,
  says that the rest could not be played (owner, 2026-12-30, over letting a damaged video end in silence);
- the app chooses AV1's decoder: the graphics card when Windows says it decodes AV1, software
  when not (owner, 2026-12-30, over software always, which is simpler and costs battery).

## Consequences

- Damage that leaves the length whole is not reported on Windows.
- The count is not built or tried; the player's own position cannot serve, since it jumps to the
  length at the end.
- The app asks FFmpegInteropX's source nothing on the window's thread while it plays.
- LibVLCSharp stays the fallback for a format, not for telling of damage.
