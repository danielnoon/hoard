# 0045: A photo's date without a zone is read in the uploading client's zone

- Date: 2026-12-09
- Status: Accepted

## Context

A photo's EXIF date (`DateTimeOriginal`) is a local time with no zone unless the camera
also wrote `OffsetTimeOriginal`, which many do not. The content date is a moment in
milliseconds since the epoch, UTC, like every time in Hoard
([decision 0041](0041-a-custom-date-is-a-moment.md)), so the probe has to pick a zone.
Planning `probe-and-metadata`, the orchestrator recommended the server's local zone,
on the reasoning that the server runs on the owner's machine.

## Decision

Owner's choice, 2026-12-09, against the recommendation: the server is not meant to run
only on the owner's own machine, so its zone says nothing about the photos. The client
that commits an upload names its time zone (an IANA name such as `Europe/Berlin`) in the
commit, and the probe reads a zoneless EXIF date in that zone as of the photo's own date,
with jiff and the system's zone database. A date with an offset uses its offset. A commit
that names no zone has its zoneless dates read as UTC.

## Consequences

- A summer photo uploaded in winter gets the right offset, since the zone's rules are
  applied for the photo's date, not the upload's.
- Photos taken while travelling are still read in the home zone of the device that
  uploads them, as with any zoneless camera clock.
- The server needs a zone database: the system's (`/usr/share/zoneinfo`), which the
  development container has; the Flatpak runtime and a standalone server's host must
  too. Not yet observed in the Flatpak.
- Every client sends its zone with a commit; `core-uploads` does so for the apps.
