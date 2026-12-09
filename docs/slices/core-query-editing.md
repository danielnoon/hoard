# Slice: core-query-editing

- Track: shell-and-query, milestone M1
- Design areas: [search-and-viewing.md](../design/search-and-viewing.md#query-language)
  (Errors, At the cursor, The line with validation), [interaction.md](../design/interaction.md#a-grid)
  (the query's state and suggestions), [gnome-screens.md](../design/gnome-screens.md#suggestions),
  [server.md](../design/server.md#tags), [core.md](../design/core.md) (Bindings)
- Model: medium. The hardest decision left to the implementer is mapping a match found
  on folded text back to a run of the shown name, and converting spans between UTF-8,
  UTF-16 and characters at every boundary; both are fixed here and tested at their
  edges, and the endpoint and the exported object follow existing patterns
  (`hoard_server::api::tags`, `hoard_core::shell`).

## Goal

A query text is checked in the core, with each mistake's span and typed reason and an
unfinished query told from a wrong one, and the mistakes a search answers come back in
the same form; and suggestions complete the word at the cursor with tags, by name or
alias from a new server lookup, and with field keys, in the text unit each app chose.

## Acceptance checks

- [x] `cargo xtask check` passes, the Android step included (the new exports compile
  into the Kotlin bindings), and `openapi.json` holds the new operation.
- [x] Server (`crates/hoard-server/tests/tags.rs`, beside the existing tag tests):
  `GET /api/tags/suggestions?text=pand` answers `panda` and `red_panda` (a word inside
  the name) and not `expand` or `spandex`; `Pand` and `PAND` answer the same; an exact
  name comes first, a name that starts with the text before one with a later word that
  does, a name before an alias, then more items first, then by name; a tag matched by
  its name and an alias is listed once, by the better; an alias match names the alias;
  each answer has the tag's parent (id and name, null at the root), its item count and
  the matched run's byte span in the name or alias matched; `limit` 1 to 50, default 8,
  anything else `invalid_request`; blank text answers an empty list; a text over 128
  characters is `invalid_request`; a viewer may ask (`view`), no token is
  `unauthenticated`; item counts follow the sensitive filter.
- [x] Core, unit tests (`hoard_core::query`):
  - `check` gives `Good` for `cat -dog (rating:>=4 or kind:video)`, `Incomplete` for
    `cat or`, `"red pa`, `(cat` and `rating:`, `Wrong` for `or cat`, `)`, `:x` and
    `k: v`, with each mistake's reason, span and `unfinished` as hoard-query gives
    them; a text with a wrong and an unfinished mistake is `Wrong`;
  - spans and cursors in each `TextUnits` (Utf8, Utf16, Chars) for a text holding `é`
    (2 bytes, 1 unit) and `🐼` (4 bytes, 2 UTF-16 units, 1 character): a cursor inside
    a character moves back to its start; a cursor past the end is the end;
  - the mistakes of a search's `invalid_query` (`hoard_api::QueryMistake`, byte spans)
    convert to the same `QueryCheck`, reason `Other` for one this build does not know.
- [x] Core, against a real `hoard-server` (`tests/query.rs`):
  - `suggest("cat pan", 7)` gives the tags `panda` and `red_panda` (shown name, the
    bold run, parent, item count, alias when one matched), each replacing `pan`, with
    the replacement quoted where the canonical text needs it (`"saber (fate)"`);
  - `suggest("ra", 2)` gives the field `rating` (replacement `rating:`) and any tag
    starting with `ra`; a custom field's key is suggested once it is defined, without
    a new editor;
  - inside quotes (`"red pa`) only tags, the replacement quoted; after `rating:`, and
    with nothing typed, no suggestions; `suggest_tags("pan")` gives the tags only,
    each replacement the plain name;
  - a search for `nosuchtag` answers mistakes that `check_answer` turns into `Wrong`
    with `NoSuchTag` on that word's span;
  - with no active library, `suggest` is `QueryEditingError::NoLibrary`.
- [x] `hoard-dev tag-suggestions <text> [--limit N]` prints the answer.

## Out of scope

- Suggesting values (`is:`, `kind:`, a choice's names, `in:` paths, users): interaction.md
  gives only tags and field names. Issue to file at close.
- Recent searches (Android, with nothing typed): `vm-library`.
- Checking a query against the library before it is searched: the server does that when
  it answers a search (search-and-viewing.md, "The line with validation"), and
  `vm-library` runs the search.
- Text to chips and back: M3, after its design slice.
- Caching the fields list: it is read with each suggestion that may hold a key, since
  field definitions are not announced (issue #80).
- Measuring the lookup at the full library size: an issue if a client finds it slow.
- A Kotlin test: nothing in M1 draws a search; the exports compile into the bindings.

## Plan

Patterns: `hoard_server::api::tags` and `hoard_server::tags` for the endpoint and its
SQL, `crates/hoard-server/tests/tags.rs` for its tests; `hoard_core::shell` for an
exported object that follows the active library through `libraries::Shared::active()`;
`hoard_core::api::calls` for the client's call; `hoard-dev`'s existing tag commands.

1. **Server: `GET /api/tags/suggestions`** (`view`).
   - `hoard-api`: `TagSuggestionsQuery { text: String, limit: u32 /* default 8 */ }`
     (`deny_unknown_fields`); `TagSuggestion { id: TagId, name: String, alias:
     Option<String> /* the alias matched, when it was one */, parent: Option<TagRef>,
     item_count: u64, matched: MatchedRun { start: u32, end: u32 } /* bytes in the alias
     if one matched, else in the name */ }`; the answer is a JSON array.
   - `hoard_server::tags::suggestions(connection, text, limit, actor)`: fold the text
     with `names::fold`; blank gives nothing. Read the `tag_names` rows whose `folded`
     contains it (`instr(folded, ?) > 0`), and keep a row when its folded name starts
     with the text at its start or at the start of a word: a word starts at the
     beginning or after a character that is not alphanumeric (`char::is_alphanumeric`).
     Rank each tag by its best row: exact (folded name equals the text), start of the
     name, start of a later word; a name before an alias; then item count, descending;
     then the folded name. One entry per tag, `limit` of them. The matched run is
     found on the original name: from the word's start, the shortest run whose
     `names::fold` (without the trim) equals the folded text; when folding changes
     length so that none does (`ß` and `ss`), the run is the rest of the word. Item
     counts as `GET /api/tags` counts them (sensitive filter, untrashed), only for the
     tags answered.
   - Handler in `api::tags`, registered in `api::routes()`; `limit` outside 1 to 50 and
     text over 128 characters are `invalid_request`. `cargo xtask openapi`.
   - Tests as the acceptance check lists.
2. **Core: the client's call** `ApiClient::tag_suggestions(query: TagSuggestionsQuery)
   -> Result<Vec<TagSuggestion>, ClientError>`, in `api::calls`, and the operation in
   `api::OPERATIONS` (the test that matches it with the document must pass).
   `hoard-dev tag-suggestions <text> [--limit N]`, printing the JSON as the other
   commands do.
3. **Core: `hoard_core::query`**, exported:
   - `TextUnits { Utf8, Utf16, Chars }`; `TextSpan { start: u32, end: u32 }` in the
     editor's unit. Private conversions from and to byte offsets; a position inside a
     character (or a UTF-16 surrogate pair) floors to its start, past the end clamps.
   - `QueryCheck { state: QueryState, mistakes: Vec<Mistake> }`; `QueryState { Good,
     Incomplete, Wrong }` (Wrong if any mistake is not unfinished; else Incomplete if
     any; else Good); `Mistake { span: TextSpan, reason: MistakeKind, unfinished: bool }`;
     `MistakeKind` mirrors `hoard_api::MistakeReason` (the seven syntax reasons and the
     library's), plus `Other`.
   - `Suggestion { shown: String /* the name, the alias when one matched, or the key */,
     bold: TextSpan /* in shown */, replacement: String, replaces: TextSpan /* in the
     text */, kind: SuggestionKind }`; `SuggestionKind { Tag { id: i64, name: String,
     parent: Option<String>, item_count: u64, alias: bool }, Field { key: String, name:
     Option<String> /* a custom field's name */ } }`.
   - `QueryEditingError { NoLibrary, NoAnswer { detail }, Failed { detail } }`, as the
     shell's errors are.
   - `HoardCore::query_editor(units: TextUnits) -> Arc<QueryEditor>`; the editor reads
     the active library at each call (`Shared::active()`), so it follows a switch with
     no state of its own.
   - `QueryEditor::check(text) -> QueryCheck`: `hoard_query::parse`, converted.
   - `async QueryEditor::suggest(text, cursor: u32, limit: u32) -> Result<Vec<Suggestion>,
     QueryEditingError>`: `hoard_query::expected_at`. Nothing when nothing is typed or
     when neither a tag nor a key may be typed there. A tag may be: the lookup with
     the typed text (unescaped inside quotes). A key may be: `BUILT_IN_KEYS`,
     `QUERY_KEYWORDS` and `GET /api/fields`' keys whose folded form starts with the
     folded typed text, in that order, then by key. Tags first, then fields, `limit` in
     all. A tag's replacement is its name (the name, never the alias), quoted and
     escaped when `needs_quotes_as_tag` says so or when the typed word was quoted; a
     field's is `key:`. `replaces` is `Expected::token`, else `Expected::editing`. The
     two requests run together.
   - `async QueryEditor::suggest_tags(text, limit) -> Result<Vec<Suggestion>, …>`: the
     lookup alone, for Add With Options; the replacement is the plain name and
     `replaces` is the whole text.
   - Rust-only `QueryEditor::check_answer(&self, text: &str, mistakes:
     &[hoard_api::QueryMistake]) -> QueryCheck`, for `vm-library`, which runs searches.
   - Tests as the acceptance checks list.
4. **Documents**: server.md, Tags: the operation's row and how it matches and ranks;
   search-and-viewing.md, At the cursor: what the core suggests and how a tag matches;
   core.md, Bindings: `query_editor(units)`, `QueryEditor` and its records, and that
   every position crossing the bindings is in the editor's unit; interaction.md needs
   no change; gnome-screens.md's suggestion row stays true. dependencies.md if the
   implementer adds none (none is expected).

## Decisions made here

By the owner, 2026-12-09, through the question tool:

- A tag matches what is typed when its name or an alias, or any word in it, starts
  with the text, ignoring case, over matching the start of the name only and over a
  fuzzy subsequence (recommended); the ranking (an exact name first, names before
  aliases, more items first) was put with the question. search-and-viewing.md, At the
  cursor.
- The app names its text unit (UTF-8 bytes, UTF-16 code units or characters) when it
  gets the query editor, and every position in and out is in it, over UTF-16 or
  characters everywhere (recommended). core.md, Bindings.

The orchestrator's, for the owner's approval with this plan: the lookup as a new
endpoint, `GET /api/tags/suggestions`, built in this core slice; the fields read with
each suggestion rather than cached; the core checking syntax only, the library's
mistakes coming from the search `vm-library` runs.

## State

Approved by the owner, 2026-12-09. All four steps built; `cargo xtask check` passed. Awaiting the orchestrator's review.

Orchestrator's check (finish-slice):

1. Acceptance checks: the orchestrator's own `cargo xtask check` passed, every step
   (slices skipped off main): `hoard-server` `tests/tags.rs` 25 passed (6 new),
   `hoard-core` `tests/query.rs` 9 passed, `query::tests` 6 passed; `openapi.json` holds
   `GET /api/tags/suggestions`. `hoard-dev tag-suggestions pand` run against a live
   `hoard-server serve --local-only` on a scratch library with `panda`, `red_panda`
   and `Spandex`: it printed `panda` (run 0..4) and `red_panda` (run 4..8), not
   `Spandex`; `--limit 1` printed one; `--limit 99` was refused with `invalid_request`.
   For "Not verified": no Kotlin or GUI use of the exports; the lookup's speed at the
   full library size.
2. Check command: passed (above).
3. Scope: every changed file is the plan's. `hoard-core` now depends on `hoard-query`
   (a path crate of the workspace, no external dependency).
4. Documents: server.md, search-and-viewing.md and core.md compared with the code and
   agree. The ranking puts a start of the name or alias before a later word's, then a
   name before an alias, as search-and-viewing.md words the owner's choice.
5. Review (Opus, one pass): five findings, checked against the code by the
   orchestrator. Four are defects, being fixed (below). The fifth (folding a name can
   make word starts it does not show: `İ` folds to `i` and a combining mark, so
   `stanbul` matches `İstanbul` as a later word and the bold run falls back to the whole
   name; decomposed `Pokémon` matches `mon`) is filed as an issue at close, with name
   normalization (#69). The item counts read for every candidate up to the rank of the
   `limit`-th agree with server.md; their cost on a one-letter text goes into the
   issue on measuring the lookup.

## Next step

The implementer fixes the review's four defects, each with a test, then runs
`cargo xtask check`:

1. **A Greek prefix ending in sigma never matches** (`crates/hoard-server/src/tags.rs`,
   `suggestions`, `word_match`, `matched_run`). `names::fold` turns a sigma at the end
   of a word into final `ς`, so the typed `βασ` folds to `βας` while the stored
   `βασιλιας` holds `σ` there: `instr` finds nothing. Fix: for matching only (the read,
   `word_match` and `matched_run`), compare with every `ς` read as `σ`, on both the
   typed text and the folded name or alias; the stored `folded` column and `fold` itself
   stay as they are. Test: a tag `ΒΑΣΙΛΙΑΣ` is suggested for `βασ`, `ΒΑΣ` and `βασιλιας`,
   with its run.
2. **A suggestion inside a `key:` word leaves an extra colon**
   (`crates/hoard-core/src/query/mod.rs`, `suggest` and `replaced`). With the cursor in
   `rat|ing:4`, the token is the key without its colon, so the field `rating:` gives
   `rating::4` and a tag gives `rainbow:4`. Fix: when the token at the cursor is
   followed by `:` in the full text, the word is a key: suggest keys only (no tag
   lookup), and a key's `replaces` takes in that colon, so `rating:` gives `rating:4`.
   Test: `suggest("rating:4", 3)` gives the field `rating` only, and applying it gives
   `rating:4`.
3. **A typed word over 128 characters fails the whole `suggest`.** The server refuses
   such a text and the core answers `Failed` on every keystroke, though no tag can
   match it. Fix: the server counts characters after trimming
   (`tags::suggestions`); the core sends no lookup when the typed text, trimmed, is
   over 128 characters, and answers the keys alone (or nothing) instead; the same in
   `suggest_tags`. Test: `suggest` and `suggest_tags` with a 200-character word answer
   `Ok` with no tags; the server answers a short word padded with spaces inside the 128
   characters after trimming.
4. **A suggestion inside an unclosed quote replaces the rest of the query.** In
   `"red pa| cat dog` the token runs to the end, so choosing `red panda` drops
   ` cat dog`. Fix: when the typed word is an unterminated string, `replaces` runs from
   its opening quote to the cursor (`Expected::editing`), not to the end of the text.
   Test: that text, cursor after `pa`, `red panda` replaces `"red pa` only.

Then server.md (Suggestions: `ς` read as `σ` when matching; characters counted after
trimming) and search-and-viewing.md, At the cursor (a word followed by `:` is a key;
what an unclosed quote's suggestion replaces) to match. Commit, update this State, and
report.
