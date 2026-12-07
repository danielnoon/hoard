# Hoard

A self-hosted collection manager: a place to gather media you have collected, organize
it with your own tags and collections, and browse, search and view it from a desktop and
a phone.

**Status:** early. The design is written down and the repository is scaffolded; the
crates are empty. [`docs/ROADMAP.md`](docs/ROADMAP.md) says what is being built next.

## What is here

| Path | What |
|---|---|
| `crates/hoard-server` | The server: one Rust binary with an embedded database and a file store |
| `crates/hoard-core` | The client core shared by the native apps |
| `crates/hoard-api`, `crates/hoard-query` | Types and the query language shared by server and core |
| `crates/hoard-gnome` | The GNOME app (GTK4 and libadwaita) |
| `crates/hoard-import-wtag` | Importer for wtag libraries |
| `android/` | The Android app (Kotlin and Jetpack Compose), not started |
| `xtask/` | Repository tasks |
| `docs/` | Design documents, decision records and the roadmap |

Start with [`docs/design/overview.md`](docs/design/overview.md).

## Checking a change

```bash
cargo xtask check
```

This runs everything CI runs: formatting, lints, tests and the dependency licence check.
It needs rustup, which installs the pinned toolchain by itself, and
[cargo-deny](https://github.com/EmbarkStudios/cargo-deny). Details are in
[`docs/design/tooling.md`](docs/design/tooling.md).

## Licence

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual
licensed as above, without any additional terms or conditions.
