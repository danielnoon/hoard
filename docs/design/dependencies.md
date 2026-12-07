# Dependencies

Which library fills which slot, and why. Versions were checked against crates.io,
Maven and upstream repositories on **2026-12-06**; re-check before adding each one,
since this is a record of a decision and not a lock file.

The project is MIT/Apache-2.0. A dependency under GPL or AGPL is not acceptable. LGPL is
acceptable only when dynamically linked or run as a separate program.

Every significant new dependency is put to the owner as a question with alternatives
before it is added.

## Server

| Slot | Choice | Version seen | Why |
|---|---|---|---|
| HTTP framework | axum, tower-http | 0.8.9, 0.7.1 | Built-in event streams and streaming bodies; tower-http serves files with range requests; largest ecosystem |
| OpenAPI | utoipa, utoipa-axum | 6.0.0, 0.3.0 | Generated from the shared types; current with axum 0.8 |
| SQLite | rusqlite (bundled) | 0.43.0 | Bundles SQLite with FTS5; direct control; queries are dynamic so compile-time-checked macros add little |
| Migrations | rusqlite_migration | 2.9.0 | Pairs with rusqlite |
| Jobs | Own table and workers | | Enqueue in the same transaction as the change; the one mature crate needs sqlx |
| Still images | image, fast_image_resize, jxl-oxide | 0.25.10, 6.2.0, 0.12.6 | Mostly pure Rust, easy to build everywhere |
| AVIF decode | dav1d through the image crate | | Needs the C library |
| HEIC | libheif-rs, optional feature | 3.0.0 | LGPL C library, dynamically linked, off by default |
| Thumbnail format | AVIF through image (ravif, rav1e) | 0.25.10 (0.13.0, 0.8.1) | Owner's choice: smallest files. Measured 2026-12-06: 12 % smaller than WebP at equal quality over a photo-heavy mix (about the same on opaque photos), about 2.4× the CPU per item ([server.md](server.md#measured-thumbnail-cost)) |
| Video and audio | Spawn ffmpeg and ffprobe | | No licence entanglement; present in the GNOME 51 Flatpak runtime; distro package in a container |
| Metadata | nom-exif, lofty; kamadak-exif as fallback | 3.8.0, 0.26.0, 0.6.2 | Pure Rust; covers images, MP4/MOV/MKV and audio tags |
| Uploads | tus protocol, own implementation | | Owner's choice of an open standard. No Rust server or client crate is mature |
| Hash | blake3 | 1.8.9 | Much faster than SHA-256 on large files; IDs carry the algorithm |
| Query parser | Hand-written | | Small grammar; needs tolerant trees and expected-at-cursor sets |

## Core

| Slot | Choice | Version seen | Why |
|---|---|---|---|
| Kotlin bindings | UniFFI | 0.33.0 | Mature; async as suspend functions; Kotlin can implement Rust traits. No stream type |
| HTTP | Platform client behind a trait | | Owner's choice. reqwest 0.13.5 on desktop, OkHttp on Android |
| Event-stream parsing | A transport-agnostic parser plus own reconnect logic | | The popular reqwest add-on is stuck on reqwest 0.12 |

## GNOME

| Slot | Choice | Version seen | Why |
|---|---|---|---|
| Toolkit | gtk4, libadwaita | 0.11.5, 0.9.2 | Tracks GTK 4.24 and libadwaita 1.10; GNOME Platform runtime 51 |
| Images | glycin | 4.0.5 | Sandboxed; handles GIF, APNG, WebP, AVIF, HEIF, JXL; MPL/LGPL used as a library |
| Playback | gstreamer-rs, gst-plugin-gtk4 | 0.25.4, 0.15.2 | Custom HTTP headers, seeking, hardware decoding |
| Background portal | ashpd | 0.14.3 | Request background running and autostart |

## Android

| Slot | Choice | Version seen | Why |
|---|---|---|---|
| Rust build | cargo-ndk from a Gradle task | 4.1.2 | No plugin to wait on |
| Images | Coil 3 | 3.6.3 | Compose-native; auth headers; animated formats; zoom companion (Telephoto 0.19.0) |
| Playback | AndroidX Media3 | 1.11.1 | Standard; background audio through a media session service |
| QR scanning | CameraX, zxing-cpp | 1.7.0, 3.2.1 | Open source; no Play Services |
| Background work | WorkManager | 2.12.0 | Reliable uploads as a foreground data-sync task |

## Tooling

