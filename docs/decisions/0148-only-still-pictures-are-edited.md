# 0148: Only still pictures are edited

- Date: 2026-12-28
- Status: Accepted

## Context

A video filmed sideways is as common as a sideways photo, and turning it is a
conversion of the whole file.

## Decision

The owner chose the recommended option on 2026-12-28: the editor is for still
pictures. An animation, a video and a sound have none.

Over quarter turns for a video as well, made by the server as a new version with its
own progress.

## Consequences

- The library makes an edit within the request that asks for it, with no job.
- A sideways video stays sideways until another design takes it up.
