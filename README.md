# Hoard

A self-hosted collection manager: a place to gather media you have collected, organize
it with your own tags and collections, and browse, search and view it from a desktop and
a phone.

**Status:** early. The design is written down, the repository and its checks are in
place, and the Android app builds the core into an APK; the server, the core and both
apps are still to be written. [`docs/ROADMAP.md`](docs/ROADMAP.md) says what is being
built next.

## What is here

| Path | What |
|---|---|
| `crates/hoard-server` | The server: one Rust binary with an embedded database and a file store |
| `crates/hoard-core` | The client core shared by the native apps |
| `crates/hoard-api`, `crates/hoard-query` | Types and the query language shared by server and core |
| `crates/hoard-gnome` | The GNOME app (GTK4 and libadwaita) |
| `crates/hoard-import-wtag` | Importer for wtag libraries |
| `android/` | The Android app (Kotlin and Jetpack Compose): a skeleton that builds and loads the core |
| `strings/` | Every user-facing string, in one catalog |
| `crates/hoard-uniffi-bindgen` | The generator of the Android app's Kotlin bindings |
| `xtask/` | Repository tasks |
| `docs/` | Design documents, decision records and the roadmap |

Start with [`docs/design/overview.md`](docs/design/overview.md).

## Checking a change

```bash
cargo xtask check
```

This runs everything CI runs: the strings catalog, formatting, lints, tests, the
dependency licence check and the Android build. It needs rustup, which installs the
pinned toolchain by itself, [cargo-deny](https://github.com/EmbarkStudios/cargo-deny),
and for the Android step the Android toolchain; `--skip android` leaves that step out.
Details are in [`docs/design/tooling.md`](docs/design/tooling.md).

## Licence

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual
licensed as above, without any additional terms or conditions.
