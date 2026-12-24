# Strings

Every piece of user-facing text lives in one catalog in the repository,
`strings/catalog.toml`, and each platform's string files are generated from it
([decision 0017](../decisions/0017-strings-in-a-toml-catalog.md)). English only for now,
structured so other languages can be added.

## Editing copy

1. Edit `strings/catalog.toml`.
2. Run `cargo xtask strings`, which rewrites the generated files.
3. Commit the catalog and the generated files together.

`cargo xtask check` runs a `strings` step first. It fails when the catalog breaks a rule
below, or when a generated file differs from what the catalog generates; the message
names the key or the file and says to run `cargo xtask strings`.

There is no export or apply: the catalog is meant to be edited by hand.

## The catalog

One TOML table per key. Generated files keep the catalog's order, so related strings are
kept together in it.

```toml
[app_name]
note = "The app's name: launcher, window title, about screen"
text = "Hoard"

[upload_progress]
note = "Upload queue header while files are uploading"
args = { done = "number", total = "number" }
text = "{done} of {total} files uploaded"

[tag_added]
note = "Toast after adding a tag to the selected items"
args = { tag = "text", count = "number" }
one = "Added {tag} to one item"
other = "Added {tag} to {count} items"
```

| Field | Meaning |
|---|---|
| `note` | Required. Where the string appears, for whoever edits it |
| `args` | The placeholders, in order, each `"text"` or `"number"` (a whole number) |
| `text` | The string, when it has one form, in sentence case |
| `one`, `other` | The string's two English plural forms, instead of `text` |
| `label` | `true` for a heading, a button, a menu item or a tooltip: raised to title case where the platform uses it ([below](#capitals)); on a plural, both forms are raised |
| `dialog` | `true` for a label that opens something asking for more before the action is done: GNOME adds an ellipsis |
| `gnome`, `android` | That platform's form, in place of the one derived from `text`, where the rule is wrong |

Rules the check enforces:

- A **key** is lowercase ASCII letters, digits and single underscores, starts with a
  letter, does not end with an underscore, and is not a Rust, Kotlin or Java keyword. A
  placeholder's name follows the same rule.
- A **placeholder** is written `{name}` and must be declared in `args`. `{{` and `}}`
  stand for literal braces.
- Every form uses every declared placeholder, except that a plural's `one` form may leave
  out `{count}` ("Added {tag} to one item").
- A **plural** has `one` and `other`, no `text`, and declares `count = "number"`. The
  count chooses the form.
- **Text** is not empty, has no whitespace at its start or end and no two spaces in a
  row, because Android trims the ends and collapses runs of spaces. Line breaks are
  allowed, blank lines too; no other control character is, a tab included.
- A **note** is not empty and holds no control character but line breaks, since it
  becomes an XML comment and a doc comment.
- `dialog`, `gnome` and `android` go only with `text`, not with a plural; `label` goes
  with either. `dialog` only with `label`, on a text that does not already end in "…"
  or "...". A `label`'s text holds no line break. An override uses the same placeholders
  as `text` and differs from the form it replaces, so an override the rule has caught up
  with is removed.
- Unknown fields are refused.

### Capitals

A text is written in sentence case, which is Material's, Fluent's and most of the web's
guidance and can be raised to title case by a rule, where title case cannot be lowered
reliably ([decision 0055](../decisions/0055-strings-are-written-in-sentence-case.md)).

- **Android** takes `text` as it is.
- **GNOME** takes `text` as it is, except for a `label` (a plural's `one` and `other`
  each), which it raises to the HIG's header capitalization: each word, and each part of
  a word split by a hyphen, a slash or an en dash ("Show/Hide", "A–Z"), starts with a
  capital, except these short function words when they are neither the first nor the last
  word: a, an, and, as, at, but, by, for, in, nor, of, off, on, or, per, so, the, to,
  via, yet. Punctuation around a word is ignored when it is looked up in the list ("on,"
  and "(and" are small words). A word that does not start with a lowercase letter, a
  placeholder included, is left as it is, as is a word or part that has a capital later
  in it ("iPhone"). Each part of a split word is judged on its own, by its own first
  letter and its own later capitals: "wi-Fi" gives "Wi-Fi", "iPhone-ready" gives
  "iPhone-Ready", and in "(mon–fri)" only "fri" is raised. A `dialog` label then ends
  in "…".
- The HIG also capitalises a short word of the list when it is part of a verb ("Turn
  On Sharing", where the rule gives "Turn on Sharing"). The rule cannot tell a part of
  speech; where it is wrong, the key carries the platform's own form
  (`gnome = "Turn On Sharing"`). A word outside the list is already capitalised:
  "set up" gives "Set Up", so `gnome = "Set Up"` would be refused as the derived form.

## Generated files

| Platform | File | What code calls |
|---|---|---|
| Android | `android/app/src/main/res/values/strings.xml` | `stringResource(R.string.<key>, args…)`, `pluralStringResource(R.plurals.<key>, count, args…)`; `@string/<key>` in XML |
| GNOME | `crates/hoard-gnome/src/strings.rs` | `strings::<key>(args…)` |

Both say at the top that they are generated, and neither is edited by hand. Arguments
are passed in the order `args` declares them. On Android a plural takes the count
twice: first on its own, to choose the form, then among the arguments, even when `count`
is the only one (`pluralStringResource(R.plurals.items_selected, n, n)`); without the
arguments the text is not formatted and a `%` would show doubled. A key the catalog lacks fails to compile on both platforms,
which is the check that code uses only known keys.

**Android.** A plain string becomes `<string>`, a plural `<plurals>` with `one` and
`other` items, each preceded by its note as a comment. A placeholder becomes a
positional format specifier, `%1$s` for text and `%1$d` for a number, numbered by its
place in `args`. The text is escaped for Android resources: `\'`, `\"`, `\\`, `\n`, a
leading `@` or `?`, and `&`, `<` and `>` for XML. A `%` is written `%%` in a string with
placeholders; a string without any is marked `formatted="false"` when it holds a `%`.

**GNOME.** The module has one function per key, documented with the note. A string
without placeholders returns `&'static str`; any other returns `String`, taking `&str`
for a text placeholder and `u64` for a number. A plural chooses `one` when the count is 1.
The generator formats the module with `rustfmt`, so the `fmt` step accepts it. The module
allows dead code, since a platform uses only some of the strings, and turns clippy's
default lints off, since generated code can trip them for a valid catalog (eight
placeholders, a plural whose two forms are the same). The app reads no string
file at run time.

## Open

- **A third platform.** The Windows app ([windows.md](windows.md#strings)) needs a
  generated file of its own and a `windows` override beside `gnome` and `android`. It
  writes in sentence case, so no capitals are derived. The `design-windows` slice
  settles the file's format, and what line endings do to the check that a generated
  file is current.
- **Other languages.** A file per locale beside the catalog holding only the texts, a
  locale chosen at start in the generated Rust, CLDR plural rules there (Android brings
  its own), and how a translator would work on it.
