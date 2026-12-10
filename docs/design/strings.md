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
| `text` | The string, when it has one form |
| `one`, `other` | The string's two English plural forms, instead of `text` |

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
- Unknown fields are refused.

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

- **Capitals that differ between the apps.** GNOME's headings and buttons capitalise
  each main word, and end in an ellipsis when they open a dialog; Android's are in
  sentence case with none
  ([decision 0043](../decisions/0043-android-design-settles-three-points.md)). So a
  text both apps show ("Open in Another App…", "Open in another app") needs two forms
  under one key, or a rule that derives one from the other. `android-foundation`, the
  first slice to write Android's form of a text, chooses, with the owner.
- **Other languages.** A file per locale beside the catalog holding only the texts, a
  locale chosen at start in the generated Rust, CLDR plural rules there (Android brings
  its own), and how a translator would work on it.
