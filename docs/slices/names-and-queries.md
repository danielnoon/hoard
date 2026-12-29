# Slice: names-and-queries

- Track: `backlog-server`, milestone M3
- Design areas: [server.md](../design/server.md): "Tags" ("Suggestions"), "Collections" ("A smart collection's query"), the rows of `PATCH` for tags, fields and collections, "Events"; [data-model.md](../design/data-model.md): "Collections"
- Issues taken: #212, #215
- Model: medium; the rules are written out below, and the rewriting stands on the parser's spans and the validator's own resolving

## Goal

A smart collection's query finds what it found before when something it names is renamed or
moved, and tag suggestions ignore accents.

## Acceptance checks

- [ ] #212: after each of these, a smart collection's grid answers what it answered before,
  and its stored query names the new name, all else in it byte for byte as it was: a tag
  renamed; an alias in the query removed (it becomes the tag's name); a collection renamed,
  and one above it renamed (`in:a/b`); a collection moved; a field's key changed; a choice
  renamed (API tests in `tests/`, one for each).
- [ ] #212: a name in the query that still finds the same thing after the change is left as
  typed (an alias kept; the same name in another case).
- [ ] #212: a new name that needs quotes gets them; a choice in a list (`mood:calm,happy`)
  whose new name a list cannot hold turns that term into alternatives in parentheses; a
  term under `-` keeps its meaning.
- [ ] #212: two names swapped in one request (choices) or one after the other (tags) leave
  each query finding what it found.
- [ ] #212: a query that already has a mistake keeps it, and its other names are followed.
- [ ] #212: a query that would pass `MAX_QUERY_BYTES` is left as it was.
- [ ] #212: when a query was rewritten, the write's notices include `collections_changed`,
  after the change's own; when none was, they do not.
- [ ] #215: `pokemon` suggests `Pokémon`, `pokémon` suggests `Pokemon`, `ist` suggests
  `İstanbul`, each with the run that matched in the name as shown; `mon` does not suggest
  `Pokémon`, nor `stanbul` `İstanbul`.
- [ ] #215: of two names alike but for accents, the one with the accents typed comes first.

## Out of scope

- A user's rename, which breaks `added_by:` and `changed_by:` the same way: issue #410.
- Deleting what a query names: a mistake in the query, as today.
- #282, the core's check of names: `core-small-points`, a dependency of the core.
- Search itself, tag names and the namespace: accents still tell two tags apart.

## Plan

1. **What a query names** (a new `search/names.rs`, beside `validate.rs`).
   `pub struct Named { collection: CollectionId, query: String, names: Vec<Name> }`;
   a `Name` is the node of the tree it is in, where in the text it is, and what it finds:
   a tag, a collection, a field (its key), a choice of a field. `pub fn named(connection)
   -> rusqlite::Result<Vec<Named>>` reads every smart collection's query, parses it, and
   resolves its names by the functions the validator uses (`tags::resolve`,
   `collection_at`, `fields::list`, `values::shape` for lists), so the two cannot
   disagree; make shared what is private there. A name that finds nothing is not listed.
   A list of `in:` paths is taken apart as the validator does.
2. **Following**: `pub fn follow(tx, before: Vec<Named>) -> rusqlite::Result<bool>`, called
   in the same write after the change. For each name, resolve its text again: when it
   finds the same thing it stays; when what it found is gone (deleted), it stays; else its
   text is replaced by the thing's present name: a tag's name, a field's key, a choice's
   name, a collection's path from the top level. Replacements go from the last to the
   first by their spans, quoted by the printer's own rules (`needs_quotes_as_tag`,
   `needs_quotes_as_value`; a value that holds `,` or `..` too, since `shape` splits it).
   A list a new name cannot be in (it needs quotes) is rewritten whole as
   `(key:a or key:"b c")`. A path whose level holds `/` cannot be: collection names have
   none. The rewritten text is parsed and resolved again before it is stored; if it does
   not find what the names found, or passes `MAX_QUERY_BYTES`, the old text stays and a
   warning is logged. Answers whether any query changed.
3. **Where**: `tags::change` (name, aliases), `fields::change` (key, choices), and
   `collections::change` (name, parent) take `named` before and `follow` after, only when
   the request holds one of those. The call sits in the function that owns the
   transaction's change, so that no route can forget it. A smart collection's own `query`
   given in the same request is stored as given and then followed like any other.
   `rename_sort_key` stays as it is for sorts.
4. **Notices**: the three functions answer whether queries were rewritten, and their routes
   publish `collections_changed` after their own notice when so (`PATCH
   /api/collections/{id}` publishes it already, once).
5. **Suggestions** (`tags.rs`, `names.rs`). `names::base(folded)`: NFD without its marks
   (`is_mark`), as `items::order::sort_key` makes its base; share that code. `suggestions`
   compares bases: the text's, and each name's folded form, with the start of a word still
   told by the folded form before its marks are dropped (`in_word`). Text of marks alone
   suggests nothing. The read's `instr` compares bases too: a SQL function `hoard_base`
   registered where `hoard_sort_key` is, or the filter in Rust if that is no slower; run
   the suggestion part of `tests/search_at_scale.rs` once at 10k items before and after and
   give both times in the report.
   The rank gains a last part, after the three there are and before the pairs' count:
   whether the match held with its accents. An exact name is one whose base equals the
   text's. `matched_run` answers the shortest run of the shown name, from the start of a
   word, whose base equals the text's, with the marks that follow its last letter.
6. **Documents**: server.md where it says a stored query is not rewritten, the "Suggestions"
   paragraph, the `PATCH` rows and `collections_changed`; data-model.md's "Collections".
   No API shape changes; if a doc comment changes the OpenAPI document, regenerate it as
   tooling.md says.

## Decisions made here

Owner, 2026-12-28:

- Saved queries are rewritten on a change, over storing IDs and over warning before it.
- They follow six changes: a tag's, a collection's, a field key's and a choice's rename, a
  collection's move, and an alias's removal.
- Suggestions ignore accents on both sides; matching accents come first among equals.

## State

Built in 692e4ead, pushed. The orchestrator read the diff against the plan: every check has a
test, scope and documents match. Reviewed once on the large model, 2026-12-29 (not to be
repeated); its findings are below, open.

## Next step

Fix the review's findings, test-first, in the slice's own files:

1. `search/names.rs`, `alternatives`: a part that was not renamed is written bare, though
   alone after the colon it may need quotes. Choices `calm`, `>x`; `mood:calm,>x`; `calm`
   renamed `very calm` must give `(mood:"very calm" or mood:">x")`; the same for `in:a,<b`.
2. `search/names.rs`, `follow`: the check before storing ignores syntax errors. 32 `(` round
   `mood:calm,wild` with `calm` renamed `very calm` stores a text that is `too_deep`. A
   rewrite with a syntax error the old text did not have is not stored: the old text stays
   and the warning is logged.
3. `tags.rs`, `word_match`: a match holds with its accents only when what follows the prefix
   in the folded name is not a mark. Tags `x` and `x` + U+0304, or `i` and `İ`, the accented
   one with an item: typing `x` or `i` must answer the plain one first.
4. Tests: the run of `Pokemon` for `pokémon`; a tag renamed to one of its own aliases is
   followed; a choice removed, and a type changed, in the request that renames.
5. `a_query_given_with_a_rename_is_stored_and_then_followed` shows only that the query is
   stored (the collection renamed is smart, so no query names it): give it a true name, and
   take "a `query` given with them included" out of server.md's `PATCH` row and the comment
   in `collections::change`.
