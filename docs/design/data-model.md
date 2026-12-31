# Data model

Words in bold are defined in the [glossary](overview.md#glossary).

## Items and their files

An **item** is the unit of organization, and it is media: a picture, an animation, a
video or a sound. Its content is an ordered list of **pages**. Each page has one or more
**versions**, exactly one of which is the default; one of the others may be the page's
**original**. An item also has zero or more **attachments**.

```
Item
├── pages (ordered)
│   └── Page
│       └── versions (one default; at most one original)
│           └── Version ──▶ Blob
└── attachments
    └── Attachment (subtitles | cover | lyrics | notes | other) ──▶ Blob
        (designed, not built: subtitles and a cover name the page they are for)
```

- A typical item has one page with one version.
- **Every page's default version is a file in the [set](server.md#formats)**, the
  formats the server and every client show, so an item that is in a grid shows on every
  device (owner's choice, 2026-12-16,
  [decision 0071](../decisions/0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)).
- A file added in a format outside the set that the server can convert becomes two
  versions of its page: the **conversion**, which is the default, and the file as it was
  added, which is the page's **original**. An original is never the default, is not
  offered where versions are switched, and is never what the viewer shows; the item's
  menu hands it to another app, the details name its format and size, and an export
  writes it. A page whose file was added in the set has no original: its file is simply
  its version.
- A file that is not media, or that the server cannot read or convert, is refused as an item.
  It can still be an **attachment**: an attachment is any file, and Hoard never shows
  one as media.
- An item with several pages opens in a paged viewer. Pages are not items: they carry no
  tags or fields and never appear in search on their own. To organize things separately,
  keep them as separate items in an ordered collection.
- An alternate version is another rendition of the same page: a higher resolution, an
  edit, another format. An **edit**, designed on 2026-12-28 and not built, is a
  version the library makes from another version of the page, a still picture, and
  a description of the edit: flipped or not, quarter turns, an angle and a crop
  ([interaction.md](interaction.md#editing-a-picture)). It is pending while the library makes it, then becomes
  the default; the version it was made from stays, and it remembers which that was.
- The item's **kind** comes from the default version of its first page. A version's kind
  is one of image, animation, video or audio; an original has the kind of its
  conversion.
- Items have a server-assigned, time-ordered ID: a version-7 UUID, whose first 48
  bits are the millisecond the item was made (or a little later under a burst) and the rest
  random; one server process
  makes them strictly increasing ([server.md](server.md#items)), but ids made by
  different processes in one millisecond have no order between them (owner's choice, 2026-12-09,
  [decision 0037](../decisions/0037-item-ids-are-uuidv7.md)). Identity never depends on
  content, because an item's files can change.

The structure drawn above, pages holding versions, is the one the owner confirmed on
2026-12-09 ([decision 0006](../decisions/0006-multi-file-items.md)).

### Adding and reshaping

- Several files added at once become separate items unless the user chooses to add them
  as one item.
- A file is judged by what it holds, not by its name: the server reads it and finds its
  format in the set, convertible, or neither ([server.md](server.md#formats)). A file
  that is neither is refused, and whoever added it is told why. Files added as the pages
  of one item are refused together when one of them is: that is what is built. As
  designed on 2026-12-28 and not built, the item is made of the files that are fine,
  in their order, and only the others are refused; when none is fine there is no item
  ([decision 0169](../decisions/0169-a-new-item-is-made-of-the-files-that-are-fine.md)).

Attachments and versions, designed by `design-gnome-files` on 2026-12-28 and not
built, except a sound's embedded cover, which the probe saves today as the item's
`cover` ([interaction.md](interaction.md#attachments),
[server.md](server.md#attachments-and-versions)):

- **A file is attached to an item** as it is: any file, never judged, never converted
  and never shown as media. Its **kind** is guessed from the file when it is attached
  and can be changed: subtitles, cover, lyrics, notes or other.
- **Subtitles and a cover belong to a page**
  ([decision 0174](../decisions/0174-subtitles-and-a-cover-belong-to-a-page.md)): an
  attachment of either kind names the page it is for, a video's or a sound's
  subtitles and a sound's cover. Lyrics, notes and other files are the item's and
  name no page. A page has at most one cover: a second makes the first an `other`
  attachment of the item, and when a cover is removed the one the page's file
  carried, if the item still has it, is the cover again. A sound's thumbnail is its
  cover's. An embedded cover is saved for each page that is a sound,
  not for the first alone.
- **A page's attachments go where the page goes.** Split out or moved to the Trash,
  a page takes its subtitles and its cover into the new item; a page copied by a
  combine has them copied with it, referring to the same blobs. The item's own
  attachments stay with the item, a combined one's with the item in the Trash. An
  undo of a split or a combine deletes nothing attached or added since.
- **A removed attachment is kept for 30 days**
  ([decision 0173](../decisions/0173-a-removed-attachment-is-kept-thirty-days.md)):
  it is no longer the item's, nothing lists it, and it can be put back; then it is
  purged, and its blob with it when nothing else refers to it. An item purged
  takes its removed attachments with it.
- **A version is added to a page** of an item that exists. It is **pending** until
  its file is read, converted if its format is outside the set, and its thumbnail
  made; then it joins, as the default when that was asked and as an alternate
  otherwise
  ([decision 0177](../decisions/0177-adding-a-version-asks-whether-it-becomes-the-default.md)).
  A pending version is not among the page's versions. A file that is refused, or
  whose kind is not the page's, never joins and leaves the page as it was. A file
  outside the set joins as its conversion alone: a page has one original, the one
  it was added with.
- **The default is changed** to any other version of the page but the original. The
  item's kind, its thumbnail in a grid and what a search answers of its file follow
  the first page's default.
- **A version leaves its page through the Trash**
  ([decision 0178](../decisions/0178-a-version-leaves-its-page-by-the-trash.md)): it
  is moved into a new item made in the Trash, as [a page](#adding-and-reshaping) is,
  with what a split gives a new item. The default never leaves its page, so a page
  always has one: another version is made the default first, and a page's only
  version leaves as the page. The original leaves only with its page.
- A page holds at most a number of versions the library sets, not under 32, and an
  item at most a number of attachments, not under 100.

Reshaping, designed by `design-gnome-pages` on 2026-12-28 and not built
([interaction.md](interaction.md#an-item-of-several-pages),
[server.md](server.md#pages)):

- **An item's pages are put in any order.** The item's kind, and the fields it takes
  from its first page (media type, size, width, height, duration), follow the page
  that is first.
- **Pages are added to an item that exists**, at its end. A page added to an item
  that is ready is **pending** until its file is read, converted if its format is
  outside the set, and its thumbnail made or found impossible; then it joins. A
  pending page is not among the item's pages: the viewer does not show it and the
  item's page count leaves it out. It counts only towards the most pages an item
  holds. Pages given together join in the order they were given. A file that is refused never
  joins and leaves the item as it was
  ([decision 0168](../decisions/0168-a-page-joins-its-item-once-it-is-ready.md)).
- **Items are combined into one** ([decision
  0165](../decisions/0165-combining-keeps-the-first-item-and-moves-the-others-to-the-trash.md)).
  One item stays and gains a copy of every page of the others, with all its
  versions, the tags the others carry and a place at the end of each regular
  collection they are in; it becomes sensitive if one of them is. The others move to
  the Trash unchanged. A page copied this way refers to the same blobs, so two items
  then show the same files, one of them in the Trash.
- **Pages are split out** into new items, each page its own or several together
  ([decision 0166](../decisions/0166-pages-are-split-out-as-separate-items-or-as-one.md)).
  A page that is split out moves: the item it leaves no longer has it. The new item
  has a new ID and no title or description, and takes the tags, the collections
  (filed straight after the item it left), the values of every field a person sets,
  the sensitive and Inbox state, and the added date and added by of the item it
  left. It is ready when it is made. An item always keeps at least one page.
- **A page leaves for good through the Trash**: it is split out into an item that is
  made in the Trash ([decision
  0170](../decisions/0170-a-page-leaves-its-item-by-the-trash.md)).
- **An item holds at most a set number of pages**, which the library sets, not under
  1,000.
- Every one of these sets the changed date and changed by of each item it changes.

### Duplicates

A **blob** is identified by the hash of its exact bytes. When an uploaded file's bytes
already back a version of an existing item's page, an original included (so a file the
server converted is found again when it is added again), no new item is made: the tags and
collections chosen for the upload are added to the existing item, and the uploader is
shown that item, even while it is still [processing](#state).

Owner's choices, 2026-12-09
([decision 0044](../decisions/0044-a-file-held-by-a-hidden-item-is-reported-held.md)):

- **Only a page's version counts.** Bytes that back only an attachment (a cover,
  subtitles) are no match: the file becomes an item of its own.
- **A match in the Trash is restored.** Adding the file again says the user wants it:
  the item comes back from the Trash as it was, the add's tags and collections are
  applied to it, and the uploader is told it was restored.
- **A match the uploader cannot see** (a sensitive item, for someone who does not see
  them) is reported as held, naming no item, and nothing is applied to it. It tells the
  uploader that a hidden item holds the file, and nothing more.
- When several items hold the bytes, one the uploader sees and that is not in the Trash
  is chosen before a trashed one, and the oldest among equals. A hidden item is reported
  held only when no item the uploader sees holds them.
- A match is looked for only when one file is added as one item. Several files added as
  the pages of one item always make a new item. As designed and not built, a file
  added as a page of an item that exists is never a match.

## Tags

- A tag has a name, an optional parent, and any number of **aliases**. Names and aliases
  share one namespace, compared without regard to case: by Unicode lowercase, so
  "Élan" and "élan" are one name (owner's choice, 2026-12-09). The comparison goes
  through uppercase and back to lowercase, so that "ΟΔΟΣ", "οδος" and "οδοσ" (final
  sigma) are one name, and "ß" and "ss" too, as Unicode case folding has it
  ([decision 0039](../decisions/0039-tag-names-fold-upper-then-lower.md)). Names are
  stored and compared in Unicode NFC, with zero-width spaces (U+200B, U+2060, U+FEFF)
  and bidi controls (U+202A to U+202E, U+2066 to U+2069) removed, so that names that
  look alike are one name (owner's choice, 2026-12-11, issue #69,
  [decision 0060](../decisions/0060-names-are-compared-in-nfc-without-invisible-characters.md)); the joiners U+200C
  and U+200D stay, as emoji sequences and some scripts need them.
- Single parent only. The structure is a forest: a tag cannot be moved under itself or
  a tag beneath it. An alias that another tag holds as a name or alias is refused; adding
  an alias the tag already has changes nothing.
- A tag implies its ancestors. This is computed when querying, never copied onto items,
  so moving a tag takes effect everywhere at once.
- Tags are entities that items reference. Renaming a tag touches one row.
- Tagging is add and remove operations on (item, tag) pairs. Two people editing the same
  item never overwrite each other's tags. The operations are not kept once applied
  (owner's choice, 2026-12-09; there is [no change log](#attribution)): the library holds
  the pairs an item carries, each with who added it and when, and a remove deletes the
  pair.
- Using a name that does not exist creates the tag at the root.
- A new picture's, animation's or video's keywords (XMP `dc:subject`, IPTC 2:25) put on it the tags the library
  already has, matched by name or alias as a typed name is
  ([decision 0092](../decisions/0092-what-a-files-own-metadata-fills.md)). A keyword
  written as a path, `Animals|Birds|Heron`, that names no tag counts by its last name. A
  keyword that is no tag is ignored: a file never makes one.
- Deleting a tag removes it from every item and moves its children to its parent, or
  to the root (owner's choice, 2026-12-09).
- A tag as a place shows the items carrying that tag itself, after its child tags. Its
  count, on its tile and in the tag manager, is what a search for it finds: the items
  carrying it or any tag beneath it (owner's choice, 2026-12-09), each once, leaving out
  the Trash, [processing](#state) items and the sensitive items the caller does not see.
- A tag's names are in a table of their own, one row each, with the name folded (upper,
  then lower) as its key, so the one namespace is one unique key. A name is at most
  128 characters, trimmed, with no control characters. Renaming a tag to one of its own
  aliases makes that alias the name and drops the old name.
- Each (item, tag) pair keeps who added it and when. Tagging an item with a tag it
  carries leaves the pair as it was, and a change of an item's tags sets the item's
  changed date and changed by.
- Tag IDs are never given again, so a list of tags held still by the greatest ID it
  held when first read (the snapshot of a tag's children) cannot take in a tag that a
  deletion freed an ID for.

- **Merging** one tag into another (owner, 2026-12-28,
  [decision 0146](../decisions/0146-a-merged-tags-names-become-other-names.md);
  designed, not built): every item that carries the merged tag carries the tag it
  goes into, a pair the item has already being left as it is, and any other keeping
  who added the merged tag and when, the earliest where it carried several of the merged
  tags (owner, 2026-12-31); the merged tag's name and aliases become aliases
  of the tag it goes into; its children become that tag's children; the merged tag
  is deleted. A tag is not merged into itself or a tag beneath it
  ([decision 0153](../decisions/0153-a-tag-is-not-merged-into-a-tag-beneath-it.md)).
  It is one write, and an admin's ([auth.md](auth.md#users-and-roles)).

## Collections

- A collection has a name and an optional parent collection.
- **Regular** collections hold items in a manual order. An item can be in any number of
  collections.
- **Smart** collections hold a query and a sort order. Their contents are always the
  current matches. Items cannot be hand-added and there is no manual order.
- A smart collection has no children; only a regular collection holds others (owner's
  choice, 2026-12-09).
- A collection's name is unique among its siblings, the top level counting as one
  parent, compared as tag names are; the same name may be used elsewhere (owner's
  choice, 2026-12-09).
- A collection's name may not contain `/`, which separates the levels of a path in a
  query's `in:` (owner's choice, 2026-12-09,
  [search-and-viewing.md](search-and-viewing.md#values)).
- A regular collection's count, on its tile, is the items in it or in any collection
  beneath it, each once, leaving out the Trash, [processing](#state) items and the
  sensitive items the caller does not see (owner's choice, 2026-12-09).
- Deleting a collection deletes every collection beneath it. Their items stay in the
  library and in any other collection (owner's choice, 2026-12-09,
  [decision 0040](../decisions/0040-deleting-a-collection-deletes-its-subtree.md)).
- A collection moves only under a regular collection, never under itself or a collection
  beneath it.
- Adding an item to a regular collection or removing it sets the item's changed date and
  changed by; moving it within the collection does not. Deleting a collection leaves its
  items' changed dates alone. A trashed item can be added, removed or moved only by
  someone who may triage.
- Renaming, moving, reordering and deleting collections are an editor's work, under a
  capability of their own ([auth.md](auth.md#users-and-roles)).
- A collection's order among its siblings and an item's order in a collection are
  positions with gaps, kept in tables of their own (`collections.position`,
  `collection_items.position`), not on items: an item has a position in each collection it
  is in. A regular collection keeps who filed each item and when
  (`collection_items.added_by`, `added_at`). A smart collection's query is
  stored as the text given; it is checked against the library when it is given and run
  for the collection's items and count. When a tag, collection, field key or choice it
  names is renamed or moved, or an alias it uses is removed, that name in the text is
  rewritten, so that the query finds what it found (owner's choice, 2026-12-28, issue
  #212); a deleted one stays, and is a mistake. Its sort is checked when it is given (it parses,
  its key names a field, and it is neither `collection` nor `trashed`), stored in the
  library's spelling, and is the default of the collection's items. Renaming the key of
  the field it names rewrites it (owner's choice, 2026-12-11, issue #91); the field may
  be deleted later, and the items then fall back to `added:desc`. Its kind is fixed when it is made
  ([server.md](server.md#collections)).
- A smart collection's count is how many items its query matches, as the caller sees
  them; it has none while its query has mistakes, as when a tag it names was deleted.
- Saving a search offers both kinds: a smart collection keeps it live, and a regular
  collection copies the current results
  ([decision 0159](../decisions/0159-a-search-is-saved-as-either-kind-of-collection.md)).
  A random order is not saved with a smart one
  ([decision 0160](../decisions/0160-a-random-order-is-not-saved.md)).
- A collection remembers nothing of a slideshow: a slideshow that is kept is a
  [saved slideshow](#slideshows), a thing of its own
  ([decision 0186](../decisions/0186-a-slideshow-is-a-thing-of-its-own.md)).

## Slideshows

Designed by `design-gnome-saved-slideshows` on 2026-12-29 and not built
([interaction.md](interaction.md#a-saved-slideshow), decisions
[0186](../decisions/0186-a-slideshow-is-a-thing-of-its-own.md) and
[0196](../decisions/0196-a-saved-slideshow-is-the-librarys.md) to
[0199](../decisions/0199-a-change-while-a-saved-slideshow-plays-is-that-playings-alone.md)).

- A **saved slideshow** is the library's: everyone who may view sees the same list
  and may play any of them
  ([0196](../decisions/0196-a-saved-slideshow-is-the-librarys.md)). Saving,
  changing, renaming and deleting one is an editor's work, under a capability of its
  own ([auth.md](auth.md#users-and-roles)).
- Slideshows are a flat list with no hierarchy, shown by name. A name is unique among
  them, compared as tag names are, trimmed, not empty, at most 128 characters and
  without control characters. A library holds at most 500.
- It holds a name, one **source**, an order, how it plays, and a soundtrack or none.
  A slideshow of several views holds a **layout** and, for each view, a source and
  what is said of a view below.
- **A layout** ([0200](../decisions/0200-a-layout-is-views-split-in-two-with-overlays.md), designed by
  `design-gnome-slideshow-layouts` on 2026-12-29, built after slideshows of one
  view) is the slideshow's area divided among **tiled views**: a view alone, or a
  split in two, side by side or one above the other, at a ratio from a tenth to
  nine tenths, each half a view or a split again. An **overlay** is a view drawn
  over one tiled view or over the whole area, at an opacity of its own from 10 to
  90 percent, 50 at first; several lie over the same thing in the order they were
  added. A slideshow holds at most eight views, tiles and overlays together, and
  at least one tile.
- **Each view holds** its source, its order, its seconds per slide, whether its
  items' sound plays, the longest a video or a sound plays in it, and how a picture
  fills it: fit, whole with bars, or fill, cropped to cover it; fit at first. **The
  slideshow holds** whether it repeats, the transition and the soundtrack. A view
  whose source is gone shows nothing and the others play.
- **The source is a reference**
  ([0197](../decisions/0197-a-saved-slideshows-source-is-a-reference.md)), never a
  list of items: All or the Inbox; a tag, which is the items carrying that tag
  itself; a collection, regular or smart; or a search, its query's text and its
  scope. It plays what the source holds when it is played, as the person playing
  sees it.
- A tag and a collection are named by ID, so renaming or moving one changes nothing.
  A search's text follows the names in it as a smart collection's query does, and so
  does a sort's key. A tag merged into another is followed: the slideshow
  plays, or searches within, the tag it was merged into (owner, 2026-12-29). When
  the tag or the collection is deleted, as a source or as a
  search's scope, the slideshow stays and has no source: it plays nothing until it
  is given another source. A sort by a field that is deleted becomes the source's
  own order. A search whose query has mistakes now plays nothing until the
  query is mended.
- **The order** is the source's own (a place's and a tag's newest first, a regular
  collection's own order, a smart collection's saved sort, a search's default),
  shuffled, or a sort by a field in a direction. A random sort is not kept: it is
  shuffled.
- **How it plays:** the interval, whether it repeats, the transition, whether item
  sound plays, the longest a video or a sound plays
  ([interaction.md](interaction.md#a-slideshow)).
- **The soundtrack** is a collection by ID, regular or smart, or none. Deleting that
  collection leaves the slideshow with none.
- A slideshow keeps who saved it and when, and who last changed it and when. Saving,
  changing and deleting one touch no item: no changed date moves.
- A slideshow holds nothing sensitive of itself. Its name is seen by everyone; what
  it plays goes through the sensitive filter of whoever plays it.

## Fields

Built-in fields are typed, extracted where possible, and editable where it makes sense.
User-defined fields are typed and defined by an admin. Any field can be searched, sorted
and filtered by range.

A field's key is how a query names it, and the query language never quotes a key: a key
is not empty, does not start with `-`, and holds no whitespace, `(`, `)`, `"` or `:`.
`hoard_query::is_valid_key` is that rule, and defining a field refuses any other key
([search-and-viewing.md](search-and-viewing.md#canonical-text)).

**Built-in fields** (owner's choice, 2026-12-09): title, description, artist (one text
value), album (one text value; added 2026-12-23,
[decision 0092](../decisions/0092-what-a-files-own-metadata-fills.md)), source (one text value: where the item came from, a web address or anything
else, [decision 0077](../decisions/0077-an-items-source-is-any-text.md)), rating (1 to 5), content date (extracted from the file or set by
hand), added date, added by, changed date, changed by, kind, media type, size, width,
height, duration, page count. Media type, width, height and duration belong to each
version, and an item's are those of the default version of its first page, which for a
converted file is the conversion and not the original; size is
the blob's; page count is counted. A title, artist or album holds at most 1,000
characters, a description or a source at most 10,000: a file's longer text is cut, a
longer one given by a person is refused. Every field a person or the file supplies may be
empty, and none is needed to add an item: not every library looks the same.

The `probe` job fills what a file supplies
([decision 0092](../decisions/0092-what-a-files-own-metadata-fills.md)): each version's
kind, media type, width, height and duration, and, from the embedded metadata of the
first page's default version, the item's content date, title, description and artist,
for a picture, an animation or a video its rating and for a sound its album
([server.md](server.md#derivatives) names the sources). A new picture, animation or video
it also tags by its keywords ([Tags](#tags)). It
fills those fields only while they are empty, so a value set by hand is never
overwritten. A file's date outside a date's range, below, is no date. It saves a sound's embedded cover as the item's `cover` attachment when it
has none. It sets the kind, media type, width, height and duration of every version of
every page to what the file says, replacing what the add guessed. It leaves the changed
date and changed by alone: reading a file is not an edit. The source is never filled
from a file.

**Keys of the built-in fields** (owner's choice, 2026-12-09, [decision
0041](../decisions/0041-a-custom-date-is-a-moment.md)): `title`, `description`,
`artist`, `album`, `source`, `rating`, `date` (the content date), `added`, `added_by`,
`changed`, `changed_by`, `kind`, `type` (the media type), `size`, `width`, `height`,
`duration`, `pages` (the page count). Of these, `title`, `description`, `artist`,
`album`, `source`, `rating` and `date` are edited by hand; the rest are the library's or
the file's. A custom field's key may not be one of them, nor a keyword of the query
language (`is`, `in`, `text`), nor a sort word (`random`, `trashed`). A field made with
such a key before the rule keeps it, and cannot be sorted by. `album` became built in
later, and migration `0020-item-album` left no custom field with its key: a text field's
values moved into the built-in field and the custom field was removed, and a field of
another type was given the first free key of `album_custom`, `album_custom_2`,
`album_custom_3`, ..., which a smart collection's saved sort by it followed. A stored
query on the renamed field was not rewritten: it now reads the built-in album.

**Hidden built-in fields and the order of custom ones** (owner's choice, 2026-12-30,
[decision 0209](../decisions/0209-a-hidden-built-in-field-keeps-its-values.md);
designed by `design-gnome-fields`, not built): a library keeps which of `rating`,
`artist`, `album`, `source` and `date` it hides. Hiding is what the apps show
([interaction.md](interaction.md#fields)); nothing about the values, the probe or a
query changes. Custom fields have an order the admin sets, a position on each, which
every list of fields follows; a new field goes last.

**Custom field types** (owner's choice, 2026-12-09): each value may be empty, and there
are no fields of several values in v1. A field has a key, a name, a type and, for a single
choice, its choices; keys and names are each unique among fields, compared as tag names
are (Unicode case folding, uppercase then lowercase); a key is at most 64 characters, one
the query language can write, with no control character, and neither a built-in key, a query keyword nor a sort word; a name is
at most 128 characters. A value is:

| Type | A value | Stored in |
|---|---|---|
| text | a string of at most 10,000 characters; a string that is blank once trimmed is no value (owner's choice, 2026-12-11, issue #92) | `text_value` |
| number | a finite decimal; an integer is accepted up to 2^53 in size, which a decimal holds exactly, and is answered as a decimal (`3` reads back as `3.0`) | `number_value` (a real) |
| date | an integer of milliseconds since the Unix epoch, UTC, like every time in the API; clients show it in local time; from 0001-01-02 to 9999-12-30, UTC ([decision 0189](../decisions/0189-a-date-is-within-the-years-1-to-9999.md)) | `integer_value` |
| URL | an absolute URL: a scheme (an ASCII letter, then letters, digits, `+`, `-` or `.`), a `:` and at least one more character, with no whitespace or control character, at most 2048 characters. Not checked beyond that | `text_value` |
| single choice | one of the field's choices, named by its name (matched ignoring case) in the API | `choice_id` |
| yes/no | a boolean | `integer_value`, 0 or 1 |

- A date, built in or custom, outside its range is refused as `invalid_request`.
  Migration `0021-dates-in-range` emptied the ones stored before, moving no item's changed
  date.
- A single-choice field always keeps at least one choice: a change that would leave none is refused.
- An item's values are rows of `item_fields`, one per field the item has a value for; no
  row is an empty value. Exactly one value column is set, the one the type uses.
- A choice has an ID, in the order the admin gave: renaming it changes what every item
  using it reads, and a choice that items use cannot be removed until they are changed
  (`ON DELETE RESTRICT`; the API refuses first, as `in_use`).
- A field's type can change only while no item has a value for it; its name and key can
  change at any time. Changing away from single choice drops its choices.
- Deleting a field deletes every item's value for it, before the field, so that the
  restriction on a choice meets no cascade.
- **Editing.** An item's fields are edited by two operations, `set` and `clear`, each on
  one field named by its key; one request may carry several, for different keys. The
  editable built-in fields (`title`,
  `description`, `artist`, `album`, `source`, `rating`, `date`) are set and cleared the
  same way, title, description, artist, album and source by a string (one that is blank
  once trimmed clears; the source is any text, [decision
  0077](../decisions/0077-an-items-source-is-any-text.md)), `rating` by an integer from
  1 to 5, `date` by an integer of milliseconds in the range of a custom date. A key no field has, a built-in key that
  is not editable, a key given twice, and a value of the wrong type are refused, and the
  edit applies in full or not at all. An edit that changes something sets the item's
  changed date and changed by; setting the value an item has, or clearing one it lacks,
  changes nothing.

## State

System state is always a real field. It is never expressed as a tag.

Each of the three is a column of the item, independent of the others: a trashed item
keeps its Inbox and sensitive state, and the Trash's column is the time it went there
(null for an item that is not in it). Changing any of them sets the item's changed date
and changed by, and asking for the state an item is already in changes nothing, those
included.

- **Inbox**: new items start in the Inbox and leave it when someone marks them triaged,
  one at a time or in bulk. "Has no tags" is a separate, searchable condition.
- **Sensitive**: hidden from everyone who has not been granted and opted in. See
  [auth.md](auth.md#sensitive-items).
- **Trash**: deleting moves an item to the Trash, which records when, for the Trash's
  order. Trashed items are hidden everywhere
  else and can be restored. Nothing is purged until an admin says so, in one of two
  ways. Emptying the Trash: a background job deletes the items trashed up to that
  moment, with everything that belongs to them, and removes the blobs nothing else
  refers to. An item restored before the job reaches it is kept
  ([server.md](server.md#jobs)). Deleting one item for good: the same, for one item that
  is in the Trash, at once ([server.md](server.md#trash),
  [decision 0082](../decisions/0082-one-trashed-item-can-be-deleted-for-good.md)).

Beside these, an item is **processing** or **ready**, which the server sets and no one
changes by hand ([decision
0057](../decisions/0057-an-item-appears-once-its-thumbnails-are-made.md)):

- Every way of making a new item (adding a file, an import) makes it processing.
  Adding a file an item already holds, or adding to an existing item, changes no item's
  state.
- It becomes ready when the server has read its file's metadata, converted the file if
  its format is outside the set, and made its thumbnails or found it cannot (a sound
  with no cover, or thumbnails that fail after their retries), so nothing about it
  changes on its own after it appears. A new item whose file turns out not to be
  media, or that the server cannot read or convert, never becomes ready: it is refused
  and removed ([server.md](server.md#from-a-file-to-a-ready-item)). Becoming ready is
  not an edit: the changed date and changed by stay.
- A page added to an item that is already ready (M3, designed and not built) is
  judged as a new file is, and is [pending](#adding-and-reshaping) meanwhile: the item
  stays ready and shows as it did, and the page joins when it is ready or never, if
  its file is refused. A version added to a page is pending the same way
  ([Adding and reshaping](#adding-and-reshaping)).
- A processing item is in no place, search or count, and is no tag suggestion's count.
  It can still be read by its ID, with its files and thumbnails, so whoever added it can
  be shown it. Its tags and collections are applied when it is added, and show once it
  is ready. A grid therefore shows only items whose thumbnails are made, or that can
  have none.

## Attribution

Each item records who added it and when, and who last changed it and when. When a user
is removed, the items they added or last changed keep the times and name nobody
(owner's choice, 2026-12-09). There is no change log. Undo is a short-lived client-side
action that reverses the last operation, including a bulk one.

## Users and devices

Defined in [auth.md](auth.md). Users and devices live in the same database as the
library so an export can carry them.
