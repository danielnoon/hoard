# Slice: waits-lint

- Track: backlog-waits-lint, milestone M2 (backlog)
- Design areas: [tooling.md, "Tests and time"](../design/tooling.md#tests-and-time);
  decisions [0056](../decisions/0056-no-test-waits-a-fixed-time.md) and
  [0058](../decisions/0058-the-no-fixed-waits-lint-is-a-track-of-its-own.md)
- Issues taken: none
- Model: medium. The work is mechanical once each sleep is classed; the classes are
  settled below, site by site. The hardest decision left is where an `#[allow]` sits
  when the statement itself cannot carry it.

## Goal

`cargo clippy --workspace --all-targets -- -D warnings` fails on any call of
`tokio::time::sleep`, `tokio::time::sleep_until` or `std::thread::sleep` that does not
carry its own `#[allow(clippy::disallowed_methods, reason = "…")]`, and every sleep on
`main` today carries one.

## Acceptance checks

- [ ] `clippy.toml` at the repository root names the three functions under
  `disallowed-methods`, each with a reason that points at `docs/design/tooling.md#tests-and-time`.
- [ ] Each of the 60 sites in the inventory below carries
  `#[allow(clippy::disallowed_methods, reason = "…")]` on the narrowest item that
  silences it (see step 3), with a reason specific to that site. `grep` shows no
  `disallowed_methods` allow at module, crate or `impl` level.
- [ ] A crate that does not depend on tokio lints clean with the new `clippy.toml`:
  `cargo clippy -p hoard-query --all-targets -- -D warnings` passes.
- [ ] The ban bites: a sleep added without an allow to a test of `hoard-core`, linted
  with `cargo clippy -p hoard-core --all-targets -- -D warnings`, fails with
  `disallowed_methods` and the configured reason; the probe is then removed and the
  same command passes. Report the failing line.
- [ ] The two polls in `crates/hoard-server/tests/ingest.rs` that have no deadline
  (step 4) each panic with what they waited for when a deadline passes, instead of
  hanging or falling through.
- [ ] `tooling.md`, "Tests and time", describes the lint as present, not planned.
- [ ] CI's clippy step passes on the head commit (the proof that the ban holds in every
  crate, `hoard-gnome` included).

## Out of scope

- Absence waits written as a short `timeout()`, and Kotlin: the lint cannot see them;
  review keeps them (tooling.md says so already).
- Moving the many per-file poll helpers into one shared `wait_until` per crate, which
  would cut the number of allows. A refactor the roadmap line does not ask for.
- `#[expect]` instead of `#[allow]`: decision 0058 names `#[allow]`.
- Sleeps added by tracks that merge after this one: each such track gives its own sleep
  an allow when it takes `main` in (roadmap, "Tracks").

## Plan

### Inventory (taken from `main` at `dd65ac7`, 2026-12-11)

No site is a fixed wait. Classes and the reason each allow states:

**Production waits (8)**
- `crates/hoard-core/src/events/mod.rs:318` — the event stream's backoff before a retry.
- `crates/hoard-core/src/uploads/mod.rs:260` — an upload's backoff before a retry.
- `crates/hoard-core/src/sharing/mod.rs:315` — the pairing code's expiry.
- `crates/hoard-server/src/network.rs:322` — the shutdown deadline of a listener.
- `crates/hoard-server/src/lib.rs:330` — the server's shutdown deadline.
- `crates/hoard-server/src/jobs/runner.rs:343` (`sleep_until`) — the drain deadline.
- `crates/hoard-server/src/jobs/clock.rs:40` — the system clock waiting for a due time.
- `crates/hoard-gnome/src/application.rs:894` (`std::thread::sleep`) — the app's poll
  for the server process to answer, on its own thread.

**Test servers and fakes (3)**
- `crates/hoard-core/src/http/testing/server.rs:114` — the test server's pause after a
  failed accept, so a persistent error does not spin.
- `crates/hoard-core/src/http/testing/server.rs:196` — a scripted `Step::Wait`: the
  delay a time-limit case asks the server for.
- `crates/hoard-core/src/http/testing/memory.rs:193` — the in-memory fake's scripted
  `Step::Wait`.

**Tests on a paused clock, and tests of a time limit (5)**
- `crates/hoard-core/src/runtime.rs:370`, `:379` — the sleep is what the test checks:
  a paused core runs an hour's sleep at once.
- `crates/hoard-core/src/events/tests.rs:369` — a sentinel on the paused core.
- `crates/hoard-core/src/events/tests.rs:768` — a press five paused seconds in.
- `crates/hoard-core/src/http/testing/cases.rs:780` — the idle-limit case's measure.

**Polls inside a deadline (44)**
- `crates/hoard-core/src/events/tests.rs:565`, `:615`
- `crates/hoard-core/tests/viewer.rs:98`, `:114`, `:126`, `:139`
- `crates/hoard-core/tests/grid.rs:115`, `:138`, `:488`, `:565`, `:667`, `:722`, `:826`, `:936`
- `crates/hoard-core/tests/upload_queue.rs:437`, `:482`, `:529`, `:854`, `:985`
- `crates/hoard-core/tests/libraries.rs:89`
- `crates/hoard-core/tests/sharing.rs:59`, `:222`, `:750`
- `crates/hoard-core/tests/shell.rs:50`, `:449`, `:618`, `:654`, `:667`, `:772`, `:779`, `:827`
- `crates/hoard-server/src/network.rs:742`
- `crates/hoard-server/src/jobs/tests.rs:812`
- `crates/hoard-server/src/db/mod.rs:711` (`std::thread::sleep`, inside a write)
- `crates/hoard-server/tests/auth.rs:330`
- `crates/hoard-server/tests/support/mod.rs:460`
- `crates/hoard-server/tests/uploads.rs:221`
- `crates/hoard-server/tests/thumbnails.rs:207`
- `crates/hoard-server/tests/probe.rs:211`
- `crates/hoard-server/tests/purge.rs:42`
- `crates/hoard-server/tests/binary.rs:74`, `:274` (`std::thread::sleep`)
- `crates/hoard-server/tests/ingest.rs:493`, `:791` (given deadlines in step 4)

