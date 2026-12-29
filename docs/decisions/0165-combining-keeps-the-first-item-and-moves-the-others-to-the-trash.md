# 0165: Combining keeps the first item and moves the others to the Trash

- Date: 2026-12-28
- Status: Accepted

## Context

Combining a selection into one item has to say what becomes of the items combined
away, which carry titles, descriptions, field values and tags of their own. Every
action of a selection that destroys nothing has an Undo ([decision
0112](0112-every-action-of-a-selection-that-destroys-nothing-has-an-undo.md)). A blob
is held once however many versions refer to it.

## Decision

The owner chose the recommended option on 2026-12-28: the first selected item, in
the grid's order, stays and gains copies of the others' pages, their tags and their
places in collections. The others move to the Trash as they were, their files shared
with the item that stayed. Combining acts at once, with a toast and Undo.

Over the others ceasing to exist once their pages had moved, behind a question and
with no Undo, a split being the only way back.

## Consequences

- Combining destroys nothing: an Undo is exact, and after it is gone the Trash still
  holds each item with everything it had.
- The Trash fills with items whose files also show in a combined item, until an
  admin empties it. Restoring one puts the same files in two items.
- The item that stays keeps its own title and fields; nothing merges them.
- In the GNOME app Combine is an entry of More Actions with a key, Ctrl+J, and no
  button of its own (the owner, 2026-12-28; over a button in the action bar, and
  over no key). Attachments stay with the items they belong to, but for a page's
  subtitles and cover, which [0174](0174-subtitles-and-a-cover-belong-to-a-page.md)
  copies with the page.
- The library must copy pages and answer what it added, so that Undo takes out
  exactly that.
