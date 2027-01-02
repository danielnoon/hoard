# 0218: The Windows spikes generate C# from the generator's unreleased upgrade

- Date: 2027-01-02
- Status: Accepted

## Context

[Decision 0088](0088-uniffi-upgrades-wait-for-both-generators.md) says that nothing is
generated for C# until a release of `uniffi-bindgen-cs` supports the pinned UniFFI,
`=0.33.0`. Two spikes wait on that: `spike-windows-bindings`, which finds how the core
is made from C#, and `spike-windows-grid`, which measures the grid. Most of the Windows
app is cut only on what they find.

Seen on 2027-01-02: the generator's latest release is still v0.12.1 of 2026-12-03, for
UniFFI 0.32.2. Its upgrade to 0.33.0 is pull request 198, open since 2026-11-29 and not
touched since 2026-12-10, with no review and no comment; its head is commit
`87f91dd4dd1a62768233e34a099bd40a35c39aca`, in its author's fork
(`dennisameling/uniffi-bindgen-cs`, branch `upgrade/uniffi-rs-0.33.0`), two commits
over the v0.12.1 release. The project's own build and tests have not run on it: their
run waits for a maintainer's approval. That its 187 binding tests pass on Windows is
its author's report. UniFFI's latest release is 0.33.0.

A basic, usable Windows build is the owner's priority, and Windows work must stop
waiting (owner, 2027-01-02).

## Decision

Owner's choice, 2027-01-02:

**The two spikes, `spike-windows-bindings` and `spike-windows-grid`, may generate C#
from that pull request, at that commit, named by its full hash.** A spike's programs
are thrown away, and so is what they generated.

The rest of decision 0088 stands. Code that ships is generated only by a release of the
generator that supports the pinned UniFFI, and the pin moves only to a version both
generators support.

## Consequences

- The spikes start without a release, and what they find is found with a generator
  nobody upstream has reviewed. What a spike reports of a shape that does not generate
  or run says which generator it used, and is looked at again with the release.
- The commit is fetched from a fork. A branch can be pushed over, so the spike names
  the hash and not the branch; if the hash is gone, the spike comes back to the owner.
- The generator is built and run in CI's `windows` job and in the Windows virtual
  machine, as a build tool installed outside the workspace: a git dependency would
  fail cargo-deny and the Flatpak's check. Nothing it makes enters a package, and the
  job's step that generates leaves `main` with each spike's programs.
- Hoard still maintains no generator code: a spike that meets a fault in the generator
  reports it and does not patch it.
- The first slice that builds the app still waits for a release. If none has come when
  the spikes are in, this record and 0088 are the ones to look at again.
