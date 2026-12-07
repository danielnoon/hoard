# Slice: repo-scaffold

- Milestone: M0
- Design areas: [core.md](../design/core.md) (workspace),
  [dependencies.md](../design/dependencies.md), and a new
  [tooling.md](../design/tooling.md) written by this slice

## Goal

Hoard is a public GitHub repository holding a Cargo workspace of empty crates, both
licences, and one command, `cargo xtask check`, that CI runs on every pull request to a
protected `main`.

## Acceptance checks

Workspace and files

- [ ] `cargo metadata --no-deps --format-version 1` lists exactly `hoard-api`,
  `hoard-query`, `hoard-core`, `hoard-server`, `hoard-gnome`, `hoard-import-wtag` and
  `xtask`, each with licence `MIT OR Apache-2.0`.
- [ ] `android/README.md` exists as the placeholder and `android/` holds no Gradle files.
- [ ] `LICENSE-MIT`, `LICENSE-APACHE` and `README.md` exist at the top level;
  `diff LICENSE-APACHE /usr/share/common-licenses/Apache-2.0` shows no difference.

The check command

- [ ] `cargo xtask check` exits 0 on this branch; its output is in the pull request.
- [ ] Each step fails when it should, shown once and reverted: a misformatted file fails
  `fmt`; a compiler warning fails `clippy`; a failing test fails `test`; a workspace
  crate temporarily relicensed `GPL-3.0-only` fails `licences`.
- [ ] `cargo test -p xtask` passes, covering the `docs/slices/` rule: absent or empty
  passes, any file fails and is named in the message.
- [ ] `cargo xtask check --for-main` fails while this slice file exists and passes once
  it is deleted; without the flag on a slice branch the step reports that it was skipped.

CI

- [ ] `.github/scripts/changed-areas.sh` prints `android=false` for a list containing
  only `crates/hoard-server/src/main.rs` and `android=true` for `android/README.md` and
  for `crates/hoard-core/src/lib.rs`.
- [ ] `gh pr checks` on this slice's pull request shows the `ci` job green.

GitHub

- [ ] `gh repo view danielnoon/hoard --json visibility,name` shows a public repository
  named `hoard`.
- [ ] `gh api repos/danielnoon/hoard/branches/main/protection` shows: pull request
  required, required status check `ci`, admins included, force-pushes and deletion
  blocked.
- [ ] `gh api repos/danielnoon/hoard` shows merge commits allowed, squash and rebase
  merging disabled.

## Out of scope

- Any code inside the crates beyond what makes them compile. Later M0 and M1 slices fill
  them.
- The Android Gradle project. Only a placeholder directory; `spike-android-bindings`
  starts it, and adds the real Android CI job and the 16 KB check.
- Flatpak manifest and building in the GNOME SDK. The SDK's Rust (1.98.0 seen locally)
  trails the pinned toolchain; the GNOME packaging slice reconciles that.
- Security advisory, duplicate-version and source checks in cargo-deny. Only licences
  now; filed as an issue.
- The strings catalog checks in `cargo xtask check` (`strings-catalog` slice).
- Release automation, Dependabot or Renovate, issue templates.
- Trying a direct push to `main` to prove protection blocks it. The API output is the
  evidence; a misconfigured rule would let a junk commit land.

## Plan

1. **Workspace.** Root `Cargo.toml` (resolver 3, edition 2024, shared
   `[workspace.package]` with version `0.0.0`, licence, repository, `publish = false`).
   Crates under `crates/`: `hoard-api`, `hoard-query`, `hoard-core`, `hoard-import-wtag`
   as empty libraries; `hoard-server`, `hoard-gnome` as empty binaries. `xtask/` at the
   root. `.cargo/config.toml` gives the `cargo xtask` alias. `rust-toolchain.toml` pins
   `1.100.1` with rustfmt and clippy. `.gitignore` for `target/` and
   `.claude/worktrees/`. `Cargo.lock` is committed.
2. **Licences and README.** `LICENSE-MIT` with "Copyright (c) 2026 The Hoard
   contributors"; `LICENSE-APACHE` copied from the system's verbatim Apache-2.0 text; a
   short `README.md` (what Hoard is, status, layout, how to run the check, licence).
   `android/README.md` placeholder.
