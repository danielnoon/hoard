# 0208: The GNOME app keeps device tokens with libsecret

- Date: 2026-12-30
- Status: Accepted

## Context

A paired device holds a token per library, which the core keeps through a store the
platform supplies ([core.md](../design/core.md#platform-seams)). Android's is over the
Keystore and Windows' is Credential Manager
([decision 0089](0089-windows-device-tokens-are-kept-in-credential-manager.md)). The
GNOME app of M2 shows only its own library, which needs none; M3 pairs it with others
(issue #72).

Read on 2026-12-30, on crates.io and in each project's own description:

- `libsecret` 0.9.0 (MIT): gtk-rs bindings to the C libsecret that the GNOME runtime
  ships (LGPL, linked dynamically). It needs gio and glib 0.22, which the app has.
  libsecret is described as keeping, inside a sandbox, an encrypted file of the app's
  own, keyed through the Secret portal.
- `oo7` 0.7.3 (MIT): pure Rust, made for sandboxed apps, asynchronous. It brings zbus
  6 and ashpd 0.14, the tree the owner turned down for the Background portal on
  2026-12-10 ([dependencies.md](../design/dependencies.md)). Its maintainers say an
  older libsecret was not usable inside the Flatpak sandbox.
- A file readable by the user only, as the developer client keeps: no dependency and
  no encryption, so any program that reads the home directory reads the tokens.

## Decision

Owner's choice, 2026-12-30, over oo7 and over a private file:

**The GNOME app keeps device tokens with libsecret**, through the `libsecret` crate.

## Consequences

- No crate beyond the bindings and their `-sys` crate enters the tree.
- The slice that builds it (`gnome-token-store`) first shows that a token written in
  the installed Flatpak is read back after a restart. If it is not, the choice comes
  back to the owner with oo7 as the alternative.
- Outside a sandbox the token is in the session's keyring, where the user's other
  programs can read it, as on Windows.
- A keyring that is locked or cannot be read is shown as that, not as a library that
  needs pairing again ([gnome.md](../design/gnome.md#tokens)). Whether libsecret
  tells the two apart by itself is not confirmed, and is shown by the same slice.
