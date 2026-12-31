# Search, browsing and viewing

## Query language

One language with one grammar is used everywhere: the search bar,
smart collections and the API. Its lexer, parser and syntax tree live in the
`hoard-query` crate, used by the server (to run queries) and by the core (to edit them).

The style is terse:

```
cat -dog (rating:>=4 or kind:video) added:>2026-01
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
expected at the cursor. Autocomplete is built on that. An error
carries a typed reason, and an unfinished query (a quote not closed, a key with no value
yet) is told apart from a wrong one, because an app waits for the first and marks the
second ([interaction.md](interaction.md#search); the rule is under [Errors](#errors)).

**Sorting is not part of the language** (owner's choice, 2026-12-08). A sort travels
beside the query as its own value, in the API, in links and in a smart collection: by
any field, ascending or descending, or random with a seed. It is written `<key>:asc` or
`<key>:desc` for any field, built-in or custom (its key compared ignoring case),
`random:<seed>` (a seed from 0 to 4294967295), `collection` for a regular collection's
own order, or `trashed:asc` or `trashed:desc` in the Trash; items with no value for the
key sort last either way, and ties are broken by the item's ID in the same direction
(owner's choice, 2026-12-09). The keywords `is`, `in` and `text` are not fields and
cannot be sorted by. The sort a grid answers with spells its key as the library does. It
is never parsed with the query, so it cannot be taken for a filter. The form is
`hoard_api::Sort` ([server.md](server.md#grids)). `random` and `trashed` before a colon
are always the
sort's own words, so no field may be keyed either
([data-model.md](data-model.md#fields)); `collection:asc` is a field's sort.

Sorting, the owner's choices of 2026-12-09 ([decision 0042](../decisions/0042-one-sort-form-beside-the-query.md)):

- **Every place offers every sort**: every field, built-in or custom, and random, in
  All, the Inbox, a tag, a collection, the Trash and every search. A regular collection
  adds `collection`, its own order; the Trash adds `trashed`, when an item was trashed,
  which is its default. A search offers neither, but a search in the Trash, which
  offers `trashed` and starts with it (M3, designed).
- **Text sorts ignoring case, with numbers as numbers**: "Part 2" before "Part 10",
  "apple" beside "Apple".
- **A single choice sorts in the order its choices were given**, not by name.

The orchestrator's, approved by the owner: a kind sorts by its
name, yes/no puts no before yes, and a user sorts by name. A smart collection's saved
sort is checked when it is given and follows its field's key when that is renamed; one
whose field was deleted since falls back to
`added:desc`.

### Grammar

```
query   = or?                     an empty query matches everything
or      = and ( "or" and )*
and     = unary+                  terms side by side
unary   = "-" unary | primary     whitespace may follow the "-"
primary = "(" or ")" | field | tag
tag     = WORD | STRING
field   = KEY ":" OP? ( VALUE | STRING )      no whitespace inside
OP      = ">" | ">=" | "<" | "<="
```

Lexical rules (owner's choices, 2026-12-08):

- Whitespace (any Unicode whitespace), `(`, `)` and `"` end a word. Everything else is a
  word character. A name containing one of them is quoted: `"saber_(fate)"`.
- A `-` at the start of a word, or standing alone, is negation: `-cat` and `- cat` are
  the same query ([decision 0022](../decisions/0022-whitespace-may-follow-a-negation.md)).
  Anywhere else it belongs to the word: `sci-fi`, `2026-01`, `rating:-1`.
- **A word with a colon is always a field.** The first `:` splits key from value; later
  colons belong to the value (`source:https://a.b/c`). The parser knows no schema, so
  `nier:automata` is the field `nier`; a tag with a colon is quoted.
- Right after the colon, `>=`, `<=`, `>` or `<` is an operator and the rest of the word
  is the value. There are no other operators. A quoted value is never an operator:
  `title:">x"` is the text `>x`.
- `or`, in any case, is the only reserved word. `"or"` is a tag; `or:x` is a field.
- A string runs from `"` to the next unescaped `"`. Inside it, `\"` is a quote and `\\`
  a backslash; a backslash before anything else stands for itself. Outside a string a
  backslash is an ordinary character.
- Groups and negations together nest at most 32 deep.

