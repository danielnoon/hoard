# 0043: Android writes in sentence case, a video's sound plays on out of sight, and the player has a turn button

- Date: 2026-12-09
- Status: Accepted

## Context

The interaction model ([interaction.md](../design/interaction.md)) was approved on
2026-12-08. Designing the Android app's screens from it the next day
([android-screens.md](../design/android-screens.md)) reached three points where the
detail departs from what the model wrote, or where the owner chose against what was
recommended.

- **Capitals.** The model wrote Android's labels as it wrote GNOME's, with a capital on
  each main word ("Scan a Code", "Open in Another App"). Material's writing guidance
  asks for sentence case everywhere, headings and buttons included (read 2026-12-09).
- **A video when Hoard leaves the screen.** The model said only that a sound keeps
  playing in the background while its viewer is the open screen. Pausing a video was
  recommended, as the smaller thing to build.
- **Turning a video.** The model said turning the phone turns the video. Following the
  phone and nothing more was recommended, since Android offers its own turn button
  when auto-rotate is off.

## Decision

The owner chose, on 2026-12-09:

- Android's copy is in sentence case. The same sentence keeps the same words in both
  apps and differs in its capitals, and in the ellipsis GNOME puts on a label that
  opens a dialog, which Material does not use.
- A video's sound keeps playing with the screen off or the app in the background, on
  the same terms as a sound: while its viewer is the open screen, with Android's media
  controls, and no longer.
- A video's controls have a button that turns the screen onto its side and back
  without turning the phone.

## Consequences

- The strings catalog needs a way to hold one text in two forms. It is open
  in [strings.md](../design/strings.md#open) and belongs to the first M2 slice that
  writes a label both apps share.
- The media session and its service hold the player for a video as well as a sound,
  and a video goes on with no surface to draw on. What that looks like on return is to
  be seen on a phone.
- The turn button is absent where Android ignores an app's request to turn: in a
  window that shares the screen and on a display whose smallest width is 600 dp or
  more.
- Settled in the same slice without changing what the interaction model said, and
  recorded in [android-screens.md](../design/android-screens.md), not here: wide
  windows (a rail, a docked search, cards in place of sheets, a details pane), four
  tile sizes, dynamic colour, where Android's local-network prompt appears, and the
  page for a phone its library no longer accepts.
