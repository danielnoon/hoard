# 0135: A new item of several files is made of the files that are fine

- Date: 2026-12-28
- Status: Accepted

## Context

As built in M2, files added as the pages of one item were refused together when the
library refused one of them. No app offered adding as one item yet. With [decision
0134](0134-a-page-joins-its-item-once-it-is-ready.md) pages added later join one by
one, so the same files would fare differently by the way they were added.

## Decision

The owner chose the recommended option on 2026-12-28: the item is made of the pages
that are fine, in their order; each refused file's row says why; only when every
file is refused is there no item. This changes built server behaviour, which a build
slice carries out.

Over keeping the files refused together, so that an item never appears with a page
missing.

## Consequences

- One damaged file among two hundred does not throw the others away. The item can
  appear with a page missing, which the upload list says, and the page is added and
  put in place afterwards.
- The library refuses a page by itself and tells the client which.
- `data-model.md` and `server.md` say what is built until the slice lands.
