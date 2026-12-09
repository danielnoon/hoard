# Slice: query-parser

- Milestone: M1
- Design areas: [search-and-viewing.md](../design/search-and-viewing.md#query-language),
  [data-model.md](../design/data-model.md#fields) (what a field's key may look like),
  [dependencies.md](../design/dependencies.md), [README.md](../design/README.md#open-questions)
- Model: large, set by the tolerance rules (what tree a broken or half-typed input
  becomes) and the contract of the set expected at the cursor, which is subtle
  correctness. Run on: Fable 5.2 (plan); Opus 5.5 (implementation, owner's choice,
  2026-12-08, by switching this session's model after approving the plan)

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
unary = "-" unary | primary              whitespace may follow the "-"
primary = "(" or ")" | field | tag
tag   = WORD | STRING
field = KEY ":" OP? ( VALUE | STRING )   no whitespace inside
OP    = ">" | ">=" | "<" | "<="
```

Lexical rules:

- Whitespace (Unicode), `(`, `)` and `"` end a word. Everything else is a word character.
- A `-` at the start of a word, or standing alone, is negation; anywhere else it
  belongs to the word (`sci-fi`, `2026-01`, `rating:-1`). `- cat` and `-cat` are the
  same query.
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

An empty quoted tag (`""`) is not a syntax error. The tree keeps it, so chips and the
cursor see it, and `search-execution` drops it: a dropped term is as if it were absent
(an `or` with one side absent is the other side, the negation of an absent term is
absent, a query of absent terms matches everything). Validation may point it out but
never refuses the query for it. Whether an empty quoted value (`title:""`) means "has no
title" is `search-execution`'s.

## Shape of the crate

The public API, fixed here so the implementation follows it. Names may be adjusted
where Rust convention asks; the structure may not without the owner.

- `Span { start: usize, end: usize }`, `Copy`, byte offsets, `start <= end`.
- `Token { kind: TokenKind, span: Span }`. `TokenKind`: `Whitespace`, `OpenParen`,
  `CloseParen`, `Minus`, `Or`, `Word` (a tag), `String { terminated: bool }`, `Key`,
  `Colon`, `Operator(CompareOp)`, `Value`. A field is lexed into its parts: `Key`?
  `Colon` `Operator`? (`Value` | `String`)?. Tokens are never empty and tile the input:
  consecutive, from 0 to its length. A missing key is a `Colon` with no `Key` before it.
- `CompareOp`: `Gt`, `Ge`, `Lt`, `Le`.
- `Text { text: String, span: Span, quoted: bool }`: a name or value as written (`text`
  unescaped) with the span of its token.
- `Expr { span: Span, kind: ExprKind }`. `ExprKind`:
  - `And(Vec<Expr>)` and `Or(Vec<Expr>)`, each with at least two children; a single
    term is never wrapped;
  - `Not(Box<Expr>)`;
  - `Tag(Text)`;
  - `Field { key: Option<Text>, op: Option<CompareOp>, value: Option<Text> }`, `None`
    where the text is missing;
  - `Missing`: an operand that is not there, with an empty span where it was expected.
  A node's span covers the outermost parentheses around it, so a chip's text can be
  replaced whole. Children's spans lie inside the parent's, in order, not overlapping.
- `SyntaxError { kind: SyntaxErrorKind, span: Span }`. `SyntaxErrorKind`:
  `UnterminatedString`, `MissingOperand`, `MissingKey`, `MissingValue`, `UnclosedGroup`,
  `UnexpectedCloseParen`, `TooDeep`. Typed codes only: no English text in the crate,
  since copy lives in the strings catalog ([strings.md](../design/strings.md)). A missing
  thing's error has an empty span where it was expected; `UnclosedGroup` has the span of
  the `(`, `UnexpectedCloseParen` of the `)`, `UnterminatedString` from the `"` to the
  end, `TooDeep` of the token that went over. Errors are in order of position.
- `parse(&str) -> Parsed { tokens: Vec<Token>, root: Option<Expr>, errors:
  Vec<SyntaxError> }`. `root` is `None` when the input holds nothing but whitespace and
  unexpected `)`.
  An unexpected `)` is skipped. Past the nesting limit there is one `TooDeep` error,
  the extra `(` and `-` are treated as absent and their matching `)` consumed
  silently; the parser never recurses past the limit and stays linear in the input.
- `to_text(&Expr) -> String`: canonical text. Terms joined by one space, alternatives
  by ` or `, negation as `-` touching its operand, parentheses only where the shape
  needs them (an `Or` inside an `And` or a `Not`, an `And` inside a `Not`, and an `And`
  in an `And` or an `Or` in an `Or`, which parsing `a (b c)` gives), names and
  values quoted only when they must be. Output for a tree holding `Missing` is
  unspecified but never panics.
- `needs_quotes_as_tag(&str)`, `needs_quotes_as_value(&str)`, `is_valid_key(&str)`: the
  quoting rules the printer uses, public so `custom-fields` can refuse a key the
  language cannot write. A key is valid when it is non-empty, holds no whitespace,
  `(`, `)`, `"` or `:`, and does not start with `-`.
- `expected_at(&str, cursor: usize) -> Expected { set: Vec<Expectation>, typed: String,
  editing: Span, token: Option<Span> }`. `Expectation`: `Tag`, `Key`, `Operator`,
  `Value { key: String }`, `Or`, `Not`, `OpenGroup`, `CloseGroup`. `editing` runs from
  the start of the thing being typed to the cursor (empty in a gap); `typed` is its text,
  unescaped inside quotes. A cursor at the end of a word or string is editing it. `Or`
  is offered in a gap after a complete operand and while the typed word is a prefix of
  `or` after one; `CloseGroup` only with a group open and a complete operand before it;
  `Operator` only right after `key:`. (Not after a `>` that could still become `>=`:
  there the thing being edited would be the `>`, and taking a value suggestion would
  replace it.) `Not` and `OpenGroup` only while the nesting limit allows them.
- Agreement, the property the cursor tests hold it to: for each expectation in the set,
  replacing the typed text with a sample of it (`t`, `k:v`, `>=4`, `4`, `or t`, `-t`,
  `(t)`, `)`) leaves no error whose span starts at or after `editing.start`.
- No runtime dependency. Lexer, parser, printer and cursor in their own modules.

## Acceptance checks

- [x] `cargo test -p hoard-query` passes, and its tests include:
  - [x] a table of inputs with the tree and errors each gives, covering every production,
    every lexical rule above, every error kind with its position, and the design's
    example `cat -dog (rating:>=4 or type:video) added:>2026-01`;
  - [x] every string up to a fixed length over the grammar's significant characters:
    no panic, the tokens tile the input, every node's span lies inside its parent's,
    siblings are in order and do not overlap, every error's span lies inside the input;
  - [x] the same invariants for arbitrary Unicode strings (proptest);
  - [x] the cursor query at every byte offset of arbitrary strings, offsets inside a
    character and past the end included: no panic, spans inside the input;
  - [x] 100,000 nested `(` and 100,000 `-` return a "too deep" error without
    overflowing the stack;
  - [x] round trip: a generated error-free tree, printed and parsed, is the same tree,
    and printing it again gives the same text;
  - [x] the expected set agrees with the parser: appending a sample of anything in the
    set adds no error at or after the cursor, and in a gap between terms appending a
    sample of `or`, `)`, `-` or `(` that is not in the set does;
  - [x] a table of cursor positions with the set, typed text and token span each gives.
- [x] `cargo tree -p hoard-query -e normal` prints only `hoard-query`: no runtime
  dependency.
- [x] `docs/design/search-and-viewing.md` holds the grammar, the lexical rules, the
  error kinds, the cursor contract, the canonical text and the sorting answer; the
  sorting row is gone from the open questions in `docs/design/README.md` and the row
  for query keys names what `search-execution` still decides.
- [x] `docs/design/dependencies.md` records proptest.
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
7. `cargo xtask check`, an independent review of the diff by a subagent on Fable (the
   largest model on the `Model` line), then the `finish-slice` skill.

## Decisions made here

All from the owner, 2026-12-08. The first eight confirm the recommended option and need
no record; the two that changed the session's proposals are decisions 0021 and 0022.
They go into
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

- **Whitespace may follow a `-`**: `- cat` is NOT cat (owner's change to the session's
  proposal that the `-` must touch its operand).
- **An empty quoted tag is dropped, not refused** (owner, on the session's proposal that
  validation reject it): see the grammar section above.
- **The implementation runs on Opus.** The independent review still runs on Fable, the
  largest model on the `Model` line.

Chosen by the session and accepted with the plan: parentheses leave no node in the
tree; spans are byte offsets; nesting is limited to 32 levels; `hoard-query` exposes
`is_valid_key` so `custom-fields` can refuse a key the language cannot write.

## State

Steps 1 to 6 done (2026-12-08). `hoard-query` has the lexer, parser, printer and cursor
query, each written test-first; 49 unit tests and 8 property tests pass, clippy is
clean. The property tests were checked against deliberate mutations: a wrong quoting
rule failed the round trip, and offering `)` with no operand before it, or reading a
stray `)` after `-` wrongly, failed the agreement check. proptest's regressions file
holds the first of those cases and is checked in. The design files hold the grammar.

Departures from the shape above, made while implementing and written into it: no
`Operator` after `>`; `root` is `None` for stray `)` too; parentheses are kept for an
`And` in an `And` and an `Or` in an `Or`.

## Next step

Step 7: `cargo xtask check`, then an independent review of the diff on Fable (the slice
file and the diff, not the session's conclusions), then the `finish-slice` skill.