Parentheses leave no node in the tree: they show in its shape, and a node's span covers
the outermost parentheses around it, so a chip's text can be replaced whole. A value is
raw text to the parser; reading it as a number, date, size or duration, and any range or
list syntax inside it, is validation's.

An empty quoted tag, `""`, is not an error. The tree keeps it, and running the query
drops it as if it were absent: an `or` with one side absent is the other side, the
negation of an absent term is absent, and a query of absent terms matches everything.
Validation may point it out but never refuses the query for it
([decision 0025](../decisions/0025-an-empty-quoted-tag-is-dropped.md)). An empty quoted
value means "has no value": `title:""` finds items with no title, `-title:""` those with
one ([Values](#values)).

### Errors

Every input gives tokens that tile it, a tree and a list of errors; nothing is
refused. A missing operand is a `Missing` node in the tree, whose span is empty, or
covers the parentheses around it, as in `()`. Spans and the cursor are
byte offsets into the UTF-8 text; the core converts them for a platform that counts
otherwise. The errors are typed codes, and their copy is in the
[strings catalog](strings.md):

| Error | Where it points |
|---|---|
| Unterminated string | From the `"` to the end |
| Missing operand: after `-`, on either side of `or`, inside `()` | An empty span where the operand was expected: at the token that ended it, or at the end |
| Missing key: `:value` | An empty span at the colon |
| Missing value: `key:`, `key:>` | An empty span after the colon or operator |
| Unclosed group | The `(` |
| Unexpected `)` | The `)`, which is skipped |
| Nested too deep | The first `(` or `-` past the limit, reported once; those past it are treated as absent and their `)` consumed silently |

Each error also says whether the query is **unfinished** there rather than wrong:
whether typing on at the end of the text could clear it. An app waits on an unfinished
error and marks a wrong one. An unterminated string and an unclosed group are always
unfinished. A missing operand or value is unfinished at the very end of the text
(`cat or`, `k:`), and so is a missing operand before an `or` that ends the text, since
it may still become a word (`or` alone may be `orange` half-typed). Every other error is
wrong: a missing key, an unexpected `)`, nesting too deep, and a missing operand or
value with text after it (`or cat`, `k: v`).

### At the cursor

What may be typed at a cursor depends only on the text before it, except inside an
operator or an escape (below). The answer is a set,
drawn from: a tag, a key, an operator, a value of key *k*, `or`, `-`, `(` and `)`; with
the text typed so far of the thing being edited (unescaped inside quotes), its span, and
the span of the whole token at that position in the full text, which a suggestion
replaces.

- Between terms: a tag, a key, `-` and `(` while the nesting limit allows them; `or`
  after a complete operand; `)` after a complete operand inside a group.
- In a word: a tag or a key, and `or` while the word may still become it after a
  complete operand.
- Right after `key:`: an operator or a value of *key*. After an operator, or in a value:
  a value of *key*.
- In a quoted name: a tag; in a quoted value: a value of *key*.
- Inside an operator (`rating:>|=4`): an operator or a value of *key*. What is being
  edited starts at the operator, the text typed so far is the operator's part before the
  cursor, and the token to replace is the operator with the value after it (`>=4`).
- Between a backslash and the `"` or `\` it escapes: as before the backslash, so half an
  escape is never part of the text typed so far.

The set agrees with the parser: replacing what is being typed with any of its members
adds no error from that point on, and between terms an `or` or `)` it leaves out would
add one. Turning "a tag" or "a value of `rating`" into suggestions needs the schema and
the library, and is the core's.

A tag is suggested when its name or an alias, or any word in it, starts with what is
typed, ignoring case as names are compared, and ignoring accents (owner's choice,
2026-12-28, issue #215): `pand` finds `panda` and `red_panda`, not
`spandex`. A word starts at the beginning or after a character that is not a letter or
digit. An exact name comes first, a name's start before a later word's, a name before
an alias, a match with the accents as typed before one without, then the tags that more
items carry themselves (whatever is beneath a tag and
whatever state the items are in, so the order need not follow the counts shown), then by
name (owner's choice, 2026-12-09). The server does the lookup (`GET
/api/tags/suggestions`,
[server.md](server.md#tags)); a tag's replacement is its name, never the alias, quoted
by the canonical rules below, and always quoted where the word being replaced was.
A word that a colon follows in the text is a key, wherever the cursor is in it: only keys
are suggested for it, and a key's replacement takes in the colon (`rat|ing:4` becomes
`rating:4`). In an unclosed quote a suggestion replaces from the opening quote to the
cursor, not the rest of the query. A typed word over 128 characters is asked about too:
the server refuses it, and no tag is suggested.
The core also suggests keys: the built-in keys, the keywords and every custom field's
key that starts with what is typed, after the tags; a key's replacement ends in its
colon. It suggests no value, operator, `or`, `-` or parenthesis yet, and nothing where
nothing is typed. Its spans and cursors are in the text unit the app
chose ([core.md](core.md#bindings)).

#### Values that are suggested

Designed by `design-gnome-search-building` on 2026-12-28 (issue #101), and **not
built**. A value of key *k* is suggested where the library knows every value *k*
takes:

| Key | Its values | From |
|---|---|---|
| `is` | `inbox`, `sensitive`, `untagged` | The language |
| `kind` | The kinds | The language |
| A yes/no field | `yes`, `no` | The language |
| A single-choice field | Its choices, in the order given | The fields the core holds |
| `added_by`, `changed_by` | The names of the users who have added or changed an item | The library ([server.md](server.md#search)) |
| `in` | The regular collections, each by its path | The tree of collections the core holds |

- A value is suggested when it, or a word in it, starts with what is typed, ignoring
  case, as a tag is; for `in`, when any level of the path does, and once a `/` is
  typed, when the path's levels are those typed and its next level starts with what
  follows the last `/`. With nothing typed yet every value is, up to the limit.
- The order is the order above gives (the language's, the choices', by name for
  users, by path for collections), an exact match first, then a start of the value
  before a start of a later word.
- A replacement is the value, quoted by the canonical rules, and replaces the token
  at the cursor. The canonical rules gain one case with this: a value that holds a
  comma or `..` is quoted, since bare it reads as a list or a range; the printer
  quotes it wherever it prints a value, a saved query's `in:` path included.
- In a list (`a,b`) a replacement is the one element at the cursor. Values the list
  holds already are not suggested, nor are values that need quotes: a quoted value
  is never an element of a list.
- Nothing is suggested for dates, numbers, sizes, durations and text, nor after a
  comparison: those values are not a set.

### Canonical text

Text is canonical when terms are joined by one space, alternatives by ` or `, negation
is `-` touching its operand, parentheses are written only where leaving them out would
change the tree (an `or` inside a term list or a negation, a term list inside a
negation, and a list of the same kind inside another), and a name or value is quoted
by these rules. A tag is quoted when it is empty, starts with `-`, is `or` in any case,
or holds whitespace, `(`, `)`, `"` or `:`; a value when it is empty, starts with `>`,
`<` or `=`, or holds whitespace, `(`, `)` or `"` (a leading `=` is quoted even where no
operator precedes it, which keeps the rule independent of the operator). Inside quotes
every `"` and `\` is escaped. A key is never quoted, so a field's key must be one the
language can write ([data-model.md](data-model.md#fields)).

A tree built in code, by a smart collection or a builder if one is made, reads back from its
canonical text as the same tree when it has no missing parts, only valid keys, at least
two terms in every list, and nests no deeper than the limit.

### The line with validation

The `hoard-query` crate is syntax only: lexer, parser, tree, canonical printer and the
cursor query. It is given no schema. Before a query runs, the server validates it
against the schema (`search::validate`, [server.md](server.md#search)): which keys exist, which tags and aliases a name resolves to
(without regard to case), how each value reads for its key's type, whether a comparison
fits that type, and the vocabularies of keys such as `is` and `in`. The core's query
editing checks syntax only; the library's mistakes come back with a search's answer.

**Keys** (owner's choice, 2026-12-09): the built-in fields' keys
([data-model.md](data-model.md#fields)): `title`, `description`, `artist`, `album`,
`source`, `rating`, `date`, `added`, `added_by`, `changed`, `changed_by`, `kind`, `type`, `size`,
`width`, `height`, `duration`, `pages`; the keywords `text` (full-text over title,
description, artist, album and custom text fields), `in` (a collection) and `is` (`inbox`,
`sensitive`, `untagged`); and every custom field by its key. Keys are compared ignoring
case, as field keys are. No key reaches the Trash: it is searched as a place
([decision 0156](../decisions/0156-the-trash-is-searched-as-a-place.md)). How each
reads its value is under [Values](#values).

Validation runs on the server (owner's choice, 2026-12-09): a search answers its results,
or every mistake in the query with its span, its typed reason and whether it is
unfinished, syntax errors included. The core checks syntax alone, with the shared
parser, as it is typed. A bare word that is no tag's name or alias is a mistake, "no
such tag", marked like any other (owner's choice, 2026-12-09).

A query is at most 4096 bytes, and the time zone offset is from -1080 to 1080 minutes;
past either, the request is refused. The core marks an over-long query as a mistake
over the whole text.

The reasons a query is a mistake are the syntax errors above and these, which only
validation finds: an unknown key; no such tag, collection, user or choice; a smart
collection named by `in:`; a value that does not read for its key; a comparison, range
or list where the key does not take one (a list or range of `text:`, a range of an
unordered key); a `text:` word with no letter or digit (`text:---`; `text:c++` searches
the prefix `c`); and an empty quoted value where none is allowed (`text:""`, `is:""`,
`in:""`, `kind:""`, `pages:""`, `added:""` and `changed:""`, which every item has a value
for, or one after an operator).

### Values

The owner's choices of 2026-12-09:

- **Text** (`title`, `description`, `artist`, `album`, `source`, `type`, and custom text and URL
  fields): `key:value` matches a value that contains it, ignoring case and normal form,
  and keeping the spaces around the value: `title:" cat"` finds "the cat" and not
  "bobcat" (owner's choice, 2026-12-11); a value of only spaces, `title:" "`, matches
  every title that holds that space. `text:` is the
  full-text key instead: it matches words that start with each word given, all of them,
  ignoring case and accents, over the title, description, artist, album and custom text fields
  (`text:pand` finds "Red Panda").
- **Dates** (`date`, `added`, `changed`, custom dates) are ISO prefixes, each naming a
  span: `2026`, `2026-01`, `2026-01-15`. `added:2026-01` is within that month,
  `added:>2026-01` after it, `added:>=2026-01` from its start, `added:<2026-01` before
  it, `added:<=2026-01` up to its end. They are read in the time zone the app sends
  with the query, as an offset from UTC; in UTC when none is sent.
- **Sizes** take `B`, `KB`, `MB`, `GB` and `TB`, powers of 1000, ignoring case; a bare
  number is bytes. **Durations** are `90s`, `5m`, `1h30m`, `1:30` or `1:02:03`; a bare
  number is seconds. Each names a span by the precision written, as a date does
  (orchestrator's choice, approved by the owner, 2026-12-09): `10MB` is from 10,000,000
  bytes up to 11,000,000, `1.5GB` from 1.5 GB up to 1.6 GB, `5m` from 300 seconds up to
  360, `1:30` from 90 up to 91. An item's size, like its kind, media type, width, height
  and duration, is its first page's default version's.
- **Numbers** (`rating`, `width`, `height`, `pages`, custom numbers) name themselves.
  The built-in ones read whole numbers; a custom number may have decimals.
  **Yes/no** fields read `yes` and `no`; `added_by` and `changed_by` a user's name; a
  single choice one of its choices' names; `kind` one of its kinds; all ignoring case (a
  user's name, ASCII case only).
  A comparison fits only the keys with an order: dates, sizes, durations and numbers.
- **Ranges and lists.** `a..b` is from `a` to `b`, both included, and either end may be
  left open (`size:..10MB`); `a,b` is any of them, and each may be a range of a key with
  an order (`rating:1,4..`). A comparison takes neither. A text value holding a comma or
  `..` is quoted; a quoted value is never a range or list.
- **No value.** An empty quoted value, `key:""`, matches items with no value for the
  key; `-key:""`, those with one.
- **`in:`** names a collection by its path from the top level, levels separated by `/`:
  `in:Reference/Anatomy`. It matches the items in that collection or any beneath it. A
  smart collection cannot be named. A
  collection's name therefore may not contain `/`
  ([data-model.md](data-model.md#collections)). Renaming or moving a collection breaks a
  saved query that names it, which then reports the mistake (accepted).
- **The snapshot** of a search is the newest added date among its results at the first
  read; later ranges leave out items added after it, whatever the order. A search in
  the Trash (M3, designed) is bounded as the Trash is, by when an item was trashed.

### Text and chips

The text form is canonical, and it is the only form the apps have. A chips builder,
a second view of the same query, is not scheduled
([decision 0154](../decisions/0154-the-chips-builder-is-not-scheduled.md), issue
#400); it would produce the same query and re-render the canonical text.

### Addressable

A search is state that can be linked to, navigated back to, and saved. Saving creates a
collection ([data-model.md](data-model.md#collections)).

## Browsing

How a person moves through these views is in [interaction.md](interaction.md).

- **All**, the **Inbox**, the **Trash** and every search result are flat grids. All
  holds every item that is not in the Trash, the Inbox's items included. No grid or
  search holds an item that is still processing ([decision
  0057](../decisions/0057-an-item-appears-once-its-thumbnails-are-made.md)), or a
  sensitive one for someone who does not see them ([auth.md](auth.md)).
- A collection or a tag is hierarchical: opening one shows its children as folder
  tiles, followed by the items directly inside it.
- A search has a scope beside its query: the place it was started in and everything
  beneath it, or the whole library. The server has no scope for a smart collection: a
  search in one runs as `(saved) (typed)` over the whole library, and a mistake in the
  saved part fails the grid, not the text ([decision
  0052](../decisions/0052-a-smart-collections-search-combines-its-query.md)). While the
  text is unfinished or wrong, the grid keeps the last good result.
- A grid starts newest added first in All, the Inbox, tags and searches; in its own
  order in a regular collection; in its saved sort in a smart collection; most
  recently trashed first in the Trash, and in a search there (M3). The order chosen is remembered per place on each
  device; one chosen while searching lasts for that search.
- A tile is a square. A picture is shown whole inside it as far as 2:1 either way; a
  longer one is cut to 2:1 from its middle.
- A grid's contents are fetched by position: the client asks for a range by offset and
  limit and learns the total count, so it can size the grid and load any range directly
  when the user jumps or drags the scrollbar
  ([decision 0014](../decisions/0014-grid-fetched-by-position.md)). Previous and
  next in a viewer work across the whole result by position, loading ranges as needed.
- Grids are virtualized and must stay smooth at the full library size.

A place's children (folder tiles) are fetched by position on their own and counted apart
from its items, so the items' positions and total never include folder tiles; the
interaction model already shows them before the items and counts them apart. Whether a
grid keeps its place when items arrive is settled by its snapshot
([server.md](server.md#grids)); a client that reloads sends none and starts from the
library as it is. A tag's children are `GET /api/tags?parent=` (snapshot: the greatest
tag ID), and its items `GET /api/tags/{id}/items`, those carrying that tag itself; a
tag's tile counts
everything a search for the tag finds, the items carrying it or any tag beneath it, each
once and as the caller sees them ([server.md](server.md#tags)). A collection's children
are `GET /api/collections?parent=`, in its manual order (snapshot: the greatest
collection ID), and its items `GET /api/collections/{id}/items`, those in that regular
collection itself, in its own order by default; a regular collection's tile counts the
items in it and in every
collection beneath it, each once and as the caller sees them. A search is `GET
/api/search` ([server.md](server.md#search)), and a smart collection's items and tile
count are its query's matches as the caller sees them
([server.md](server.md#collections)).

## Selection and bulk operations

Any grid supports multi-selection. A selection can have tags added or removed, be added
to or removed from collections, have a field set, be marked triaged, be marked
sensitive, be combined into one item, be moved to the Trash, or be played as a
slideshow.

A selection is made of items, not of positions: a set of item IDs, or everything in a
result less a set of item IDs, which is what Select All makes. It survives a reload and
a new order of the same result, and ends with a new search and with leaving the place
([decision 0108](../decisions/0108-a-selection-is-made-of-items.md)). The core's grid
holds it, for every app
([decision 0109](../decisions/0109-the-cores-grid-holds-the-selection.md)). A change
of state over a selection is one request to the library and one write, all or none;
deleting a selection for good is a job
([decision 0110](../decisions/0110-a-change-over-many-items-is-one-request-and-one-write.md)).
The library answers which items it changed, and Undo reverses exactly those
([decision 0111](../decisions/0111-the-library-answers-what-it-changed-and-undo-reverses-exactly-that.md)).

Designed by `design-gnome-selection` and not built. The rules the apps share are in
[interaction.md](interaction.md), the GNOME app's screens in
[gnome-screens.md](gnome-screens.md), what the library is asked in
[server.md](server.md) and the core's state in [core.md](core.md). Tags and field
values over a selection are designed too
([interaction.md](interaction.md#edits-over-a-selection)), and so are filing into
collections and taking out of them ([interaction.md](interaction.md#collections)),
and combining into one item ([interaction.md](interaction.md#combining)); and playing
one as a slideshow ([interaction.md](interaction.md#a-slideshow)).

## Tagging ergonomics

Carried forward from wtag as requirements:

- Autocomplete against existing tags and aliases by the start of any word
  ([At the cursor](#at-the-cursor)); an unknown name creates the tag.
- Every edit saves itself.
- Keyboard previous and next while the tag editor stays open.
- The full-screen viewer is reachable from the editor and shares its position.

## Viewing

- Full-screen viewer for every kind: zoom and pan for images, a player with
  seeking for video and audio, a paged viewer for multi-page items.
- A version switcher when a page has alternates; attachments such as subtitles are
  offered by the player.
- The viewer shows the default version of a page, which is always a file in the
  [set](server.md#formats) that every client shows or plays; nothing is transcoded
  while it plays. A page's [original](data-model.md#items-and-their-files), the file as
  it was added before the server converted it, is not a version to switch to: the
  item's menu hands it to another app.

## Image edits

A still picture is turned, flipped, straightened and cropped in an editor
([interaction.md](interaction.md#editing-a-picture), designed on 2026-12-28 and not
built). The client sends the edit's description; the server makes a new version of
the page from it, in the format a conversion would give it
([server.md](server.md#editing-a-picture)), and makes it the default. The version it was made from stays.

## Slideshows

A slideshow is a thing of its own
([decision 0186](../decisions/0186-a-slideshow-is-a-thing-of-its-own.md)). None of it
is built.

- A place, a search's result or a selection can be played at once, unsaved, and so
  can a collection from its menu and the grid a viewer steps through. How it plays is
  designed ([interaction.md](interaction.md#a-slideshow), 2026-12-29; the GNOME app's
  screens in [gnome-screens.md](gnome-screens.md#a-slideshow)): on a page of its own,
  every page of every item a slide.
- A slideshow that is wanted again is saved on purpose. A **saved slideshow** has its
  own entry in a list of slideshows in the sidebar, which is flat: slideshows have no
  hierarchy. A saved slideshow holds its sources, its layout, its order, its transition
  and its soundtrack. A collection remembers nothing of a slideshow. It is the
  library's, its source is a reference to a place, a tag, a collection or a search,
  and it is saved from a show that plays
  ([data-model.md](data-model.md#slideshows),
  [interaction.md](interaction.md#a-saved-slideshow), designed 2026-12-29).
- A **layout** is one view, or tiled views made by splitting a view in two as often
  as wanted, with overlay layers over one view or over the whole, each at an opacity
  of its own; eight views at most. Each view plays a source of its own, in its own
  order and time, and every view may be heard. It is made and changed while the
  slideshow plays ([data-model.md](data-model.md#slideshows),
  [interaction.md](interaction.md#a-layout), designed 2026-12-29). Slideshows of one
  view are built first.
- Settings: the interval; the order, which for an unsaved slideshow is its source's
  or shuffled, and for a saved one may be a sort of its own; whether it repeats; the
  transition (none, crossfade or slide); whether item sound plays; the longest a
  video or a sound may play; the soundtrack.
- The soundtrack is a collection of the library, regular or smart, whose sounds play
  in its order.
- Timing: still pictures use the interval, and each page of an item of several pages
  is a slide. Videos and sounds play to the end before advancing, or to the limit set.
  Animations loop until at least the interval has passed.
- While a video's or a sound's own sound is heard, the soundtrack ducks, then comes
  back up.
