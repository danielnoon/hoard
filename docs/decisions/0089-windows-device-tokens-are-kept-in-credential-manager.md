# 0089: The Windows app keeps device tokens in Credential Manager

- Date: 2026-12-23
- Status: Accepted

## Context

A paired device holds a token per library, which the core keeps through a store the
platform supplies ([core.md](../design/core.md#platform-seams)). Android's is over the
Keystore; the GNOME app's, for M3, is to be the Secret Service (issue #72). The Windows
client ([decision 0084](0084-hoard-gets-a-windows-client.md)) pairs from its first
release.

Read on 2026-12-23: Credential Manager holds a generic credential of up to 2,560 bytes
per Windows user, with a persistence that is local, or that roams in a domain profile.
`PasswordVault` roams with the Microsoft account. A file encrypted with DPAPI is
protected for the same Windows user. Any program running as that user can read all
three.

## Decision

Owner's choice, 2026-12-23, over a file encrypted with DPAPI:

**Device tokens are kept in Windows Credential Manager**, one generic credential per
paired library, with local persistence.

## Consequences

- The user sees the entries in Windows' own Credential Manager and can delete one; the
  library then needs pairing again.
- A token does not follow the user to another PC, which a device token must not.
- Nothing keeps the token from the user's other programs. That is true of every store
  on Windows.
- Uninstalling the app leaves the entries behind.
- Which crate or call writes them is asked when it is built: the Rust keyring store
  for Windows defaults to the roaming persistence.
