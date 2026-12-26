# Strings

Every piece of the apps' user-facing text lives in one catalog in the repository,
`strings/catalog.toml`, and each platform's string files are generated from it
([decision 0017](../decisions/0017-strings-in-a-toml-catalog.md)). The server's command
line writes its English in its own code, and the desktop file repeats the app's name.
English only for now, structured so other languages can be added.

## Editing copy

1. Edit `strings/catalog.toml`.
2. Run `cargo xtask strings`, which rewrites the generated files.
3. Commit the catalog and the generated files together.

`cargo xtask check` runs a `strings` step first. It fails when the catalog breaks a rule
below, naming each key and what is wrong with it, or when a generated file differs from
what the catalog generates, naming the file and saying to run `cargo xtask strings`.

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
| `dialog` | `true` for a label that opens something asking for more before the action is done: GNOME adds an ellipsis, and Windows will |
| `gnome`, `android`, `windows` | That platform's form, in place of the one derived from `text`, where the rule is wrong. `windows` is not built yet ([below](#the-windows-file)): the check refuses it |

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
- `dialog`, `gnome`, `android` and `windows` go only with `text`, not with a plural; `label` goes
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
| Windows, designed and not built | `Strings.g.cs`, in the app's project under `windows/` | `Strings.<Key>`, `Strings.<Key>(args…)`; `{x:Bind local:Strings.<Key>}` in XAML |

Each says at the top that it is generated, and none is edited by hand. Arguments
are passed in the order `args` declares them. On Android a plural takes the count
twice: first on its own, to choose the form, then among the arguments, even when `count`
is the only one (`pluralStringResource(R.plurals.items_selected, n, n)`); without the
arguments the text is not formatted and a `%` would show doubled. A key the catalog lacks fails to compile on every platform,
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

### The Windows file

**Designed, not built.** Settled by the `design-windows` slice (owner, 2026-12-24,
[decision 0096](../decisions/0096-the-windows-apps-strings-are-a-generated-c-sharp-class.md));
the generator's third output, the `windows` field and the rules below are built by the
slice that builds the Windows app's first screen ([windows.md](windows.md#strings)).

One C# file, `Strings.g.cs`, holding one static class, `Strings`, with the text
compiled in, as the GNOME module has it. The app reads no resource file at run time and
has no `.resw`: Windows' resource system has no plurals and no arguments, and it fails
on a missing key only when the string is asked for.

- **A member per key**, named by the key in Pascal case (`upload_progress` is
  `UploadProgress`), documented with the note. A string without placeholders is a
  static property returning `string`. Any other is a static method taking `string` for
  a text placeholder and `ulong` for a number, which is what the core's bindings give
  C# for the `u64` the GNOME module takes, in the order `args` declares them, its
  parameters named by the placeholders in camel case. A plural chooses `one` when the
  count is 1.
- **A number** is written in digits with nothing between them, whatever Windows'
  region is set to (the invariant culture), as GNOME writes it.
- **Capitals:** Windows takes `text` as it is, as Android does: sentence case is
  Windows' own guidance. A `dialog` label ends in "…", as on GNOME. A key's `windows`
  form replaces the derived one, for a word Windows says otherwise ("this PC", "sign
  in", "Settings").
- **What code and XAML call:** `Strings.AddFiles` and `Strings.UploadProgress(done,
  total)` in C#; `{x:Bind local:Strings.AddFiles}` in XAML, which is checked when the
  XAML is compiled. A key the catalog lacks fails the build, as on the other platforms.
  WinUI 3 has no `x:Static`, and `x:Bind` is documented for a static function; whether
  it reads a static property the same way was not confirmed. The first slice with XAML
  tries it, and if it does not, every key is generated as a method. `x:Bind` needs a
  page or control with code behind it, so XAML that has none (a style, a bare resource
  dictionary) takes its text from code.
- **Text** is written as ordinary C# string literals, with `\"`, `\\` and `\n`
  escaped and everything else as it is.
- **Rules the check gains:** no two keys give the same C# name (`tag_1` and `tag1`
  both give `Tag1`), and no two placeholders of one key the same parameter name; no key gives the class's own name or a member every C# object has
  (`strings`, `equals`, `to_string`, `get_type`, `get_hash_code`, `finalize`,
  `memberwise_clone`, `reference_equals`). C#'s keywords need no rule: a member in
  Pascal case is never one, and a parameter whose name is one is written with `@`.
- **The file** begins with `// <auto-generated/>`, which also keeps C#'s analysers off
  it, and enables nullable annotations. It is UTF-8 with no byte order mark, and its
  lines end in a line feed on every system: a `.gitattributes` entry gives it
  `eol=lf`, so a checkout on Windows does not rewrite it. The check that a generated
  file is current compares bytes and runs in the Linux `check` job, as it does today;
  the `windows` job's check of the file is that it compiles.
- **The package's manifest** holds the app's name as plain text. It is not generated
  from the catalog.

## Open

- **Other languages.** A file per locale beside the catalog holding only the texts, a
  locale chosen at start in the generated Rust and C#, CLDR plural rules there (Android brings
  its own), and how a translator would work on it.
