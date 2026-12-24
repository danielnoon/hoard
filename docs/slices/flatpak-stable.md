# Slice: flatpak-stable

- Track: flatpak-channel, milestone M2 (second pull request)
- Design areas: [tooling.md](../design/tooling.md#the-flatpak-remote),
  [gnome.md](../design/gnome.md#installing-and-updating)
- Issues taken: none
- Model: medium. The hardest decision left is how the publishing workflow tells a tag from
  `main` without trusting a name; the plan settles it.

## Goal

Pushing a tag `v*` on a commit of `main` republishes the app's `stable` branch, and the
README tells a person how to install it or move an existing install onto it with the
library kept.

## Acceptance checks

On the pull request:

- [ ] CI passes with the changed `ci.yml`.
- [ ] The `flatpak-remote` job's test installs the bundle as a local build installs (branch
  `master`), puts a file in the app's data folder, runs the documented move onto `stable`,
  and finds `stable` installed from the remote, `master` gone and the file unchanged.
- [x] The tag lookup the workflow uses, run by hand with `gh api`, returns the commit for
  an existing tag of a public repository, lightweight and annotated, and fails for a
  missing one. (2026-12-24: cli/cli v2.60.0, lightweight; git/git v2.45.0, annotated, gave the
  commit and not the tag object; a missing tag gave HTTP 422 and exit 1.)
- [x] The README and gnome.md give the same commands, with the backup first. (2026-12-24:
  compared line by line.)

After the merge, by the orchestrator, listed in the pull request as not verified until then:

- [ ] The merge's own publication restores the first one from Pages against its record.
- [ ] The owner pushes the first tag: its run publishes `stable`, `main` keeps its commit,
  and both verify when pulled from the public address.
- [ ] The owner moves their install and reports.

## Out of scope

- A default branch in `hoard.flatpakrepo`: the commands name `stable`.
- GitHub Releases, version numbers in the app, and a rule that protects `v*` tags (the
  owner's to add).
- Moving `stable` back to an older commit: a tag on a commit that is not newer than the
  published one publishes nothing, as for `main`.
- A failed update on a stale cache: issue #354. AppStream metainfo: issue #126.
- Pushing a tag that is not on `main` to watch it refused: it would leave a failed
  deployment, which costs the next publication eleven minutes. The check is the one that
  already ran for `main`.

## Plan

1. `.github/workflows/ci.yml`: `push` gains `tags: ['v*']`. The concurrency group for a
   push becomes the ref and the commit (`github.ref` and `github.sha`), so a tag's run and
   `main`'s run of one commit do not cancel each other; a pull request's stays its number.
   Every job runs for a tag, as `changes` already does for any push. Update the comments
   that say "main".
2. `.github/workflows/publish-flatpak.yml`:
   - The job's condition admits `head_branch == 'main'` or `startsWith(head_branch, 'v')`.
   - A step before the bundle is downloaded, "Decide which branch this publishes", with
     `head_branch` passed through `env`, never written into the script. `main` gives
     `main`. Anything else must match `^v[0-9A-Za-z._+-]+$`, and
     `gh api "repos/$GITHUB_REPOSITORY/commits/refs/tags/$TAG" --jq .sha` must equal
     `HEAD_SHA`; that gives `stable`. Otherwise the step fails. This refuses a branch
     named like a tag, and a tag since moved or deleted. It sets the output `branch`.
   - The step that checks the commit is on `main` stays as it is, for both.
   - "Decide whether this build is newer" and "Add the build" use that output in place of
     the literal `main`.
   - Permissions do not change. No new action.
3. `.github/scripts/test-flatpak-remote.sh`: the move, in a second client with folders of
   its own, using the real bundle published to `stable`. Follow the file's `client`,
   `publish` and `passed` helpers. `flatpak-remote.sh` does not change.
4. The commands, in the README ("Installing on a desktop", short) and gnome.md
   ("Installing and updating", with the reasons). For a new install:

       flatpak remote-add --user --if-not-exists hoard https://danielnoon.github.io/hoard/hoard.flatpakrepo
       flatpak install --user hoard dev.beaw.Hoard//stable

   For an install from a bundle or a local build: quit Hoard, also from Background Apps;
   then

       cp -a ~/.var/app/dev.beaw.Hoard ~/hoard-backup
       flatpak remote-add --user --if-not-exists hoard https://danielnoon.github.io/hoard/hoard.flatpakrepo
       flatpak install --user hoard dev.beaw.Hoard//stable
       flatpak uninstall --user dev.beaw.Hoard//master

   Never with `--delete-data`. `stable` is installed before `master` is removed, so a
   failed download leaves the old app. If the test shows Flatpak does not allow that
   order, return with what it said. Say that the runtime comes from Flathub, that the
   builds carry no promise, and that a library a newer build has migrated does not open in
   an older one.
5. tooling.md and gnome.md describe `stable` as built: replace "What `stable` still needs"
   and the lines that say the slice adds it, and say what has not been seen (a tag's run).

## Decisions made here

None yet.

## State

Approved by the owner, 2026-12-24. Steps 1 to 5 are built (2026-12-24).

- The test script passes in the container below with a made-up bundle that names Flathub
  as its runtime repository, the move included (flatpak 1.16.6).
- The step "Decide which branch this publishes" was run as written against public
  repositories: `main`, a lightweight and an annotated tag, a tag at another commit, a
  missing tag and two names it refuses.
- Added to the plan's commands, in the README and gnome.md: a conditional `flatpak
  remote-add --user` of Flathub. A `--user` install does not fetch the runtime through a
  system-wide Flathub and fails with "runtime ... not found" (seen in the container).
- Not seen: a tag's run, and `head_branch` holding the tag's name in it.

For running the test script before CI does: never with this machine's own Flatpak, whose
installed app, remotes and `~/.var/app/dev.beaw.Hoard` are the owner's. Use a throwaway
`ubuntu:26.04` container with `--rm --memory 2g --cpus 2`, reached from here with
`distrobox-host-exec podman`, and a small made-up bundle, as tooling.md says ("The script
and its test"). No Flatpak build and no cargo is needed. Put a time limit on it. If it does
not run there soon, leave it to CI and say so. Files outside the worktree go in
`/tmp/claude-1000/s/453376081629/scratchpad/impl`.

Checked by the orchestrator, 2026-12-24: the diff against the plan (one addition kept, the
Flathub command for a runtime that is not found); a tag's run carries the tag's name in
`head_branch` in public repositories (flatpak/flatpak 1.18.6, sharkdp/bat v0.27.0,
BurntSushi/ripgrep 16.0.0). Review and CI are running.

`origin/main` with `android-release` merged in as 24ce23e1. The independent review ran once,
on 2026-12-24; its findings are below, and their fixes are not reviewed again.

## Next step

Fix the review's findings, all in this slice's own files:

1. **Only a past tip of `main` is published** (defect). `publish-flatpak.yml` accepts any
   ancestor of `main`, so a commit inside a merged branch, which may hold what the branch
   took back, can be tagged and published as `stable`; and a tag named `main` on such a
   commit, whose own `ci.yml` admits it, as `main`. Do what `sign-android.yml` does in "Check
   that the commit was a tip of main": `git rev-list --first-parent "$GITHUB_SHA"`, with
   `fetch-depth: 0` on the checkout. It covers both branches. The comparison in "Decide
   whether this build is newer" stays. Correct the comments, and in tooling.md the
   paragraph "Publishing is a workflow of its own" and every other place that says a commit
   "on `main`" is enough. Try the step by hand: a first parent of `origin/main` passes, and
   a commit of a merged branch fails.
2. **The move stops at the first command that fails** (defect). Pasted as a block, the
   uninstall runs after a failed install, and the move goes on after a failed copy. Join the
   four commands with `&&` in the README and gnome.md. In the test, run the documented
   chain's order in the same way, and show that when the install fails `master` is still
   installed (a branch the remote does not have is a failure that needs no runtime).
3. **The backup never lands inside an older one**: `cp -a` into an existing
   `~/hoard-backup` nests the copy. Use `cp -aT` with `--update=none-fail`, or a dated name, whichever
   stays one plain line; say why in gnome.md in a few words.
4. **Tag names** as the Android workflow admits them: drop `+` from the pattern, here and in
   tooling.md, so that one tag cannot publish `stable` and then fail to sign the APK.
5. **Documentation**: tooling.md near line 142 ("On `main`, a second workflow publishes that
   bundle") leaves out tags; the Flatpak section says that more than three tags pushed at
   once start nothing; the README says that `stable` exists once the first version is tagged.
6. **Test**: check `source <site> stable` after `stable` is published.

Then the orchestrator pushes, reads CI on the new head, and closes the slice.
