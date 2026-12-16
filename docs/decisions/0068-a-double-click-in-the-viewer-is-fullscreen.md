# 0068: A double-click in the GNOME viewer is fullscreen, on every item

- Date: 2026-12-15
- Status: Accepted

## Context

As `gnome-viewer` and `gnome-playback` built it, a double-click on a picture switched
between fit and 100 %, and a double-click on a video went fullscreen, as in Showtime. A
sound did nothing. Trying the build on 2026-12-15, the owner asked for a double-click to
go fullscreen on every item, as it does on a video.

## Decision

A double-click on the media goes fullscreen, and back, on a picture, a video and a
sound alike. A video's two clicks still pause and play again. The picture's fit and
100 % toggle on a double-click goes. Ctrl+1 now shows a picture at 100 % about the
pointer, so that the pixels one for one stay one key away, and Ctrl+0 still fits
(owner, 2026-12-15).

## Consequences

- One gesture means one thing across the viewer, as in Showtime and Loupe, whose
  double-click is fullscreen ([gnome-screens.md](../design/gnome-screens.md), what was
  read of them on 2026-12-08).
- 100 % moves from the pointer to the keyboard: a person who only uses the mouse
  reaches it only approximately, with the wheel or the zoom buttons.
