# 0005: The core's HTTP is supplied by each platform

- Date: 2026-12-06
- Status: Accepted

## Context

The shared core needs an HTTP client on Linux and Android. Options were one Rust client
everywhere (recommended), the platform's own client behind a trait, or a lower-level
Rust client.

On Android, the image loader and the media player already use OkHttp. A Rust client
there would mean a second connection pool and extra setup for certificate verification.

## Decision

The owner chose platform clients behind a trait. The core defines an HTTP interface;
the desktop supplies `reqwest`, Android supplies OkHttp.

## Consequences

- Android has one HTTP stack, shared by the core, images and video.
- Every core request on Android crosses the binding layer.
- The binding tool has no stream type. The event stream is delivered through a callback,
  and uploads cross as bounded chunks, which suits tus.
- Behaviour can differ between platforms (timeouts, redirects, retries). The trait's
  contract must be explicit and covered by a shared test suite both implementations
  pass.
- The core can be tested against an in-memory implementation of the trait.
