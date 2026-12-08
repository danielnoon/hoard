# 0019: A platform adapter that draws no screen is not held by the design gate

- Date: 2026-12-08
- Status: Accepted

## Context

[Decision 0016](0016-app-design-before-app-code.md) says no app code is written without
an approved design. Cutting M1 into slices raised what that covers. The core's HTTP is
supplied by each platform ([decision 0005](0005-platform-http-behind-a-trait.md)), whose
contract "must be explicit and covered by a shared test suite both implementations
pass". The Android implementation is Kotlin over OkHttp, in the Android project.

Read to the letter, 0016 would put that implementation in M2, behind the Android
design. The contract would then be fixed in M1 with reqwest and an in-memory client
only, and the API client, the event stream and uploads built on it, before the platform
where the spike found the hard cases (cancelling during a body read) had run it.

## Decision

The design gate of decision 0016 holds screens and interaction: anything a user sees or
does. Code on a platform that draws nothing and implements a seam the core defines is
not held by it. The OkHttp implementation of the HTTP trait is built in M1, in its own
slice (`android-http-client`), and the core's API client waits for it. The owner chose
this over building it in M2, and over building it in M1 only after the Android design.

## Consequences

- The HTTP contract is proven on both platforms before the core is built on it.
- M1 gains a slice that needs the Android toolchain.
- The same reading applies to the other platform seams, secure storage for one: the
  adapter may be built when the core needs it; where the user meets it waits for the
  design.
- A slice that claims this reading says so in its plan, and the owner approves it there.
  It is not a way around the gate for a screen that is "only plumbing".