Build and CI tools. None of these ships in Hoard. How they are used:
[tooling.md](tooling.md).

| Slot | Choice | Version seen | Why |
|---|---|---|---|
| Rust toolchain | Exact pin in `rust-toolchain.toml` | 1.100.1 | A new compiler's lints never fail an unrelated pull request |
| Licence check | cargo-deny | 0.22.3 | Allow-list with per-crate exceptions; can later check advisories and duplicates |
| xtask arguments | clap (derive) | 4.6.10 | Owner's choice. Subcommands and help for a task runner that will grow |
| CI: cargo-deny | EmbarkStudios/cargo-deny-action | v2.1.5 | Owner's choice. Bundles cargo-deny 0.22.2 |
| CI: build cache | Swatinem/rust-cache | v2.9.3 | The usual Rust cache action. LGPL-3.0 itself, run as a separate program |
| CI: checkout | actions/checkout | v7.0.1 | GitHub's own |
| CI: path filters | A shell script over `git diff` | | No third-party action for a dozen lines |
| CI: Flatpak build | flatpak/flatpak-github-actions (`flatpak-builder`), in `ghcr.io/flathub-infra/flatpak-github-actions:gnome-51` | v6.8 (commit `79327416609af08178ad73b352877e51450790b3`, 2026-08-30) | Owner's choice, 2026-12-06. The Flatpak project's own action; MIT. Added to CI by the first slice that packages the GNOME app ([decision 0009](../decisions/0009-flatpak-built-in-ci.md)); the image is a moving tag, so that slice decides whether to pin its digest |

## Ruled out

| What | Why |
|---|---|
| jpegxl-rs | GPL-3.0 |
| `heic` crate | AGPL or commercial |
| rexiv2 | GPL-3.0, needs C++ exiv2 |
| Clapper Rust bindings | GPL-3.0 |
| libvips | Not in the GNOME runtime; would need bundling |
| Linking ffmpeg libraries | Binding crate is maintenance-only; makes the binary LGPL or GPL |
| GTK's built-in video widget | No way to add request headers; meant for previews |
| Turso (Rust SQLite rewrite) | Pre-1.0; no FTS5 |
| apalis | Its SQLite backend needs sqlx |
| reqwest-eventsource | Pinned to reqwest 0.12, idle since 2024 |
| Gobley Gradle plugin | Pinned to UniFFI 0.29, no release in 14 months |
| Embedding Tailscale in the server | The Rust crates are unfinished or unmaintained |
| cargo-about, cargo-license | The first is built for licence notices, a weaker gate; the second only lists licences |
| Own licence check in xtask | Would own SPDX expression logic that cargo-deny already has |
| xshell | Last released in 2024 |
| taiki-e/install-action, `cargo install` in CI | Owner chose cargo-deny's own action |
| dorny/paths-filter | A third-party action for what a short script does |
| Workflow-level `paths:` filters | A skipped workflow cannot be a required check |
| Hand-written `flatpak-builder` and `build-bundle` steps in CI | Owner chose the Flatpak project's action, which also handles caching and the artifact |
| Building the Flatpak only on the owner's machine | Would hide whatever that setup supplies by accident ([decision 0009](../decisions/0009-flatpak-built-in-ci.md)) |
| In-app passkeys | See [decision 0001](../decisions/0001-pairing-before-passkeys.md) |

## Facts to keep in mind

- Android blocks plain HTTP by default; the app permits it globally.
- Play requires 16 KB page-size compliance for native libraries from February 2027.
- `rustls-platform-verifier` on Android needs a Kotlin helper and a one-time init. This
  applies only if the core ever uses reqwest on Android.
- `tailscale serve` can front the server's port for HTTPS but needs HTTPS enabled in the
  tailnet's admin console and one terminal command on the host.
- `image`'s `nasm` feature builds rav1e's assembly and needs the `nasm` program wherever
  the server is built (dev container, CI, the Flatpak build); without it AVIF encoding
  is 2.5× slower. Seen 2026-12-06.
- `image`'s `avif-native` feature (AVIF decoding through dav1d) needs the libdav1d
  system library and pulls mp4parse 0.17.0, which is MPL-2.0: `deny.toml` needs MPL-2.0
  on its allow-list, or an exception, before the server enables it. Seen 2026-12-06.
- ravif always encodes 4:4:4 chroma. `image` 0.25.10's AVIF encoder fixes 8-bit output
  and sets alpha quality equal to colour quality, with no setting for either; ravif's
  own default would be 10-bit.
