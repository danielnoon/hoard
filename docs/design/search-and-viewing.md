# Search, browsing and viewing

## Query language

One language with one grammar is used everywhere: the search bar, the chips builder,
smart collections and the API. Its lexer, parser and syntax tree live in the
`hoard-query` crate, used by the server (to run queries) and by the core (to edit them).

The style is terse:

```
cat -dog (rating:>=4 or type:video) added:>2026-01
```

- Whitespace between terms means AND.
- A leading `-` means NOT.
- `or` joins alternatives; parentheses group.
- A bare word is a tag, matched by name or alias, and matches items carrying that tag or
  any descendant of it.
- `key:value` addresses a field, with comparisons (`>`, `>=`, `<`, `<=`) where the type
  allows.
- Quotes allow spaces: `"red panda"`.

The parser is hand-written. For any input, including half-typed queries, it returns a
tolerant syntax tree with source spans, precise error positions, and the set of things
expected at the cursor. Autocomplete and the chips view are built on that. An error
carries a typed reason, and an unfinished query (a quote not closed, a key with no value
yet) is told apart from a wrong one, because an app waits for the first and marks the
second ([interaction.md](interaction.md#search)).

Sort keys and field names are validated against the schema before a query runs.

**Proposed keys:** `type`, `rating`, `added`, `created`, `title`, `text` (full-text over
title, description and text fields), `in` (a collection), `is` (`inbox`, `sensitive`,
`untagged`), `pages`, `duration`, `size`, plus every custom field by its key.
**Proposed sorting:** chosen outside the query text, by any field, ascending or
descending, plus random with a seed.

The proposed keys and the [proposed built-in fields](data-model.md#fields) do not use the
same names yet (`type` for kind, `created` for the content date, `pages` for the page
count), and no key reaches the Trash. The fields are settled first; the keys are then
named to agree with them.

### Text and chips

The text form is canonical. The chips builder produces the same query and re-renders the
canonical text. A view of a query can be switched between the two at any time.

### Addressable

A search is state that can be linked to, navigated back to, and saved. Saving creates a
collection ([data-model.md](data-model.md#collections)).

## Browsing

How a person moves through these views is in [interaction.md](interaction.md).

- **All**, the **Inbox**, the **Trash** and every search result are flat grids. All
  holds every item that is not in the Trash, the Inbox's items included.
- A collection or a tag is hierarchical: opening one shows its children as folder
  tiles, followed by the items directly inside it.
- A search has a scope beside its query: the place it was started in and everything
  beneath it, or the whole library.
- A grid starts newest added first in All, the Inbox, tags and searches; in its own
  order in a regular collection; in its saved sort in a smart collection; most
  recently trashed first in the Trash. The order chosen is remembered per place on
  each device.
- A tile is a square. A picture is shown whole inside it as far as 2:1 either way; a
  longer one is cut to 2:1 from its middle.
- A grid's contents are fetched by position: the client asks for a range by offset and
  limit and learns the total count, so it can size the grid and load any range directly
  when the user jumps or drags the scrollbar
  ([decision 0014](../decisions/0014-grid-fetched-by-position.md)). Previous and
  next in a viewer work across the whole result by position, loading ranges as needed.
- Grids are virtualized and must stay smooth at the full library size.

**Open:** how a hierarchical view's folder tiles sit among the positions and the total
count of a grid fetched by position. The interaction model shows them before the items
and counts them apart.

## Selection and bulk operations

Any grid supports multi-selection. A selection can have tags added or removed, be added
to or removed from collections, have a field set, be marked triaged, be marked
sensitive, be combined into one item, be moved to the Trash, or be played as a
slideshow.

**Open:** who owns a selection, how a large one is named to the server for a bulk
operation, and how it follows a result that changes ([gnome.md](gnome.md#grid)).

## Tagging ergonomics

Carried forward from wtag as requirements:

- Fuzzy autocomplete against existing tags and aliases; an unknown name creates the tag.
- Every edit saves itself.
- Keyboard previous and next while the tag editor stays open.
- The full-screen viewer is reachable from the editor and shares its position.

## Viewing

- Full-screen viewer for every first-class kind: zoom and pan for images, a player with
  seeking for video and audio, a paged viewer for multi-page items.
- A version switcher when a page has alternates; attachments such as subtitles are
  offered by the player.
- Originals are played directly. If a device cannot decode a file, the viewer says so.

## Image edits

Rotate and crop. The client sends the parameters; the server produces a new version of
the page from the original and makes it the default. The original version stays.

## Slideshows

- Any view can be played: a search result, a collection, a selection.
- Settings: interval, order (including shuffle), transition, soundtrack, whether item
  audio plays.
- A collection can remember its settings. There is one global default otherwise.
- The soundtrack is a collection of audio items from the library.
- Timing: still images and multi-page items use the interval. Videos and audio items
  play to the end before advancing, with an optional cap. Short animations loop until at
  least the interval has passed.
- When a video with sound plays, the soundtrack ducks or pauses, then resumes.
