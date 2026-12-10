# 0048: Media is addressed by its item and its blob

- Date: 2026-12-09
- Status: Accepted

## Context

Planning `media-serving`, an item's files and thumbnails needed addresses that the
apps' image and video loaders fetch directly with the device token, through the same
check as the item itself (`view`, the sensitive filter, the Trash for `triage`). Three
shapes were weighed:

- by the item alone (`/api/items/{id}/thumbnails/256`, `/api/items/{id}/pages/0/...`):
  nothing new in the grid, but the bytes at an address change when a page's default
  version does (rotate and crop, M3), so a cached copy can be stale;
- by the blob alone (`/api/blobs/{blob}`): one address for bytes several items share,
  but allowing it needs a check across every version and attachment that refers to the
  blob, a new query unlike every other item check;
- by both (`/api/items/{id}/files/{blob}`).

## Decision

Owner's choice, 2026-12-09, as recommended: an item's file is
`/api/items/{id}/files/{blob}` and its thumbnail
`/api/items/{id}/files/{blob}/thumbnails/{256|512}`, checked as `GET /api/items/{id}`
is, and only for a blob the item refers to. A grid item names its thumbnail's blob as
`file`. A thumbnail not made yet answers 404; the grid does not say whether one exists.

## Consequences

- The bytes at an address never change, so they are served as `immutable` with the blob
  as the ETag, and clients need no revalidation; conditional requests were left out.
- Authorization stays the item's one check (`items::file`); a blob shared by two items
  is fetched and cached once per item.
- Clients build a thumbnail's address from the item's ID and `file`; a default version
  that changes gives a new address, not new bytes at an old one.
- A tile asks for a thumbnail that may not exist yet and gets 404 until the job has made
  it; `items_changed` says when to ask again. An audio file without cover art always
  answers 404.
