# 0138: Attached subtitles play

- Date: 2026-12-28
- Status: Accepted

## Context

A video's player lists the subtitle tracks its file carries. Subtitles kept as
separate files are common, and attaching one that then does nothing would make
attachments storage only.

## Decision

The owner chose the recommended option on 2026-12-28: subtitles attached by hand show
in the player's Subtitles menu after the file's own tracks, for SubRip, WebVTT and
ASS. The library reads them and serves each as a track. Other formats are kept as
plain attachments.

Over attachments that are only kept and handed to other apps.

## Consequences

- The library parses subtitle files and serves them as WebVTT; an ASS file plays as
  its text and times, without its styles.
- A subtitles file the library cannot read stays an attachment, and its row says it
  cannot be played.
- Each player must take a track from a second address beside the file it plays.