3. **xtask, test-first.** clap 4.6.10 (derive). One subcommand, `check`, running in
   order and stopping at the first failure:
   - `fmt`: `cargo fmt --all --check`
   - `clippy`: `cargo clippy --workspace --all-targets --locked -- -D warnings`
   - `test`: `cargo test --workspace --locked`
   - `licences`: `cargo deny check licenses`
   - `slices`: `docs/slices/` holds no files. Enforced when the current branch is `main`
     or `--for-main` is given; otherwise reported as skipped.

   `--skip <step>` leaves a step out (CI uses it for `licences`, see step 5). The slices
   rule is a pure function over a directory, written test-first.
4. **deny.toml.** An allow-list, so anything not listed fails, GPL and AGPL included:
   `MIT`, `Apache-2.0`, `Unicode-3.0` (the last is needed by `unicode-ident`, pulled in
   by clap's derive macros). Workspace crates are checked too. Install cargo-deny 0.22.3
   locally with `cargo install --locked` into `~/.cargo/bin`.
5. **CI.** One workflow, `.github/workflows/ci.yml`, on pull requests and on pushes to
   `main`. Actions pinned by commit hash.
   - `changes`: runs `.github/scripts/changed-areas.sh` over `git diff --name-only`
     and outputs `android`. Android paths: `android/`, `crates/hoard-core/`,
     `crates/hoard-api/`, `crates/hoard-query/`, root Cargo files,
     `rust-toolchain.toml`, `.github/`.
   - `check`: always. Swatinem/rust-cache, then
     `cargo xtask check --for-main --skip licences`.
   - `licences`: always. EmbarkStudios/cargo-deny-action with `check licenses` against
     the same `deny.toml`. This is the owner's choice of how CI gets cargo-deny; the
     action bundles 0.22.2 against 0.22.3 locally.
   - `android`: only when `changes` says so. A placeholder step until the Android
     project exists.
   - `ci`: always runs last and fails if any job above failed or was cancelled. The one
     required check.
6. **Documentation.** New `docs/design/tooling.md` (build environment, toolchain pin,
   what the check command runs, CI shape, branch protection, merge method), linked from
   `docs/design/README.md`. A "Tooling" table in `dependencies.md`. Decision record 0007
   for merge commits. `finish-slice` step 5 gains "run `cargo xtask check --for-main`
   after deleting the slice file".
7. **GitHub.** Create public `danielnoon/hoard`, add it as `origin`, push `main`, then
   set repository merge settings (merge commits only, delete branch on merge) and branch
   protection on `main`. Push the slice branch.
8. **Finish.** `finish-slice`: evidence for every check, independent review, tick the
   roadmap, file follow-up issues, delete this file, open the pull request, confirm CI
   is green.

## Decisions made here

Answered by the owner on 2026-12-06; each is written into `docs/design/tooling.md` and
`docs/design/dependencies.md` in step 6.

- Build tooling runs in the container the sessions already run in (Ubuntu 26.10), using
  the rustup in the home directory.
- Rust is pinned to 1.100.1 in `rust-toolchain.toml`.
- Licence check: cargo-deny 0.22.3 (over cargo-about, cargo-license, own check).
- xtask uses clap 4.6.10 (over std only, xshell).
- CI gets cargo-deny through EmbarkStudios/cargo-deny-action v2.1.5 (over
  taiki-e/install-action, `cargo install`).
- CI cache: Swatinem/rust-cache v2.9.3 (over actions/cache by hand, none).
- Path filters: a shell step and one gate job `ci` (over dorny/paths-filter, separate
  workflows).
- Copyright line: "The Hoard contributors".
- Repository: `danielnoon/hoard`, public.
- `main`: strict protection including admins; merge commits only, because a squash would
  drop slice files from `main`'s history (decision record 0007).
- Git identity is Daniel Noon <danielanoon@outlook.com>, set globally; the root commit
  was re-authored to match before the first push (`2a3f2f2` became `87ca0fb`).

## State

2026-12-06. Plan steps 1 to 6 are done and committed on `slice/repo-scaffold`:
workspace, licences, README, xtask check, `deny.toml`, the CI workflow and the
documentation. `cargo xtask check` passes locally; each step was shown failing when it
should (formatting, a dead-code warning, a failing test, a crate relicensed GPL-3.0-only,
this file under `--for-main`). cargo-deny 0.22.3 is installed in `~/.cargo/bin`.

Nothing has touched GitHub yet. The CI workflow has never run, so
`rustup show active-toolchain || rustup toolchain install` on the runner and the
cargo-deny action inside its container are unproven.

## Next step

Plan step 7: `gh repo create danielnoon/hoard --public`, add it as `origin`, push
`main`, set merge settings and branch protection, push `slice/repo-scaffold`. Then the
`finish-slice` skill.
