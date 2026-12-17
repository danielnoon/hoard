# 0072: A decoder that fails on a file says so

- Date: 2026-12-16
- Status: Accepted

## Context

Media3 reports `ERROR_CODE_DECODING_FAILED` when a decoder the device has fails on a file
(on the emulator, its H.264 and VP8 decoders; on the owner's phone, VP9 Profile 1, RGB
4:4:4). The viewer read it as the stream's error: "Couldn't load this item" with Try again.
Trying again fails the same way, and the title blames the library when the device is at fault.

## Decision

A decoding failure is the "Can't play this video" (or sound) page, with the body "This device
couldn’t decode its {format}" ("This device couldn’t decode it" when the format is not
known) and Open in another app, and no Try again (owner, 2026-12-16). Other decoder errors
keep their body ("It uses {format}, which this device has no decoder for"). Every other
error code, including `ERROR_CODE_DECODING_RESOURCES_RECLAIMED`, stays the stream's.

## Consequences

A file that fails to decode is not retried. The failure is kept for the item: closing the
viewer and opening the item from the grid again plays it anew, but swiping away and back
shows the page again. Trying another decoder for the file is #246.

Under [decision 0071](0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md) the library converts a file outside the set, such as a 4:4:4 VP9, into one Android decodes, so this page is for a damaged file or one too heavy for the device, not for a format the device lacks.
