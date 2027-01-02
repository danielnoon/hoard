# 0219: The Windows app's Rust is built before its bindings

- Date: 2027-01-02
- Status: Accepted

## Context

The Windows app keeps in Rust what is not interface: making the core with its HTTP
client, the bundled server's supervision, picture decoding and the secret store,
proposed as a crate, `hoard-windows` ([windows.md](../design/windows.md#the-parts)). The
roadmap cut that work into slices only when the spikes were in, and the two spikes that
need C# bindings waited on a third party's release
([decision 0088](0088-uniffi-upgrades-wait-for-both-generators.md)). So nothing of the
app could start.

What a spike can change in that Rust is how C# reaches it: whether a second crate
exports through UniFFI beside `hoard-core`, which shapes generate, how pixels are handed
over. What the Rust does (start a server and watch it, keep a token, decode a picture)
does not depend on those answers, and CI's `windows` job can test it with no C#.

## Decision

Owner's choice, 2027-01-02:

**What the Windows app's Rust does is built now, as plain Rust tested by CI's `windows`
job. Only its surface toward C# waits for the spikes.** Three slices, in two tracks that
need nothing but `server-on-windows`:

- `windows-library`: `windows-supervisor`, then `windows-token-store`.
- `windows-pictures`: `windows-pictures`.

The spikes' track is split in two with it. `spike-windows-bindings` starts at once
([decision 0218](0218-the-windows-spikes-generate-from-the-generators-unreleased-upgrade.md)).
`spike-windows-grid` starts after it and after `windows-pictures`, and measures the
decoder that ships, not one of its own.

What still waits, and on what:

| Waits | On |
|---|---|
| What `hoard-windows` exports through UniFFI, and whether it is a second exporting crate or the HTTP traits are implemented in C# | `spike-windows-bindings` |
| How decoded pixels reach the interface, the bounds of the two picture caches, how many instances of the pipe wait | `spike-windows-grid` |
| The stream the player reads through, and every screen | The app's slices, cut when the spikes are in |

## Consequences

- Three Windows tracks can start the day this merges, and a fourth when
  `spike-windows-bindings` and `windows-pictures` have merged.
- If `spike-windows-bindings` finds that the HTTP traits must be implemented in C#, the
  crate's Rust stays and the way the core is made changes. Until then the
  crate carries no UniFFI attribute and no dependency on `uniffi`, so that either
  answer is an export laid over it.
- The two tracks meet in the new crate's manifest; the one that merges second merges
  `main` in, as the roadmap says of every pair of tracks.
- `windows-token-store` implements the core's `SecretStore` as it stands. What
  `vm-libraries-desktop` changes in that trait it changes in this store too.
- Each slice asks the owner about the dependencies it adds, as every slice does.
