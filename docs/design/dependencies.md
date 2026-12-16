# Dependencies

Which library fills which slot, and why. Versions were checked against crates.io,
Maven and upstream repositories on **2026-12-06**, and those the Android build,
`hoard-core`, the server skeleton, the database, the blob store and auth use on **2026-12-08**, and the encoders the conversions use on **2026-12-16**; re-check
before adding each one, since this is a record of a decision and not a lock file.

The project is MIT/Apache-2.0. A dependency under GPL or AGPL is not acceptable. LGPL is
acceptable only when dynamically linked or run as a separate program.

Every significant new dependency is put to the owner as a question with alternatives
before it is added.

## Server

| Slot | Choice | Version seen | Why |
|---|---|---|---|
| HTTP framework | axum, tower-http | 0.8.9, 0.7.1 | Built-in event streams and streaming bodies; largest ecosystem. tower-http is for the layer that turns a panic into `internal` ([server.md](server.md#errors)), when a slice adds it; media serving reads ranges itself. axum is in `hoard-server` since `server-skeleton` (owner's choice, 2026-12-08), without default features: `http1`, `json`, `tokio`, and a slice adds the others it uses: `matched-path` since `auth-principals`, for the boundary to know which operation a request is for, and `query` since `items-api`, for a grid's query string (it adds serde_urlencoded 0.7.1, MIT OR Apache-2.0, over `form_urlencoded`, already in `Cargo.lock`; owner's choice, 2026-12-09). `event-stream` serves its event stream with axum's `Sse` and keep-alive, which need no feature beyond `tokio`. Its router, matchit 0.8.4, is MIT AND BSD-3-Clause, which brought BSD-3-Clause onto the allow-list. tower-http is not added yet |
| OpenAPI | utoipa, utoipa-axum | 6.0.0, 0.3.0 | Generated from the shared types; current with axum 0.8. In use since `server-skeleton` (owner's choice, 2026-12-08). `hoard-api` derives `ToSchema` unconditionally, so the core compiles utoipa too, which costs build time and nothing in the Android library; a feature for it was ruled out below |
| Async runtime | tokio | 1.54.1 | The core's choice. In `hoard-server` with only the features it uses (owner's choice, 2026-12-08): `rt-multi-thread`, `net`, `signal`, `macros`, and `sync` and `time` for the deadline on stopping, and `fs` and `io-util` for the blob store; a slice adds the ones it needs. Its tests add `test-util` (since `server-connections`, 2026-12-13), for the paused clock the tests of the connections' time limits run on |
| Streams | futures-util, default features off | 0.3.34 | Owner's choice, 2026-12-09, with `event-stream`: `stream::unfold` builds the event stream that axum's `Sse` sends. Already in `Cargo.lock` through axum; a direct dependency of `hoard-server` with no features of its own. MIT OR Apache-2.0. Checked against crates.io 2026-12-09 |
| JSON | serde (derive), serde_json | 1.0.228, 1.0.157 | The standard pair; axum and utoipa build on them. serde is held at 1.0.228 because 1.0.229 is yanked (found by cargo-deny's advisories check, 2026-12-08) and 1.0.230 was hours old; owner's choice |
| Command line | clap (derive) | 4.6.10 | Owner's choice, 2026-12-08: the parser xtask already uses, for `serve`, `openapi` and the commands to come |
| Logging | tracing, tracing-subscriber (`fmt`, no default features) | 0.1.44, 0.3.23 | Owner's choice, 2026-12-08: spans for following a request or a job through async code later. To standard error |
| HTTP client and connections | hyper (`client`, `http1`, `server`), hyper-util (`tokio`, `http1`, `server`, `service`), http-body-util | 1.13.1, 0.1.21, 0.1.5 | Owner's choice, 2026-12-08, as dev-dependencies: tests speak HTTP over the real socket. Since `pairing` (owner's choice, 2026-12-09) dependencies of the binary, for `hoard-server invite`, which asks the running server over its local socket; the three were already in the tree through axum. Since `server-connections` (2026-12-13) the server serves its listeners' connections with hyper's HTTP/1 connection directly in place of `axum::serve`, for a header-read timer and to end a connection from outside: hyper's `server`, hyper-util's `server`, `http1` and `service` (`TowerToHyperService` over the router). Features axum already turns on, so `Cargo.lock` gained nothing. All MIT |
| Tests: in-process requests | tower, a dev-dependency | 0.5.3 | Since `auth-principals` (2026-12-08): tests hand requests from a network peer to the router with `ServiceExt::oneshot`. Since `sharing` (2026-12-09) tests also reach the TCP listener with hyper's client; the in-process client stays for tests that need no listener open or set what the listener vouched for. Already in the tree through axum, with the same features. MIT |
| SQLite | rusqlite, with its default features and `bundled` | 0.43.0 (SQLite 3.54.1) | Owner's choice, 2026-12-08. Compiles SQLite in, with FTS5, JSON and STRICT tables, so neither its version nor its features depend on the host; direct control; queries are built at runtime, so compile-time-checked macros add little. rusqlite and libsqlite3-sys are MIT, SQLite itself public domain. In `hoard-server` since `database`. The `hooks` feature, since `jobs`, wakes the job runner after a commit that enqueued a job; it is rusqlite's own code and adds no crate. The `functions` feature, since `search-execution` (2026-12-09), registers `hoard_fold_value`, the SQL function a search's text keys compare with (`hoard_fold`, `hoard_name` and others too); rusqlite's own code too, adding no crate |
| Database pool | Own: one writer, a fixed set of read-only readers, run on tokio's blocking threads | | Owner's choice, 2026-12-08 ([decision 0028](../decisions/0028-own-pool-and-migration-runner.md)): the pool crates each require one rusqlite version, and the writer-and-readers shape is narrower than theirs ([server.md](server.md#database-access)) |
| Migrations | Own runner on `PRAGMA user_version` | | Owner's choice, 2026-12-08 ([decision 0028](../decisions/0028-own-pool-and-migration-runner.md)), over rusqlite_migration, named here on 2026-12-06 |
| Jobs | Own table and runner, `hoard_server::jobs` | | Enqueue in the same transaction as the change; the one mature crate needs sqlx. Built in `jobs` ([server.md](server.md#jobs)); payloads are JSON through serde, already in the tree |
| Still images | image, default features off, with `jpeg`, `png`, `gif`, `webp`, `tiff`, `bmp`, `avif` (encoding) and `nasm`; fast_image_resize with its `image` feature | 0.25.10, 6.2.0 | Owner's choice, 2026-12-09, with `derivatives`: the stack the AVIF spike measured. image is MIT OR Apache-2.0, released 2026-03-10 (0.25.7 and 0.25.3 yanked; no 0.26). fast_image_resize is MIT OR Apache-2.0, released 2026-11-20, Lanczos3. `rayon` off: one thread per encode. Checked against crates.io 2026-12-09 |
| AVIF, HEIC, JPEG XL decode | The `ffmpeg` program, when `image` cannot decode a file | | Owner's choice, 2026-12-09 ([decision 0046](../decisions/0046-ffmpeg-decodes-what-image-cannot-and-no-video-previews.md)): no dav1d, libheif or jxl-oxide linked; ffmpeg is already needed for poster frames. It decodes a conversion's source too |
| Conversion: pictures | image's PNG encoder and its AVIF encoder (ravif), in-process | 0.25.10 | Owner's choice, 2026-12-16 ([decision 0071](../decisions/0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)): a lossless picture outside the [set](server.md#formats) becomes PNG and a lossy one AVIF, with the crate that already makes thumbnails. No new dependency; the `png` and `avif` features are on. 8-bit AVIF only, which is what the set holds |
| Conversion: video | SVT-AV1, as the `ffmpeg` program's `libsvtav1` encoder, into MP4 | 4.2.0 in ffmpeg 8.1.4 (GNOME 51 runtime, read in the installed Flatpak 2026-12-16) | Owner's choice, 2026-12-16 (decision 0071), over VP9 by libvpx 1.17.0 (larger files at equal quality, a far slower encoder, and 10-bit that Android does not promise) and H.264 by x264 (GPL; only in the runtime's `codecs-extra` extension). BSD-3-Clause-Clear, with the Alliance for Open Media Patent License 1.0, royalty-free; in the base runtime. Run inside the separate ffmpeg program, never linked. Its documents put presets 4 to 6 for quality and 7 up for speed; `convert-video-and-sound` measures and chooses |
| Conversion: sound | The `ffmpeg` program's own `flac` encoder; libopus, as its `libopus` encoder, into Ogg | part of ffmpeg 8.1.4; libopus 1.6.1 (same runtime, same day) | Owner's choice, 2026-12-16 (decision 0071): lossless sound becomes FLAC and lossy sound Opus, at about 160 kbit/s for stereo, over FLAC for everything (a 5 MB WMA would become a 30 MB FLAC) and over ffmpeg's own AAC encoder (weaker, and AAC's patents run to 2028 and beyond). libopus is BSD-3-Clause and royalty-free. The same Opus is a converted video's sound |
| Conversion: animations | libwebp, as the `ffmpeg` program's `libwebp_anim` encoder | 1.6.0 (same runtime, same day) | Owner's choice, 2026-12-16 (decision 0071), over turning an animation into a video (no transparency, and it would stop being a picture) and over refusing what is not GIF or animated WebP. BSD-3-Clause |
| Thumbnail format | AVIF through image (ravif, rav1e) | 0.25.10 (0.13.0, 0.8.1) | Owner's choice: smallest files. Measured 2026-12-06: 12 % smaller than WebP at equal quality over a photo-heavy mix (about the same on opaque photos), about 2.4× the CPU per item ([server.md](server.md#measured-thumbnail-cost)) |
| Video and audio | Spawn ffmpeg and ffprobe | 8.1.4 in the GNOME 51 runtime (2026-12-16) | No licence entanglement; present in the GNOME 51 Flatpak runtime; distro package in a container. Probing, poster frames and [conversions](server.md#converting) all go through them |
| Metadata | kamadak-exif for photos' EXIF; ffprobe's JSON for everything else | 0.6.2 | Owner's choice, 2026-12-09, with `probe-and-metadata`: ffprobe already reports dimensions, duration, a video's creation time and audio tags, so the only thing left in-process is a photo's EXIF date. kamadak-exif (library name `exif`) reads EXIF from JPEG, TIFF, HEIF, PNG and WebP, is pure Rust with no dependencies of its own, released 2026-11-05; BSD-2-Clause, which joins the licence allow-list. Checked against crates.io 2026-12-09 |
| Time zones | jiff, reading the system's zone database | 1.1.1 | Owner's choice, 2026-12-09, with `probe-and-metadata`: a photo's EXIF date without an offset is read in the uploading client's zone, named by IANA name in the commit, as of the photo's own date ([decision 0045](../decisions/0045-a-zoneless-date-is-read-in-the-clients-zone.md)). Unlicense OR MIT, taken under MIT. 1.1.1 released 2026-12-09, 1.1.0 before it. Checked against crates.io 2026-12-09 |
| Uploads | tus protocol, own implementation | | Owner's choice of an open standard. No Rust server or client crate is mature |
| Hash | blake3, default features | 1.8.9 | Much faster than SHA-256 on large files; IDs carry the algorithm. In `hoard-server` since `blob-store` (owner's choice, 2026-12-08, over 1.8.8, its `pure` feature and SHA-256; 1.8.9 released 2026-12-01). Its SIMD code is built by `cc`, which rusqlite's build already needs; it brings arrayvec 0.7.9 and constant_time_eq 0.6.2. CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception, taken under Apache-2.0, so the licence list is unchanged. `auth-principals` hashes device tokens with it too (owner's choice, 2026-12-08, over sha2 0.11.3): one hash crate for tokens and blobs |
| Randomness | getrandom | 0.4.4 | Owner's choice, 2026-12-08, for device tokens: reads the operating system's generator and nothing more, over rand 0.10.4 (more than tokens need) and SQLite's `randomblob()` (no cryptographic promise). Already in `Cargo.lock` through proptest and tempfile. MIT OR Apache-2.0; released 2026-12-07 |
| IDs | uuid, features `std` and `serde`, without its own randomness | 1.29.3 | Owner's choice, 2026-12-09: item IDs are version-7 UUIDs, over a 53-bit integer and over writing the layout by hand. Released 2026-11-17, MIT OR Apache-2.0, no required dependencies; the random bits come from getrandom, above. In `hoard-api` and `hoard-server` since `item-model`; utoipa's `uuid` feature documents it as `format: uuid` |
| Free disk space | rustix, feature `fs` | 1.1.6 | Owner's choice, 2026-12-09, for `statvfs` on the library directory, which an upload's length is checked against ([server.md](server.md#uploads)). Already in `Cargo.lock` through tempfile. Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| Unicode normalization and properties | icu_normalizer, icu_properties, default features off with `compiled_data` | 2.4.0 | Owner's choice, 2026-12-11, with `names-and-values`: names, keys and values are compared in NFC, and a sort puts an accented letter with its base letter (NFD, then the combining marks, general category M, removed), over unicode-normalization 0.1.26. Already in `Cargo.lock` through `url`'s `idna`; `Cargo.lock` gains no package (the default `utf16_iter` feature would add two, so it is off). Unicode-3.0 |
| Query parser | Hand-written, in `hoard-query` | | Small grammar; needs tolerant trees and expected-at-cursor sets. No runtime dependency ([search-and-viewing.md](search-and-viewing.md#grammar)) |

## Core

| Slot | Choice | Version seen | Why |
|---|---|---|---|
| Kotlin bindings | UniFFI, proc macros, with its standard JNA-based Kotlin generator | 0.33.0 | Mature; async as suspend functions; Kotlin can implement Rust traits. No stream type. MPL-2.0, which the owner accepted on 2026-12-06 ([facts](#facts-to-keep-in-mind)). In `hoard-core` since `android-skeleton` |
| Async runtime | tokio | 1.54.1 | Owner's choice. The core runs its own tokio runtime and spawns exported work on it ([core.md](core.md#async-functions-and-the-runtime)); the desktop's reqwest needs tokio anyway. UniFFI's `tokio` feature, which the spike enabled to compare, belongs to the shape that was not chosen. In `hoard-core` since `core-http-trait`; a plain dependency since `core-api-client`, which brought the core's runtime, so the Android library links it now. The core's dev-dependency adds `test-util` (since `android-library-frame`) for tests on the paused clock (decision 0056), and the paused `Core` of the events tests since `waits-core-runtime`. `hoard-dev` names tokio with `signal` and `macros` since `stream-hardening` (owner's choice, 2026-12-15), for `hoard-dev events` to stop cleanly on Ctrl-C (`tokio::signal::ctrl_c` in a `select!`), and its tests add `sync`; tokio is already in the tree, so `Cargo.lock` gains no crate |
| Async methods on platform traits | async-trait | 0.1.92 | UniFFI requires it for a trait with async methods that Kotlin implements. A proc macro only. In `hoard-core` since `core-http-trait` |
| HTTP | Platform client behind a trait | | Owner's choice. reqwest on desktop, OkHttp on Android ([decision 0005](../decisions/0005-platform-http-behind-a-trait.md)); the contract both follow is in [core.md](core.md#the-contract) |
| Desktop HTTP client | reqwest, default features off, behind `hoard-core`'s `reqwest` feature | 0.13.5 | Owner's choice, 2026-12-08. Plain HTTP/1.1: no TLS, no HTTP/2, no system proxy lookup, no charset decoding. With tokio and async-trait about 69 crates, all under MIT, Apache-2.0 or Unicode-3.0 |
| Desktop TLS | Not chosen | | Owner's choice, 2026-12-08: nothing in M1 speaks HTTPS, so the first slice that needs it chooses, against a real HTTPS server (issue #31) |
| Event-stream parsing | A transport-agnostic parser plus own reconnect logic | | Built, own, in `hoard_core::events::parser` and `hoard_core::events` (`core-events`). The popular reqwest add-on is stuck on reqwest 0.12 |
| Query strings and links | serde_urlencoded | 0.7.1 | Owner's choice, 2026-12-09, with `core-api-client`, over form_urlencoded alone and hand-written encoding: writes a grid's query string from `hoard_api::GridQuery`'s serde derive and reads a pairing link's query. Already in `Cargo.lock` through axum; brings form_urlencoded, itoa and ryu, all in the tree. MIT OR Apache-2.0. Checked against crates.io 2026-12-09: 0.7.1 is the latest release, from January 2022 |

## GNOME

| Slot | Choice | Version seen | Why |
|---|---|---|---|
| Toolkit | gtk4 (`v4_24`), libadwaita (`v1_10`), used directly; in `hoard-gnome` since `gnome-flatpak` | 0.11.5, 0.9.2 | Tracks GTK 4.24 and libadwaita 1.10; GNOME Platform runtime 51. Owner's choice, 2026-12-09, in `gnome-flatpak`, over Relm4 0.11.0 on top: the design names libadwaita's widgets, and no layer stands between them and the code. gio is used through gtk4's re-exports; glib 0.22.11, the same crate gtk4 re-exports, is also named directly for its `v2_72` feature, which `user_state_dir` needs (2026-12-10, `gnome-bundled-server`). MIT; gtk4's MSRV is 1.92 |
| Images | GTK's own `gdk::Texture::from_bytes`; glycin later, for animation | glycin 4.0.5 (checked 2026-12-13) | Owner's choice, 2026-12-13, with `gnome-viewer`: no new dependency. In the GNOME 51 runtime, gdk-pixbuf already decodes through glycin's sandboxed loaders ([gnome.md](gnome.md#images)). The glycin crate (MPL-2.0 OR LGPL-2.1-or-later) plays animations, but on Linux it always spawns external loaders and brings about 60 to 100 crates (zbus, nix and others), plus libseccomp and fontconfig at build time and glycin-loaders and bubblewrap to run under cargo. Deferred to issue #227 |
| Playback | gstreamer, gstreamer-base, gstreamer-play; the runtime's `gtk4paintablesink` | 0.25.4, 0.25.4, 0.25.0 | Owner's choice, 2026-12-15, with `gnome-playback` ([decision 0065](../decisions/0065-gnome-playback-reads-through-the-apps-own-source.md)). The app's own source element, written with gstreamer-base, reads through the core's HTTP client, since souphttpsrc cannot reach the bundled library's socket. gstreamer-play's GstPlay does play, seek, volume, speed and tracks, over writing playbin3's handling by hand; its `v1_26` feature chooses a track by its stream's id (the runtime and the dev container have 1.28). All MIT OR Apache-2.0, on glib 0.22 like the rest of the app (gstreamer and gstreamer-base released 2026-09-21, gstreamer-play 2026-02-28; MSRV 1.92). GStreamer itself is LGPL and linked dynamically, from the GNOME runtime (1.28.6, checked 2026-12-15). The sink is the runtime's, made by name, not the gst-plugin-gtk4 crate (0.15.2, MPL-2.0). Build: `libgstreamer1.0-dev`, `libgstreamer-plugins-base1.0-dev` and `libgstreamer-plugins-bad1.0-dev` in CI's check job and the dev container; running under cargo also needs `gstreamer1.0-gtk4`, `gstreamer1.0-plugins-good`, `-bad` and `gstreamer1.0-libav` |
| Background portal | Own, over gio's D-Bus | | Owner's choice, 2026-12-10, in `gnome-background`, over ashpd 0.14.3 (MIT; with `background` and `async-io`, about 40 crates through zbus): `RequestBackground` with its Request's `Response`, and `SetStatus`, are two calls gio already makes on the GLib main loop, with no second D-Bus stack or executor ([gnome.md](gnome.md#background-permission)) |
| Bundled resources | glib-build-tools, a build dependency | 0.22.8 | Owner's choice, 2026-12-10, in `gnome-window`, over `build.rs` running `glib-compile-resources` by hand and over icons installed as files: compiles the app's GResource ([gnome.md](gnome.md#resources)). gtk-rs's own helper, released with glib 0.22; runs `glib-compile-resources`. MIT; MSRV 1.92 |
| Bundled icons | GNOME Icon Development Kit, `icons/<name>.svg` copied as `<name>-symbolic.svg` | commit `ec29596a6ed363cbad1f6b36ac64f76f30d41ea0` (main, 2026-12-01) | The icons the theme lacks ([gnome-screens.md](gnome-screens.md#icons)). CC0-1.0 (its `COPYING.md`, read 2026-12-10) |
| QR codes | qrcode, default features off | 0.15.0 | Owner's choice, 2026-12-10, in `gnome-share-dialog`, over qrcodegen 1.8.0 (last released 2022-04-17) and fast_qr 0.14.0: encodes the add-a-device link, which the app draws with cairo. With default features off it has no dependencies. MIT OR Apache-2.0; released 2026-11-19, checked against crates.io 2026-12-10 |
| Results from threads to the main loop | futures-channel | 0.3.34 | A oneshot carries the core, made on a thread, to the GLib main loop (2026-12-10, `gnome-bundled-server`). Already in `Cargo.lock` through glib. MIT OR Apache-2.0 |
| Receiving on the main loop | futures-util, default features off | 0.3.34 | `StreamExt::next`, to receive the shell's states from `futures-channel`'s unbounded channel in a future on the GLib main loop (owner's choice, 2026-12-10, in `gnome-window`, over futures-core with `poll_fn` and over async-channel 2.5.0: `futures-channel` alone has no async receive). Already in `Cargo.lock`, and a dependency of `hoard-server`. MIT OR Apache-2.0 |
| The server's death signal | rustix (`process`) | 1.1.6 | Owner's choice, 2026-12-09, in `gnome-bundled-server`, over libc and over none: sets `PR_SET_PDEATHSIG` in the child so a crashed app leaves no server holding the library's lock. Already in `Cargo.lock` through `hoard-server`. Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT; released 2026-10-27 |

## Android

| Slot | Choice | Version seen | Why |
|---|---|---|---|
| Rust build | cargo-ndk from a Gradle task | 4.1.2 | No plugin to wait on. No release since 2025-08-09, though the repository had commits up to 2026-10-17; a pure-Rust crate also builds with one cargo linker variable and no cargo-ndk ([android.md](android.md#building-the-core-in)) |
| NDK | r30 | 30.0.16248370 | The current long-term-support release, which is what Rust's Android target supports. Links 16 KB-aligned by default |
| HTTP | OkHttp | 5.5.1 | Implements the core's HTTP trait; later shared with Coil and Media3 ([decision 0005](../decisions/0005-platform-http-behind-a-trait.md)). In the app since `android-http-client` (owner's choice, 2026-12-08; released 2026-10-22). Apache-2.0; brings Okio 3.18.1. Its Android artifact declares the `INTERNET` permission |
| Binding runtime | JNA, as an AAR | 5.19.1 | UniFFI's generated Kotlin calls the Rust library through it. Dual-licensed; taken under Apache-2.0. Its `libjnidispatch.so` is 16 KB-aligned |
| Coroutines | kotlinx-coroutines-android | 1.11.0 | The generated suspend functions need it, and Flows wrap the core's listeners. Declared by the app since `android-http-client` (owner's choice, 2026-12-08), rather than taken from Compose's dependencies |
| UI | Jetpack Compose, through the Compose BOM; activity-compose | 2026.12.00; 1.13.0 | The BOM pins Compose 1.13.1, which needs `compileSdk` 37.1 or later |
| Navigation bar and rail | Compose Material 3's `material3-adaptive-navigation-suite`, through the Compose BOM | 1.5.0 | Owner's choice, 2026-12-10, with `android-library-frame`, over `NavigationBar` and `NavigationRail` switched by hand: `NavigationSuiteScaffold`, which [android-screens.md](android-screens.md#what-changes-with-width) names, with the layout type set by the app. The same BOM and version as material3; brings material3-adaptive's window size classes. AndroidX, Apache-2.0 |
| Navigation | Navigation 3 (`androidx.navigation3`) | 1.2.2 | Owner's choice, 2026-12-09, in `design-android`, over Navigation Compose 2.10.2, which its release page puts in maintenance mode, and over no library. The back stack is a list the app owns; deep links for the pairing link, predictive back and shared elements between screens. Apache-2.0. Released 2026-11-18; 1.3.0-alpha06 was the pre-release |
| Serialization | The Kotlin serialization compiler plugin; kotlinx-serialization-core | 2.4.21 (the Kotlin version); 1.13.0 | Owner's choice, 2026-12-10, with `android-foundation`: Navigation 3 saves its back stack through `@Serializable` keys, its documented way, over a hand-written saver. JetBrains, Apache-2.0. The core library already came in through Navigation 3 (at 1.7.3); the app declares the current release |
| Screen state | lifecycle-viewmodel-compose, lifecycle-viewmodel-navigation3 | 2.11.1 | Owner's choice, 2026-12-10, with `android-pair-with-link`: a `ViewModel` per Navigation 3 entry, over holders kept by the application, which survive rotation but not process death and need their own clearing. AndroidX, Apache-2.0; released 2026-12-02 |
| Icons | Material Symbols, outlined, as vector drawables | copied 2026-12-10 | [android-screens.md](android-screens.md#icons): `material-icons-extended` is frozen. Each drawable is copied from `symbols/android/<name>/materialsymbolsoutlined/<name>_24px.xml` in google/material-design-icons, Apache-2.0, by the slice that first draws it |
| Token encryption | The platform's Android Keystore, AES-GCM | none | Owner's choice, 2026-12-10, with `android-foundation`, over Tink 1.24.0 (1–2 MB and a protobuf runtime for four calls). EncryptedSharedPreferences is deprecated ([android.md](android.md#platform-pieces)) |
| Open-source licences | AboutLibraries: its Android Gradle plugin (`com.mikepenz.aboutlibraries.plugin.android`), `aboutlibraries-core` and `aboutlibraries-compose-m3` | 15.3.0 | Owner's choice, 2026-12-10, with `android-settings-and-about`, over a hand-written list (which goes stale), cashapp's licensee 1.14.1 (broken on AGP 9: its issue #591 open, the fix's PR closed unmerged on 2026-12-01) and Google's oss-licenses-plugin 0.13.0 (a Play Services library): lists the Gradle dependencies at build time in a Material 3 list, and takes the Rust crates as JSON entries ([android-screens.md](android-screens.md#about-hoard)). mikepenz, Apache-2.0; released 2026-10-13 (15.4.0-rc01 of 2026-12-07 not taken). AGP 9's resource shrinking can drop its `res/raw/aboutlibraries.json` without a keep rule, so `res/raw/keep.xml` keeps it. The plugin is on the Gradle Plugin Portal and not on Maven Central, so `pluginManagement` takes the portal for the `com.mikepenz` group only (built with AGP 9.5.3 and Gradle's wrapper version, 2026-12-10) |
| Images | Coil 3: `coil-compose`, `coil-network-okhttp`, `coil-gif` | 3.7.0 | Owner's choice, 2026-12-11, with `android-grid`, over 3.6.3 (built with the app's Kotlin 2.4 and Compose 1.12, but without 3.7.0's fixes to the memory and disk caches) and over loading by hand with OkHttp and `ImageDecoder`: Compose-native; the core's headers on each request; animated formats; zoom companion (Telephoto 0.19.0). Loads through the app's one `OkHttpClient`. coil-kt, Apache-2.0; released 2026-12-08, built with Kotlin 2.5.0; it declares OkHttp 4.12.1, resolved to the app's 5.5.1. `coil-gif` (owner's choice, 2026-12-13, with `android-viewer`) plays animated GIF and WebP through Android's `ImageDecoder`, so an animated image loops in the viewer; without it Coil shows the first frame |
| Zoom | Telephoto: `me.saket.telephoto:zoomable-image-coil3` | 0.19.0 | Owner's choice, 2026-12-13, with `android-viewer`, over engawapg Zoomable 2.17.0 (released 2026-12-08; pinch, pan and double tap as a modifier, but no tiled loading, so a very large picture is decoded at screen size and blurs when zoomed) and over writing zoom and the swipe down by hand (the same blur, and the most code to own): `ZoomableAsyncImage` over Coil loads a very large picture in tiles through the platform's region decoder, with pinch, double tap and a zoom limit; its `flick` module (`FlickToDismiss`, the swipe down to close) was chosen too and dropped in the slice: it takes upward drags as well, turns the media rather than shrinking it, and judges the distance by the content's height, so the viewer's swipe down is its own (`Gestures.kt`). saket, Apache-2.0; released 2026-04-02, commits to 2026-07-22; before 1.0 (the `zoomable` module alone is at 1.0.0-alpha02). It declares Coil 3.2.0, raised to the app's 3.7.0 |
| Playback | AndroidX Media3: `media3-exoplayer`, `media3-session`, `media3-datasource-okhttp`, `media3-ui-compose` | 1.11.1 | Owner's choice, 2026-12-15, with `android-playback`, over 1.12.0-rc01 (released 2026-11-25, a pre-release) and over Android's own `MediaPlayer` (no OkHttp, so the core's headers only through a URL's header map; fewer formats and track controls; no Compose surface): ExoPlayer plays from the app's one `OkHttpClient` with the core's headers and `Range`; the media session service the design names, for playing out of sight; `ContentFrame` (on a texture view) for the picture under the app's own Material controls, which read the player through its own listener rather than Media3's state holders (`@UnstableApi`). `media3-ui-compose-material` is not taken: the controls are the app's. AndroidX, Apache-2.0; released 2026-09-11 |
| Camera | CameraX: camera-core, camera-camera2, camera-lifecycle, camera-compose | 1.7.0 | Owner's choice, 2026-12-10, with `android-scanner`, over Camera2 by hand: `CameraXViewfinder` gives the scanner its picture with tap to focus and pinch to zoom, `ImageAnalysis` its frames. AndroidX, Apache-2.0; released 2026-11-18 |
| QR decoding | zxing-cpp (`io.github.zxing-cpp:android`) | 3.2.2 | Owner's choice, 2026-12-10, with `android-scanner`, over 3.2.1 (its author flagged a regression it brought) and over ZXing's Java core 3.5.4 (maintenance mode): no Play Services, reads CameraX frames directly. Apache-2.0; released 2026-12-10. A native library of about 840 KB for `arm64-v8a`; it declares camera-core 1.6.2, raised to 1.7.0 |
| Background work | WorkManager | 2.12.0 | Reliable uploads as a foreground data-sync task |
| Tests | JUnit 4 | 4.13.2 | Owner's choice, 2026-12-08, for the HTTP contract suite. What the Android plugin's JVM tests and AndroidX Test's runner run with no plugin. EPL-1.0, test-only, never in an APK. Last released 2021. Brings hamcrest-core 1.3 (BSD-3-Clause) |
| Tests on a device | AndroidX Test runner | 1.7.0 | Owner's choice, 2026-12-08: the standard way to run a JUnit 4 test on a device. Apache-2.0; in the test APK only. 1.8.0 was an alpha. ext-junit 1.3.0, approved with it, was dropped unused: the suite runs under JUnit's own `Parameterized` runner |
| Tests on the JVM: binding runtime | JNA's plain jar | 5.19.1 | Owner's choice, 2026-12-08. The JVM test needs JNA's Linux dispatcher, which the AAR lacks. Same library and licence as the AAR |

## Tooling

Build and CI tools. None of these ships in Hoard. How they are used:
[tooling.md](tooling.md).

Dependabot follows the toolchain pin, the crates, the actions pinned by commit and the
Gradle build with its wrapper ([tooling.md](tooling.md#dependabot)); where a row here
names one of those, the file it is pinned in holds the current version, and this table
the version last checked, which the hygiene pass brings up to date. It cannot follow the pins written in ordinary files, which
the hygiene pass checks against upstream:

- cargo-deny's version, `CARGO_DENY_VERSION` in `xtask/src/check.rs`, and the install
  command in [tooling.md](tooling.md#build-environment);
- in the CI workflow: cargo-ndk's version, the JDK's major version, and the Android SDK
  packages (which repeat `compileSdk`, `buildToolsVersion` and `ndkVersion` from
  `android/app/build.gradle.kts`, also not followed);
- the digests of CI's two container images, the check job's Ubuntu and the Flatpak
  build's GNOME image (rows below).

| Slot | Choice | Version seen | Why |
|---|---|---|---|
| Rust toolchain | Exact pin in `rust-toolchain.toml` | 1.100.1 | A new compiler's lints never fail an unrelated pull request |
| Dependency check | cargo-deny | 0.22.3 | Licences as an allow-list with per-crate exceptions, bans and sources in the check; advisories in the hygiene pass ([tooling.md](tooling.md#dependency-checks)) |
| Property tests | proptest, default features off, as a dev-dependency | 1.12.0 | Owner's choice, 2026-12-08, first in `hoard-query`. Generates inputs and shrinks a failure to a minimal case, kept in a checked-in `*.proptest-regressions` file. MIT OR Apache-2.0; released 2026-10-10. Without its default features it does without forking and timeouts |
| xtask arguments | clap (derive) | 4.6.10 | Owner's choice. Subcommands and help for a task runner that will grow |
| xtask: Flatpak files | serde_json (workspace dependency) | 1.0.157 | Writes `flatpak/cargo-sources.json` and `rust-toolchain.json` from serde structs, so key order is fixed whatever other crates enable, and reads the toolchain file for the check. Already in `Cargo.lock`; MIT OR Apache-2.0. Taken in `gnome-flatpak`; no checksum crate, curl fetches the toolchain's sums |
| xtask: strings catalog | toml (`preserve_order`), serde (derive) | 1.2.3, 1.0.228 | Owner's choice, 2026-12-08. Reads `strings/catalog.toml` ([strings.md](strings.md)); both were already in `Cargo.lock` through UniFFI. All MIT OR Apache-2.0 |
| JDK for the Android build | OpenJDK, from the container's packages | 21 | Owner's choice. Long-term support; the Android Gradle Plugin needs 17 or later |
| CI: JDK | actions/setup-java, Temurin 21 | v6.3.0 | Owner's choice, 2026-12-08. GitHub's own; the JDK version is stated in the workflow rather than taken from whatever the runner image ships |
| Mockup renderer | Playwright (Python), with its headless Chromium, in a virtual environment in the home directory | 1.65.3 | Owner's choice, 2026-12-08, over the host's Chromium Flatpak. Renders `docs/design/mockups/` to PNG ([mockups/README.md](mockups/README.md)); no check runs it. Apache-2.0 |
| CI: Gradle | gradle/actions/setup-gradle, `cache-provider: basic` | v6.4.1 | Owner's choice, 2026-12-08. Gradle's own; checks the wrapper jar and caches downloads. The `basic` provider is MIT; the default `enhanced` one is proprietary |
| CI: Android SDK | The runner image's `sdkmanager` | | Owner's choice, 2026-12-08. One command installs the pinned packages; no action needed |
| CI: cargo-ndk | `cargo install --locked`, cached by rust-cache | 4.1.2 | Owner's choice, 2026-12-08. No new action; built once, then restored |
| Android build | Gradle through its wrapper; Android Gradle Plugin | 9.9.3; 9.5.3 | Owner's choice of the newest of each. Built together without warnings on 2026-12-06, although Kotlin's compatibility table did not yet list the pair |
| Kotlin | Selected by the Compose compiler plugin's version | 2.4.21 | Owner's choice. The Android Gradle Plugin has Kotlin built in and brings 2.2.10 by default; 2.5.0 was four days old |
| Android SDK | Platform, build-tools, platform-tools, from `sdkmanager` | 37.2, 37.0.0, 37.0.3 | `compileSdk` 37.2, `targetSdk` 37, `minSdk` 31. The build pins the first two; platform-tools is only for `adb` on the owner's machine |
| Version updates | Dependabot, part of GitHub, configured by `.github/dependabot.yml` | | Owner's choice, 2026-12-08 ([decision 0018](../decisions/0018-dependabot-keeps-pins-current.md)): no third-party app; grouped, weekly pull requests ([tooling.md](tooling.md#dependabot)) |
| CI: cargo-deny | EmbarkStudios/cargo-deny-action | v2.1.5 | Owner's choice. Bundles cargo-deny 0.22.2 |
| CI: build cache | Swatinem/rust-cache | v2.9.3 | The usual Rust cache action. LGPL-3.0 itself, run as a separate program |
| CI: checkout | actions/checkout | v7.0.1 | GitHub's own |
| CI: run artifacts | actions/upload-artifact, actions/download-artifact | v7.0.2 (commit `cf430e030ddbb5b0abf93d22962f4752f3646cd9`), v8.0.2 (commit `9000827ccba6bdab643e8b6fd33ac0654aef8333`), seen 2026-12-09 | GitHub's own. Carry the generated `cargo-sources.json` from its job to the Flatpak job, which runs in a container with no Rust |
| CI: path filters | A shell script over `git diff` | | No third-party action for a dozen lines |
| CI: Flatpak build | flatpak/flatpak-github-actions (`flatpak-builder`), in `ghcr.io/flathub-infra/flatpak-github-actions:gnome-51` pinned by digest | v6.8 (commit `79327416609af08178ad73b352877e51450790b3`, 2026-08-30); image index `sha256:c9ef2bd7f2458a5c9066ad991017f3b7545f8ba6cffdac262f0785f952ff682f` (2026-12-09) | Owner's choice, 2026-12-06. The Flatpak project's own action; MIT ([decision 0009](../decisions/0009-flatpak-built-in-ci.md)). The image's tag is republished about twice a week; pinned by digest, owner's choice, 2026-12-09 ([decision 0051](../decisions/0051-the-flatpak-builds-offline-with-the-pinned-toolchain.md)) |
| CI: check job's image | `ubuntu:26.10`, pinned by digest | `sha256:29ac5e68db830ab61b7d77c1ffdb78c73f0631de88a5d77bf4399868f64f38dd` (tag updated 2026-11-23, seen 2026-12-09) | Owner's choice, 2026-12-09: the dev container's distribution, with GNOME 51's GTK 4.24 and libadwaita 1.10; the runners' Ubuntu 26.04 has 4.22 and 1.9. Support ends July 2027 |
| Flatpak build: Rust | The pinned toolchain's `rustc`, `cargo` and `rust-std` from static.rust-lang.org, in a build-only module | 1.100.1 | Owner's choice, 2026-12-09, over the SDK's rust-stable extension (1.98.0 for GNOME 51). Kept equal to `rust-toolchain.toml` by the check ([tooling.md](tooling.md#flatpak)) |

## Ruled out

| What | Why |
|---|---|
| jpegxl-rs | GPL-3.0 |
| `heic` crate | AGPL or commercial |
| rexiv2 | GPL-3.0, needs C++ exiv2 |
| Clapper Rust bindings | GPL-3.0 |
| libvips | Not in the GNOME runtime; would need bundling |
| Linking ffmpeg libraries | Binding crate is maintenance-only; makes the binary LGPL or GPL |
| x264, x265 (ffmpeg's `libx264`, `libx265`) for conversions | GPL. They reach the Flatpak's ffmpeg only through the runtime's `codecs-extra` extension; Hoard asks for neither (2026-12-16, decision 0071) |
| libvpx's VP9, ffmpeg's own AAC encoder, for conversions | Not the best the runtime has: see the conversion rows above (2026-12-16) |
| Media3's software decoder modules (`decoder_ffmpeg`, `decoder_av1`, `decoder_vp9`), to decode more on Android | None is published on Google's Maven; each is built from source with the NDK, and would help one client only. The server converts instead (read in Media3's documents, 2026-12-16; decision 0071) |
| `djxl`, to turn a JPEG XL that was made from a JPEG back into that JPEG | Exact, but a second program beside ffmpeg, which the runtime does not carry as a command. Such a file is converted as any lossy JPEG XL is (2026-12-16) |
| GTK's built-in video widget | No way to add request headers; meant for previews |
| Turso (Rust SQLite rewrite) | Pre-1.0; no FTS5 |
| sqlx 0.9.1 for SQLite | Many more crates; its checked-query macros need a database or saved query data at build time, and Hoard's queries are mostly built at runtime (2026-12-08) |
| rusqlite over the system's SQLite | FTS5 and the SQLite version would depend on the host or the Flatpak runtime (2026-12-08) |
| rusqlite_migration 2.9.0; refinery 0.10.0 | The first requires one rusqlite version, refuses an empty list and brings down migrations Hoard does not use; the second keeps a history table for several databases. See [decision 0028](../decisions/0028-own-pool-and-migration-runner.md) (2026-12-08) |
| deadpool-sqlite 0.15.0; r2d2_sqlite 0.38.0 with r2d2 0.8.10; tokio-rusqlite 0.10.0 | Each requires one rusqlite version. deadpool-sqlite would be two pools, one sized 1; r2d2 is blocking and was last released in 2022; tokio-rusqlite is one connection per thread, balanced by hand. See [decision 0028](../decisions/0028-own-pool-and-migration-runner.md) (2026-12-08) |
| apalis | Its SQLite backend needs sqlx |
| reqwest-eventsource | Pinned to reqwest 0.12, idle since 2024 |
| hyper 1.13.1 and hyper-util 0.1.21 directly, for the desktop's HTTP | Fewer crates, but redirects, URL handling and connection management would be Hoard's own code (2026-12-08) |
| ureq 3.6.0 | A blocking client: a blocked read can be cancelled only by closing its socket from elsewhere, the hard part of the HTTP contract (2026-12-08) |
| rustls with aws-lc-rs; native-tls | Deferred with the choice of TLS, not ruled out (issue #31). The first adds about 19 crates, C built from source, and the ISC and BSD-3-Clause licences; the second needs OpenSSL's headers in every build environment (2026-12-08) |
| Gobley Gradle plugin | Pinned to UniFFI 0.29, no release in 14 months |
| OkHttp 4.12; `HttpURLConnection` | The previous OkHttp line is in maintenance; `HttpURLConnection` has no clean way to end a blocked read or to tell a failed connect from a lost connection, and could not be shared with Coil and Media3 (2026-12-08) |
| JUnit Jupiter 6.1.3; kotlin-test | Jupiter needs the third-party android-junit5 Gradle plugin on Android, for JVM and device tests alike; kotlin-test adds assertions the suite does not use, since its checks are in Rust (2026-12-08) |
| UniFFI's experimental JNI Kotlin backend (`uniffi-bindgen-kotlin-jni`, new in 0.33) | Would remove JNA, but upstream calls it experimental. Not tried; worth another look when it is stable |
| `uniffi-bindgen generate src:<crate>` (bindings from sources, new in 0.33) | Needs no built library, but leaves out the checksum verification that generating from the library includes |
| Kotlin 2.5.0, Android Gradle Plugin 9.6 alpha | Too new on 2026-12-06 to record findings against |
| Embedding Tailscale in the server | The Rust crates are unfinished or unmaintained |
| cargo-about, cargo-license | The first is built for licence notices, a weaker gate; the second only lists licences |
| Own licence check in xtask | Would own SPDX expression logic that cargo-deny already has |
| xshell | Last released in 2024 |
| Fluent, gettext PO for the strings catalog | Android takes only a subset of Fluent; PO keys on the English text. See [decision 0017](../decisions/0017-strings-in-a-toml-catalog.md) (2026-12-08) |
| toml_edit, basic-toml | toml_edit preserves formatting, which only matters if xtask rewrote the catalog, and it does not; basic-toml was last released 2025-03-03 and is not already in the lock (2026-12-08) |
| taiki-e/install-action, `cargo install` in CI | For cargo-deny the owner chose its own action. For cargo-ndk, which has none, `cargo install` with the cache was chosen over taiki-e (2026-12-08) |
| android-actions/setup-android | A third-party action for what one `sdkmanager` command does on GitHub's runner (2026-12-08) |
| setup-gradle's default `enhanced` cache provider; `actions/cache` or setup-java's `cache: gradle` for Gradle | The first is proprietary. The others cache the same way as `basic` but skip the wrapper check (2026-12-08) |
| Per-crate licence exceptions for UniFFI | Every UniFFI release that adds or renames a crate would need a `deny.toml` edit; an MPL crate used unmodified already meets the rule above (2026-12-08) |
| dorny/paths-filter | A third-party action for what a short script does |
| quickcheck, arbtest; hand-written generators only | quickcheck 1.1.0 had gone five years without a release before 2026-02-10 and shrinks structured strings poorly; arbtest 0.3.2 (2024-12-18) needs `arbitrary` too; by hand, no shrinking (2026-12-08) |
| Renovate; checking every pinned version by hand in the hygiene pass | Renovate is AGPL-3.0-only (45.23.2 seen 2026-12-08) and runs as a third-party app with access to the repository; its regex managers would also have followed the pins in ordinary files. By hand, nothing reports between milestones ([decision 0018](../decisions/0018-dependabot-keeps-pins-current.md)) |
| Workflow-level `paths:` filters | A skipped workflow cannot be a required check |
| Hand-written `flatpak-builder` and `build-bundle` steps in CI | Owner chose the Flatpak project's action, which also handles caching and the artifact |
| Building the Flatpak only on the owner's machine | Would hide whatever that setup supplies by accident ([decision 0009](../decisions/0009-flatpak-built-in-ci.md)) |
| In-app passkeys | See [decision 0001](../decisions/0001-pairing-before-passkeys.md) |
| actix-web 4.22.0; poem 3.1.12 with poem-openapi 5.1.16 | Instead of axum. actix-web has no OpenAPI pairing as current as utoipa-axum; poem would tie the shared API types to its macros, which the core would then compile (2026-12-08) |
| aide 0.15.1 with schemars; a hand-written OpenAPI document | aide's axum 0.8 line was still alpha (0.16.0-alpha.4); a hand-written document can drift from the types (2026-12-08) |
| utoipa behind a feature of `hoard-api` | Two build configurations and a `cfg_attr` on every type, to spare the core's build a crate it never calls (2026-12-08) |
| interprocess 2.4.11 for the local socket | Unix sockets and Windows named pipes behind one API, but Windows is not a target and would be untested; the local socket sits behind a seam instead (2026-12-08, issue #33) |
| lexopt, hand-written arguments for the server | A second parser in the repository, help text by hand (2026-12-08) |
| log with env_logger | No spans (2026-12-08) |
| image's `avif-native` (dav1d), libheif-rs 3.0.0, jxl-oxide 0.12.6 | For decoding AVIF, HEIC and JPEG XL originals. ffmpeg, needed anyway for poster frames, decodes them with no C library linked into the server and no LGPL feature (2026-12-09, decision 0046) |
| image's own resize (`imageops::resize`) | Several times slower than fast_image_resize on large photos (2026-12-09) |
| nom-exif 3.8.0; lofty 0.26.0 | For embedded metadata. ffprobe already reads video and audio tags; nom-exif brings nom, chrono and regex and declares its licence by file; lofty reads audio only and was four days old (2026-12-09) |
| chrono-tz 0.10.4; a UTC offset in the commit | For a photo's zone. chrono-tz would bring chrono too; an offset taken at upload is an hour off for photos from the other side of a daylight-saving change (2026-12-09) |
| reqwest as the server tests' client | Heavier, and the core's HTTP trait was being settled at the same time; hyper's client is already in the tree (2026-12-08) |

## Facts to keep in mind

- Android blocks plain HTTP by default; the app permits it globally, through a network
  security configuration. Android's documentation, read on 2026-12-06, says
  `android:usesCleartextTraffic` is deprecated and ignored for apps targeting API 38 and
  later.
- UniFFI is MPL-2.0: file-level copyleft. Depending on it unmodified leaves Hoard's own
  files MIT/Apache-2.0; a change to a UniFFI file would have to be published.
  `deny.toml` allows MPL-2.0 outright, so a new MPL crate is caught by the rule that
  every dependency is put to the owner, not by the check. Its binding generator also
  brings `target-lexicon`, under `Apache-2.0 WITH LLVM-exception`, allowed too.
  `unicode-ident`, reached through clap's derive macros, is under Unicode-3.0, the
  fifth licence on the list. BSD-3-Clause, for axum's router `matchit`, is the sixth
  (2026-12-08). Zlib, for `foldhash`, which rusqlite's default `cache` feature brings
  through hashlink and hashbrown, is the seventh: the owner chose to allow it and keep
  rusqlite's prepared-statement cache, over turning rusqlite's default features off
  (2026-12-08).
- rusqlite's `bundled` feature compiles SQLite's C source, so a C compiler is needed
  wherever the server is built; the dev container, CI's runner and the Flatpak SDK have
  one. Its build turns on foreign keys by default (`SQLITE_DEFAULT_FOREIGN_KEYS=1`);
  the server sets the pragma anyway. Seen 2026-12-08.
- Play requires 16 KB page-size compliance for native libraries from February 2027.
- `rustls-platform-verifier` on Android needs a Kotlin helper and a one-time init. This
  applies only if the core ever uses reqwest on Android.
- `tailscale serve` can front the server's port for HTTPS but needs HTTPS enabled in the
  tailnet's admin console and one terminal command on the host.
- `image`'s `nasm` feature builds rav1e's assembly and needs the `nasm` program wherever
  the server is built (dev container, CI, the Flatpak build); without it AVIF encoding
  is 2.5× slower. The dev container and CI's check job have it since `derivatives`
  (2026-12-09); the Flatpak build's is for M2 packaging. Seen 2026-12-06.
- An ffmpeg built with GPL parts (the runtime's `codecs-extra` extension adds x264 and
  x265) is a separate program the server runs with arguments and pipes, which the GPL
  FAQ's "mere aggregation" answer treats as two programs (read 2026-12-16). Hoard
  neither ships that extension nor asks ffmpeg for a GPL encoder.
- ravif always encodes 4:4:4 chroma. `image` 0.25.10's AVIF encoder fixes 8-bit output
  and sets alpha quality equal to colour quality, with no setting for either; ravif's
  own default would be 10-bit.
