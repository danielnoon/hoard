# 0096: The Windows app's strings are a generated C# class, not Windows resources

- Date: 2026-12-24
- Status: Accepted

## Context

Each platform's strings are generated from one catalog
([decision 0017](0017-strings-in-a-toml-catalog.md)). The Windows app needs a third
generated file, whose format [strings.md](../design/strings.md) left open. Read on
2026-12-23: Windows' resource files (`.resw`) hold plain strings with no plurals and no
arguments; a key that is missing is found when the string is asked for, not when the
app is built; and binding one to a control by `x:Uid` wants keys shaped as a name and
a property. The catalog has 619 keys, 25 of them plurals and 137 with arguments.

## Decision

The owner chose, on 2026-12-24, as recommended: **one generated C# file,
`Strings.g.cs`, with the text compiled in**, as the GNOME app's Rust module has it. A
member per key, a method for a string with arguments or a plural; XAML binds to it with
`x:Bind`. Over `.resw` resources alone, and over `.resw` with a generated class of
accessors over it.

## Consequences

- A key the catalog lacks fails the build on Windows, as on the other platforms, in
  code and in XAML.
- Plurals and arguments work as they do on GNOME, in code the generator writes.
- Nothing of Windows' resource system is used, so adding a language later is the
  catalog's to design for all three platforms at once
  ([strings.md](../design/strings.md#open)), not Windows' own machinery's.
- Whether `x:Bind` reads a static property was not confirmed. If it does not, every key
  is a method. The first Windows slice with XAML finds out.
- The check gains rules for names that collide in C#, and the file keeps line feeds on
  Windows through `.gitattributes`
  ([strings.md](../design/strings.md#the-windows-file)).
