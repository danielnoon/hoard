# Slice: album-field

- Track: backlog-probe, milestone M2 (backlog)
- Design areas: [data-model.md](../design/data-model.md#fields),
  [server.md](../design/server.md#search) (Search, Fields, "Probing, as built",
  "Adding to the schema"), [search-and-viewing.md](../design/search-and-viewing.md),
  [core.md](../design/core.md), [strings.md](../design/strings.md),
  [decision 0092](../decisions/0092-what-a-files-own-metadata-fills.md)
- Issues taken: none
- Model: medium. The hardest decision left is none: the migration follows
  `0014-item-text-key` and every other place follows `artist`.

## Goal

`album` is a built-in text field of an item, filled by the probe from a sound's tags,
and shown, edited, sorted and searched wherever `artist` is.

## Acceptance checks

- [ ] `tests/probe.rs`: an MP3, an M4A and a FLAC made with an `album` tag have it once
  probed; an album set by hand before the probe ends is kept; a video's album tag fills
  nothing.
- [ ] `tests/fields.rs`, `tests/sorting.rs`, `tests/search.rs`: `album` is set, cleared
  and refused a wrong type as `artist` is; sorts; `album:x` finds by it; `text:` finds it, ignoring case and accents, also after an edit.
- [ ] Migration tests (`db/migrations.rs`), from a database at version 19:
  - an item's words found before are found after, and new items and edits are indexed;
  - a custom text field of key `album` (any case) becomes the built-in album of each item
    that has a value, the custom field and its values are gone, the values are found by a
    word, and no changed date moves;
  - a custom field `album` of another type keeps its name, values and choices under the
    key `album_custom`, or `album_custom_<id>` when that key is taken.
- [ ] `hoard-core`: the viewer's fields list `album` right after `artist`, editable text;
  editing it works as artist's; it is sortable text.
- [ ] GNOME and Android name it "Album" in the details and in the sort list (their unit
  tests over `BUILT_IN_KEYS` and the details' labels).
- [ ] The OpenAPI document and the strings' generated files are regenerated.
- [ ] CI green on the head commit.

## Out of scope

- Album artist, track and disc numbers, genre; grouping a grid by album. Not planned.
- `album` for pictures or videos from their files.

## Plan

Everywhere, `album` comes right after `artist` and does what `artist` does.

1. **Migration `0020-item-album`** (the next free number after merging `main`):
   `ALTER TABLE items ADD COLUMN album TEXT`; the custom field as in the checks (text:
   copy the values into `items.album`, delete its `item_fields`, then its `fields` row;
   else change `key` and `key_folded`); then `item_text` is dropped and made again with the
   columns `title, description, artist, album, fields`, filled, and its insert and update
   triggers remade, as `0014` did. No row's `changed_at` is touched.
2. **`hoard-api`**: `Item::album`, `BUILT_IN_KEYS`, `EDITABLE_KEYS`; `openapi.json` by its
   generator.
3. **`hoard-server`**: `items` (read), `fields.rs` (value, column), `search/validate.rs`,
   `api/items.rs`, and the sort's column wherever `artist` has one; `probe.rs`: `Tags`
   and `Meta` gain `album` (the `album` tag, for `Kind::Audio` only), `apply` fills it.
4. **`hoard-core`**: `viewer/records.rs`, `viewer/edit.rs`, `grid/records.rs`.
5. **Strings and apps**: `sort_album` and `details_album` in `strings/catalog.toml` beside
   artist's, regenerated; GNOME `grid/order.rs`, `viewer/details.rs`; Android
   `ViewOptions.kt`, `Details.kt` and where `DetailsLabel` is named. Nothing else in the
   apps.
6. **Docs**: data-model.md (the built-in fields, their keys, what the probe fills),
   server.md, search-and-viewing.md, core.md, interaction.md and the screens files where
   they list the built-in fields by name.

Look for every place with `grep -rn artist`, tests and comments included.
Run one cargo or Gradle command at a time, `nice -n 10`, cargo with `-j 4`, each under
`timeout`. For Android run only the unit test classes changed; stop the Gradle daemon
after (`./gradlew --stop`).

## Decisions made here

By the owner, 2026-12-23: the apps' word for it is in this slice; `text:` looks
in it; a custom text field of the same key is merged into it, and one of another
type renamed ([data-model.md](../design/data-model.md#fields)).

## State

Approved by the owner, 2026-12-23. Built in 104553be to 3893af5f. In the query language a
bare word is a tag, so the check's "plain word" was the orchestrator's mistake: `text:`
finds the album, as it finds the artist. The review is running.

## Next step

The review ran once (large, 2026-12-23, on 3893af5f). Fix these; they are not reviewed
again:

1. Migration 0020 also rewrites the saved sort of a smart collection that names the custom
   field it renames, as a change of a field's key does (`PATCH /api/fields/{id}`,
   server.md); with a test. A sort by a text field that was merged stays `album`.
2. Migration 0020 gives the renamed field the first free key of `album_custom`,
   `album_custom_2`, `album_custom_3`, ...: a second taken key failed the migration, and
   with it the server's start. Test with the first two taken. Adjust the check above and
   data-model.md, which said `album_custom_<id>`.
3. The migration drops the full-text table and its triggers before it moves the values,
   and remakes them after, so that no value is indexed twice.
4. `tests/fields.rs`: `album` and `artist` with an integer in the list of refusals.
5. `tests/probe.rs`: the video and the sound with an album set by hand carry a title too,
   which is asserted filled; ffprobe is asked that the video does carry the album.
6. data-model.md or server.md, where the merge is described: a stored query on the renamed
   field is not rewritten, and now reads the built-in album.
