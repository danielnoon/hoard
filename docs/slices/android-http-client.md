# Slice: android-http-client

- Milestone: M1
- Design areas: [android.md](../design/android.md) (the HTTP trait in Kotlin, building
  the core in), [core.md](../design/core.md) (the contract and its suite),
  [tooling.md](../design/tooling.md) (the check command),
  [dependencies.md](../design/dependencies.md)
- Model: medium, as the roadmap proposes; the hardest decision is mapping OkHttp's
  failures and cancellation onto the contract, which the suite judges case by case.
  Run on: Opus 5.5

## Goal

A Kotlin implementation of the core's `HttpClient` over OkHttp passes all of the HTTP
contract suite's cases through the real binding layer, on the host's JVM in every check
and CI run, and once on the owner's phone.

## Acceptance checks

- [x] `android/app` has an OkHttp implementation of `HttpClient` and `ResponseBody`
      (`dev.beaw.hoard.http`), with its exception mapping in one function.
- [x] A third build type, `httpTesting`, builds the core with `--features http-testing`
      and generates its bindings from that build; `debug` and `release` do not (the
      debug APK's bindings have no `httpContractCases`).
- [x] A JUnit 4 test runs `runHttpContractCase` for every name in `httpContractCases()`
      against the OkHttp client, and fails on any `HttpContractFailure` or on a case
      list that is empty: `./gradlew testHttpTestingUnitTest` passes on the host's JVM
      with all cases run (count in the Gradle report).
- [x] `cargo xtask android` runs that test as well as building and checking the debug
      APK, so `cargo xtask check` and CI's `android` job run it.
- [x] `compressed_response_arrives_decoded` runs and passes against OkHttp's own gzip.
- [x] The same test class passes as an instrumented test
      (`connectedHttpTestingAndroidTest`) on the owner's Pixel, run once and recorded in
      android.md with date and device.
- [x] Repeated JVM runs (at least five in a row) pass, so the timing margins hold from
      Kotlin; any margin that had to change is recorded in core.md with why.
- [x] android.md's "The HTTP trait in Kotlin" describes what was built and observed, not
      advice; dependencies.md records OkHttp, coroutines, JUnit 4, AndroidX Test and the
      JNA jar as used; tooling.md's `android` step says it runs the contract test.
- [ ] `cargo xtask check --for-main` passes.

## Out of scope

- Using the client from the app: the core's API client and its wiring into the app are
  `core-api-client`. The app still makes no request, so the main manifest gains no
  `INTERNET` permission; only the `httpTesting` variant does.
- TLS (issue #31), sharing the client with Coil and Media3 (their slices), R8 rules
  (first release build).
- Splitting the bindings into a Gradle library module: noted as a possible later slice.
- A screen of any kind.

## Plan

1. Add the dependencies (OkHttp 5.5.1, kotlinx-coroutines-android 1.11.0; for tests
   JUnit 4.13.2, AndroidX Test runner 1.7.0 and ext-junit 1.3.0, JNA 5.19.1 jar).
2. Gradle: the `httpTesting` build type (initWith debug); the cargoNdk task takes a
   feature list per variant; a host cargo build of `hoard-core --features http-testing`
   feeds `jna.library.path` for that variant's unit test; `testBuildType` is
   `httpTesting`; a variant manifest grants `INTERNET` and plain HTTP to loopback.
3. The contract test first (one JUnit 4 parameterised class, shared by the JVM and
   instrumented source sets), red against a stub client.
4. The OkHttp client, case by case until green: shared client with redirects, TLS
   redirects and retries off, 10 s connect; `send` with a per-call `callTimeout`;
   `open` with a coroutine head limit; body reads on `Dispatchers.IO` with an idle
   limit, cancelling the call on cancellation, timeout and `release`; an
   `EventListener` to tell `Connect` from `ConnectionLost`; a response that arrives
   after cancellation is closed.
5. `cargo xtask android` runs `testHttpTestingUnitTest`; repeat the JVM run five times.
6. Run the instrumented test on the owner's phone over adb; record the result.
7. Documents, then `finish-slice`.

## Decisions made here

2026-12-08, owner's choices, written into android.md, core.md, tooling.md and
dependencies.md:

- The suite runs as a host JVM test in every check and CI run, and once on the owner's
  phone as an instrumented test.
- OkHttp 5.5.1; kotlinx-coroutines-android 1.11.0 declared explicitly; JUnit 4.13.2;
  AndroidX Test runner 1.7.0 and ext-junit 1.3.0 for the phone run; JNA 5.19.1's plain
  jar for the JVM test only.
- The testing build enters Gradle as a third build type, `httpTesting`.
- The JVM contract test is part of `cargo xtask android`, not a step of its own.
- The `INTERNET` permission OkHttp's artifact brings stays, documented.
- The client ignores the system proxy, as the desktop's does.

## State

- All 37 cases pass on the JVM (five runs in a row, ~13.4 s each) and on the owner's
  Pixel 11 Pro, Android 17 (16.2 s), 2026-12-08.
- Detour, in the way and small: `run_http_contract_case` panicked when awaited outside
  tokio (as from Kotlin); fixed, with `tests/http_contract_outside_tokio.rs`.
- OkHttp resent a 503 with `Retry-After: 0` regardless of settings; a pair of
  interceptors hides the header from its follow-up step.
- The gzip case was shown to bite by stripping `content-encoding` for one run.
- Documents updated. Remaining: `cargo xtask check --for-main`, `finish-slice`.

## Next step

Run `cargo xtask check`, then the `finish-slice` skill.
