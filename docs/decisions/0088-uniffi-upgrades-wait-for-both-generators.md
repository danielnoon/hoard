# 0088: UniFFI's version moves only when the Kotlin and C# generators both support it

- Date: 2026-12-23
- Status: Accepted; what the Windows spikes may generate from is changed by 0218

## Context

The workspace pins one UniFFI version, `=0.33.0`, for the core and for the Kotlin
bindings the Android app is built with. UniFFI generates Kotlin itself. The Windows
client ([decision 0085](0085-the-windows-client-is-winui-3-in-c-sharp.md)) needs C#,
which only `uniffi-bindgen-cs` generates: a third-party project (NordSecurity,
MPL-2.0) that follows UniFFI's releases.

Seen on 2026-12-23: its latest release, v0.12.1 of 2026-12-03, is for UniFFI 0.32.2,
and generated code for one version does not load a library built with another. Its
upgrade to 0.33.0 is pull request 198, open since 2026-11-29. Its releases for 0.31,
0.32.0 and 0.32.2 came on 2026-10-09, 2026-11-09 and 2026-12-03.

## Decision

Owner's choice, 2026-12-23, over building the generator from a fork or a branch when
it lags, and over deciding at the first upgrade:

**The workspace's UniFFI version moves only to a version both generators support.** The
rule holds from this record on. Nothing is generated for C# until a release of the
generator supports the version pinned.

## Consequences

- Hoard maintains no generator code.
- Dependabot's UniFFI pull request stays open until the C# generator catches up,
  typically some weeks. The Android app waits with it.
- If UniFFI releases again before the generator supports 0.33.0, the pin stays at
  0.33.0 and Windows code still waits.
- A UniFFI release that fixes a vulnerability waits too, unless the owner decides
  otherwise for that release.
- If the generator stops following UniFFI, this record is the one to replace.