### Steps

1. **`clippy.toml`** at the repository root (none exists in any crate):

   ```toml
   disallowed-methods = [
       { path = "tokio::time::sleep", reason = "a test waits for the state it checks, not a time: docs/design/tooling.md#tests-and-time" },
       { path = "tokio::time::sleep_until", reason = "…same…" },
       { path = "std::thread::sleep", reason = "…same…" },
   ]
   ```

   If clippy warns that a tokio path does not resolve in a crate without tokio
   (`hoard-query`, `hoard-api`, `xtask`, …), add `allow-invalid = true` to the two tokio
   entries; confirm with the `hoard-query` check.

2. **Rerun the inventory** before editing:
   `grep -rn --include=*.rs -E '\bsleep(_until)?\s*\(' crates xtask`. A site not in the
   list above that is a fixed wait in a test is a question for the orchestrator, not an
   allow.

3. **An allow at each site**, on the narrowest item clippy honours:
   - the statement itself (`#[allow(...)] tokio::time::sleep(d).await;`) or the `let`
     that holds the sleep (`events/mod.rs`, `sharing/mod.rs`, `runner.rs`);
   - where the sleep sits inside an expression no statement isolates
     (`server.rs:196`, inside an `if` condition), the match arm;
   - inside a macro such as `tokio::select!`, the statement in the arm's block; if
     clippy does not honour it there, the smallest enclosing `let` or arm outside the
     macro.
   Never the function, `impl`, module or crate. The reason names the class and what
   the sleep is for, in the words of the inventory: for a poll, what it looks at and
   that a deadline bounds it ("a poll: nothing announces the stream's opening; the
   deadline above bounds it"); for production, what the wait is ("the event stream's
   backoff before it retries"); for a fake, what scripts it.

4. **The two polls in `crates/hoard-server/tests/ingest.rs` without a deadline**:
   `:493` loops while jobs remain with no bound, and `:791` falls through silently after
   500 tries. Give each a deadline that panics with what it waited for, following the
   pattern of `tests/uploads.rs:221` (`reaches`).

5. **Lint each changed crate locally, one at a time:** `hoard-query` (step 1's check),
   `hoard-core`, `hoard-server`; `hoard-gnome` only if its GTK build is already warm in
   `target/`, otherwise CI shows it. Run the probe of the acceptance checks in
   `hoard-core`. No workspace-wide run, and one cargo command at a time: the owner's
   machine has crashed under parallel builds.

6. **`docs/design/tooling.md`, "Tests and time"**: replace the "which slice
   `waits-lint` … adds once those slices have merged" paragraph and the sentence about
   track `backlog-flaky` removing waits with the present: the lint and review hold the
   rule; the `clippy.toml` bans the three; each production sleep, poll and fake's sleep
   carries its allow with a reason; a new one does too; what the lint cannot see.

## Decisions made here

None yet.

## State

Approved by the owner, 2026-12-11, as written. Built by the implementer in cd1622a.

finish-slice, 2026-12-11:
- Step 1 (acceptance checks): `clippy.toml` as planned, tokio entries with
  `allow-invalid = true`. 60 sleeps, 60 allows, none at module or crate level.
  `hoard-query` lints clean, and a `std::thread::sleep` probe in it fails with
  `disallowed_methods` and the configured reason (orchestrator's run). `ingest.rs`'s two
  polls have deadlines. `tooling.md` is in the present. **Open:** 43 polls share one
  generic reason, which fails the check "a reason specific to that site" and step 3
  ("for a poll, what it looks at").
- Step 2 (CI): run 48923093721 on cd1622a in progress.
- Step 3 (scope): every changed file is named by the plan.
- Step 4 (documentation): `tooling.md` compared; matches.
- Step 5 (review, Opus, 2026-12-11): two findings, both to fix now.
  1. The 43 poll allows share one generic reason (as under step 1). Five are bounded by
     a count of tries, not a deadline, so "the deadline around it" is wrong there:
     `libraries.rs:89`, `upload_queue.rs:482`, `auth.rs:330`, `support/mod.rs:460`,
     `uploads.rs:221`.
  2. `ingest.rs:492`'s new deadline is 5 s, but it waits for a probe job, which every
     other test bounds by `JOB_WAIT` (20 s); under load it could flake.
  Everything else clean: no missed sleep, placement, `clippy.toml`, classification,
  docs.

## Next step

Implementer, one round:
1. Give each of the 43 poll allows a reason of its own that names what the poll looks
   at and what bounds it: a deadline, `SOON`, `JOB_WAIT`, or a count of tries
   ("a poll: nothing announces the stream's opening; the deadline above bounds it";
   "a poll: nothing announces the device's last-seen write; 500 tries bound it").
   Sites that share a helper body (`probe.rs`, `thumbnails.rs`, `purge.rs`) may share
   wording.
2. `crates/hoard-server/tests/ingest.rs:492`: bound the jobs poll by 20 s, as
   `JOB_WAIT` does in `probe.rs`, `thumbnails.rs` and `purge.rs`.
Then lint `hoard-core` and `hoard-server` (one at a time), run `cargo fmt --all`, and
commit.
