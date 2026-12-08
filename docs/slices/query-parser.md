# Slice: query-parser

- Milestone: M1
- Design areas: [search-and-viewing.md](../design/search-and-viewing.md#query-language),
  [data-model.md](../design/data-model.md#fields) (what a field's key may look like),
  [dependencies.md](../design/dependencies.md), [README.md](../design/README.md#open-questions)
- Model: large, set by the tolerance rules (what tree a broken or half-typed input
  becomes) and the contract of the set expected at the cursor, which is subtle
  correctness. Run on: Fable 5.2

## Goal

`hoard-query` turns any text, half-typed included, into a syntax tree with spans, typed
errors with positions, and the set of things expected at a cursor, and prints a tree back
as canonical text; the grammar is written into the design.

## Where the line is

This slice is **syntax only**. The parser is given no schema and knows no key, tag or
type. `search-execution` (and the core's query editing, through the same validation)
owns everything that needs the schema:

| This slice | `search-execution` |
|---|---|
| Words, quotes, `-`, `or`, parentheses, `key:`, the four comparison operators | Whether a tag exists; resolving a name or alias, without regard to case |
| A key is any word before the first `:`; a value is raw text | Which keys exist and what they are called; `is:` and `in:` vocabularies |
| Typed syntax errors with spans | Reading a value as a number, date, size or duration; ranges and lists inside a value |
| What may stand at the cursor: a tag, a key, an operator, a value of key *k*, `or`, `-`, `(`, `)` | Whether a comparison fits the key's type; turning "a value of `rating`" into suggestions |
| Canonical text of a tree | How a sort is written in the API and kept by a smart collection; compiling to SQL; running |

## Grammar

```
query = or?                              an empty query matches everything
or    = and ( "or" and )*
and   = unary+                           terms side by side
unary = "-" unary | primary              no whitespace after the "-"
primary = "(" or ")" | field | tag
tag   = WORD | STRING
field = KEY ":" OP? ( VALUE | STRING )   no whitespace inside
OP    = ">" | ">=" | "<" | "<="
```

Lexical rules:

- Whitespace (Unicode), `(`, `)` and `"` end a word. Everything else is a word character.
- A `-` at the start of a word is negation; anywhere else it belongs to the word
  (`sci-fi`, `2026-01`, `rating:-1`).
- The first `:` in a word splits key from value. Later colons belong to the value
  (`source:https://a.b/c`). A word with a colon is always a field.
- After the colon, `>=`, `<=`, `>` or `<` is an operator; the rest of the word is the
  value. A quoted value is never an operator.
- The bare word `or`, in any case, is the keyword. `"or"` is a tag.
- A string runs from `"` to the next unescaped `"`. Inside it `\"` is a quote and `\\` a
  backslash; a backslash before anything else stands for itself. Outside a string a
  backslash is a word character.
- Nesting of groups and negations together is limited to 32 levels.

Tolerance: every input yields tokens that tile it exactly, a tree, and a list of errors.
A missing operand is a `Missing` node. Error kinds: unterminated string, missing operand
(after `-`, either side of `or`, inside `()`), missing key (`:x`), missing value (`k:`,
`k:>`), unclosed group, unexpected `)`, nested too deep. Parentheses leave no node of
their own: they show only in the shape of the tree and the canonical text writes the
ones the shape needs.

Spans and the cursor are byte offsets into the UTF-8 input. A cursor that is past the
end or inside a character is moved back to the nearest boundary.

The set expected at a cursor depends only on the text before it. It is reported with the
span and text typed so far of the thing being edited (unescaped when inside quotes) and
the span of the whole token under the cursor.

## Acceptance checks

- [ ] `cargo test -p hoard-query` passes, and its tests include:
  - [ ] a table of inputs with the tree and errors each gives, covering every production,
    every lexical rule above, every error kind with its position, and the design's
    example `cat -dog (rating:>=4 or type:video) added:>2026-01`;
  - [ ] every string up to a fixed length over the grammar's significant characters:
    no panic, the tokens tile the input, every node's span lies inside its parent's,
    siblings are in order and do not overlap, every error's span lies inside the input;
  - [ ] the same invariants for arbitrary Unicode strings (proptest);
  - [ ] the cursor query at every byte offset of arbitrary strings, offsets inside a
    character and past the end included: no panic, spans inside the input;
  - [ ] 100,000 nested `(` and 100,000 `-` return a "too deep" error without
    overflowing the stack;
  - [ ] round trip: a generated error-free tree, printed and parsed, is the same tree,
    and printing it again gives the same text;
  - [ ] the expected set agrees with the parser: appending a sample of anything in the
    set adds no error at or after the cursor, and in a gap between terms appending a
    sample of `or`, `)`, `-` or `(` that is not in the set does;
  - [ ] a table of cursor positions with the set, typed text and token span each gives.
- [ ] `cargo tree -p hoard-query -e normal` prints only `hoard-query`: no runtime
  dependency.
- [ ] `docs/design/search-and-viewing.md` holds the grammar, the lexical rules, the
  error kinds, the cursor contract, the canonical text and the sorting answer; the
  sorting row is gone from the open questions in `docs/design/README.md` and the row
  for query keys names what `search-execution` still decides.
- [ ] `docs/design/dependencies.md` records proptest.
- [ ] `cargo xtask check --for-main` passes.

## Out of scope

- Validation against the schema, and running a query: `search-execution` (the table
  above).
- The names of the keys: `search-execution`, after `item-model` fixes the fields.
- Suggestions (matching tags and keys against the typed text, ranking, the text to
  insert), the chips model, and exporting any of this through UniFFI: the core's query
  editing, placed when the view-model slices are cut again after the interaction model.
- Wiring `hoard-query` into `hoard-core` or `hoard-server`. No other crate changes.
- A limit on a query's length: the API's, in `search-execution`.

## Plan

1. Tokens and the lexer, test-first: token kinds, spans, strings and escapes, the
   word-splitting rules. Tiling test over all short strings.
2. The tree, the parser and its errors, test-first from the table: productions first,
   then each tolerance rule, then the nesting limit.
3. The printer and the quoting rule (`is_valid_key`, when a name or value needs
   quotes), with the round-trip property. Adds proptest as a dev-dependency.
4. The cursor query, test-first from its table, then the agreement property against the
   parser.
5. The remaining properties over arbitrary strings; the deep-nesting test.
6. Design files: the grammar into `search-and-viewing.md`, the open-questions table,
   the note on field keys in `data-model.md`, proptest in `dependencies.md`.
7. `cargo xtask check`, an independent review of the diff by a subagent on Fable, then
   the `finish-slice` skill.

## Decisions made here

All from the owner, 2026-12-08, each confirming the recommended option. None was
contested, so no decision record is written. They go into
[search-and-viewing.md](../design/search-and-viewing.md#query-language) unless noted.

- **Sorting** is given outside the query text. The language has no sort syntax; how a
  sort is written in the API and kept by a smart collection is `search-execution`'s.
- **A word with a colon is always `key:value`.** The parser knows no schema. A tag that
  contains a colon is written in quotes.
- **`or` is the only reserved word**, in any case.
- **Whitespace, `(`, `)` and `"` always end a word**; a name containing one is quoted.
  No balanced parentheses inside words.
- **The four comparison operators of the design** and no others. Ranges and lists inside
  a value are left to `search-execution`, since a value is raw text to the parser.
- **Backslash escapes** inside quotes: `\"` and `\\`.
- **The canonical printer is part of this slice.**
- **proptest 1.12.0** as a dev-dependency of `hoard-query`, default features off
  ([dependencies.md](../design/dependencies.md)).

Chosen by the session, shown to the owner with the plan: negation needs its operand
directly after the `-`; parentheses leave no node in the tree; spans are byte offsets;
nesting is limited to 32 levels; an empty quoted name is not a syntax error (validation
rejects it); `hoard-query` exposes `is_valid_key` so `custom-fields` can refuse a key
the language cannot write.

## State

Slice file written; waiting for the owner's approval of the plan. No code yet.

## Next step

On approval, step 1 of the plan: write the lexer's tests in
`crates/hoard-query/src/lexer.rs`, then the lexer.
