# 0016: Strings live in a TOML catalog edited by hand, with no export or apply

- Date: 2026-12-08
- Status: Accepted

## Context

The design already said that every user-facing string lives in one key-based catalog in
the repository, that each platform's string files are generated from it, and that
`xtask` would **export** the catalog to a flat file for editing and **apply** the edited
file back. The catalog's file format was left open until the `strings-catalog` slice.
The owner's aim is to edit English copy conveniently.

Three formats were weighed for the catalog, on plurals and placeholders on both
platforms, on how the GNOME app loads strings, on generating Android's `strings.xml`, and
on editing by hand:

- **Fluent** (`.ftl`): rich selectors and CLDR plurals, read by translation tools. Android
  can express only a subset of it (a choice on one number), so `xtask` would parse Fluent
  and reject the rest, and the GNOME app would load it at run time with fluent-bundle or
  through generated code.
- **gettext PO**: GNOME's own mechanism, but keyed on the English text, so a key-based
  catalog fits awkwardly, and plural rules are a C expression in the header.
- **A TOML catalog of our own**: per key the English text or plural forms, a note, and
  typed named placeholders. Small and entirely under our control; translation tools do
  not read it directly.

## Decision

The catalog is `strings/catalog.toml`, in a format of our own
([strings.md](../design/strings.md)). The owner chose it on 2026-12-08 over Fluent and
PO.

Asked how the export file should look, the owner said they are comfortable editing the
catalog itself. Export and apply are dropped: the owner edits `strings/catalog.toml`,
runs `cargo xtask strings`, and the `strings` step of `cargo xtask check` rejects an
invalid catalog, which gives the protection apply would have given (a broken or unknown
placeholder). The owner chose to land this change of design in the slice's own pull
request, since no code implemented export or apply.

The GNOME app gets a generated Rust module with one function per key rather than a run
time loader, and Android gets a generated `strings.xml`.

## Consequences

- An unknown key fails to compile on both platforms, so no separate check for keys used
  in code is needed.
- The GNOME app reads no string file at run time, and the English text is compiled in.
- Placeholders are declared with a type and an order, because Android's format strings
  are positional and typed; the order is the argument order on both platforms.
- Adding a language later needs a file per locale, a choice of locale at run time in the
  generated Rust, and CLDR plural rules there. A translation tool would need an export to
  a format it reads, or a converter; neither exists now.
- The owner edits TOML quoting by hand. A mistake that still parses (a placeholder
  misspelt) is caught by the check and names the key; a TOML syntax error is reported
  with its line.
