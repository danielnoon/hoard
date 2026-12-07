# Android app

Kotlin and Jetpack Compose over the UniFFI bindings to `hoard-core`.

## Targets

- Android 12 or later. Thumbnails are AVIF, which Android decodes natively from 12.
- No Google Play Services anywhere, so the app can ship on F-Droid, as a direct APK, and
  on Play.
- Native libraries must be 16 KB page-size compliant; verify in the check command.

## Building the core in

A Gradle task runs `cargo-ndk` and the binding generator. No third-party Gradle plugin
sits between the build and the Rust toolchain.

## Scope

1. **Basic** (alongside the basic GNOME app): pair with a server, browse, search, view.
2. **Parity**: everything the desktop app does, including organizing, bulk operations,
   slideshows and administration.

## Platform pieces

- **HTTP:** one OkHttp client, shared three ways: it implements the core's HTTP trait,
  and it backs the image loader and the media player.
- **Images:** Coil 3, with per-request auth headers, and its companion zoom library in
  the viewer.
- **Video and audio:** AndroidX Media3, with a media session service for background
  audio.
- **Slideshows:** images are drawn by the image loader in Compose while a separate
  player in the service runs the soundtrack.
- **Pairing:** QR codes scanned with CameraX and zxing-cpp.
- **Adding media:** a share target for single and multiple items, and an in-app picker.
  Shared content is copied into app storage before upload, because the read permission
  ends with the sharing activity.
- **Uploads:** run under WorkManager as a foreground data-sync task so they survive the
  app leaving the screen. The worker drives the core's upload queue.
- **Token storage:** the platform keystore.

## Network

The server may be reached over plain HTTP at a user-supplied address, so the app
permits cleartext traffic globally. Android 17 adds a local-network permission that may
apply to Tailscale addresses; that needs a test on a real device.
