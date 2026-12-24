# Slice: flatpak-remote

- Track: flatpak-channel, milestone M2
- Design areas: [tooling.md](../design/tooling.md#the-flatpak-remote),
  [gnome.md](../design/gnome.md#installing-and-updating),
  [dependencies.md](../design/dependencies.md#tooling)
- Issues taken: none
- Model: large. The hardest decision is a security check: that the signing key reaches
  only a job on `main`'s copy of the workflow, and that nothing the build made can act
  beside it.

## Goal

A push to `main` whose CI run passes republishes the app's `main` branch in a signed
Flatpak remote on GitHub Pages, without ever losing or moving back what the remote
already held.

## Acceptance checks

Shown on the pull request, by the new CI job `flatpak-remote`, on a plain runner,
against a web server on the runner and with a throwaway key made in the job:

- [ ] A first publication (no record, nothing at the address) makes a site with
  `repo/` and `hoard.flatpakrepo`; the summary and the commit verify against the key.
- [ ] A Flatpak client with a home of its own adds the remote from the `.flatpakrepo`,
  lists `dev.beaw.Hoard//main`, installs it (`--no-deps`), and after a second
  publication `flatpak update` moves it to the new commit.
- [ ] A second publication keeps the first commit as the new one's parent, and another
  branch already in the remote (a fixture's `stable`) keeps its commit.
- [ ] After eight publications the branch holds the last six commits and the remote
  still verifies.
- [ ] Each of these fails and leaves no site to deploy: the address serves an older
  state than the record; a branch in the record is missing; the summary's signature
  does not match the key; there is a record and nothing at the address; there is no
  record and something at the address; the key home holds no secret key, or two.
- [ ] The published folder holds no private key, no keyring and no `[remote` section in
  `repo/config`, and no output of the script prints key material.

Shown by the orchestrator:

- [ ] A pull request's run whose job names the `github-pages` environment is refused
  the key (a temporary commit, reverted, after the owner's steps).
- [ ] Every job of CI passes on the head commit, and GitHub accepts both workflow files.
- [ ] [tooling.md](../design/tooling.md#the-flatpak-remote) says what is built, holds
  the owner's exact steps, and its "to settle" list is gone.

Only after the pull request merges, and listed as not verified until then:

- [ ] The publishing workflow's run after the push to `main`; the published summary, its
  signature and the `.flatpakrepo`, fetched from the Pages address and checked against
  the key; a second publication that restores the first.

## Out of scope

- Tags, the `stable` branch, the README, a default branch in the `.flatpakrepo`, and the
  commands that move an install: `flatpak-stable`.
- Static deltas, an aarch64 build (#127), AppStream metainfo (#126).
- Replacing the key without a new remote: section "Starting the remote again" below is
  all there is.

## Plan

1. **`.github/scripts/flatpak-remote.sh`**, bash, `set -euo pipefail`, in the style of
   `changed-areas.sh`. It never calls GitHub. `GNUPGHOME` names a home that holds
   exactly one secret key; the script fails otherwise. Subcommands, each working on a
   site folder:
   - `restore <site> <url> <record>`: makes `<site>/repo` (`ostree init
     --mode=archive`). `<record>` is `branch=commit` pairs joined by `&`, or empty.
     Empty: requires that `<url>/repo/summary` answers 404 and stops there; any other
     answer fails. Not empty: pulls every ref with `ostree pull --mirror --depth=5`
     through a remote that verifies commits and summary against the key's exported
     public half, then removes that remote and its keyring. Then, for each pair, the
     branch's tip must be the recorded commit or have it in its history as pulled.
     When it does not, or the pull fails, it starts over from an empty repository
     after a wait, because Pages is served from a cache of ten minutes; it gives up
     and fails after `RESTORE_ATTEMPTS` (default 16) with `RESTORE_WAIT` seconds
     between (default 60). The tests set attempts to 1.
   - `source <site> <branch>`: prints the `main` commit the branch's tip was built
     from, or nothing when the branch does not exist. It is the tip's subject.
   - `add <site> <branch> <bundle> <sha>`: imports the bundle into a repository of its
     own in a temporary folder (`flatpak build-import-bundle`), commits it with
     `flatpak build-commit-from --untrusted --no-update-summary --subject=<sha>
     --timestamp=NOW --gpg-sign --gpg-homedir` onto
     `app/dev.beaw.Hoard/x86_64/<branch>`, then `flatpak build-update-repo` with the
     title, signed, `--prune --prune-depth=5`, and writes `hoard.flatpakrepo`. The
     source ref is `app/dev.beaw.Hoard/x86_64/master`; a bundle with another ref fails.
   - `record <site>`: prints the record of what the site holds, branches `main` and
     `stable` only.
2. **`hoard.flatpakrepo`**: `[Flatpak Repo]`, `Version=1`, `Title=Hoard`, `Url=<url>/repo/`,
   `Homepage=https://github.com/danielnoon/hoard`, `Comment=Development builds of
   Hoard`, `Description=A developer's own builds, published as they are made and with no
   promise that they work.`, `GPGKey=<base64 of gpg --export>`.
3. **`.github/scripts/test-flatpak-remote.sh`** covers the first list of acceptance
   checks. It makes the throwaway key in a temporary home, publishes the run's real
   bundle first, and makes the later builds as small fixtures (`flatpak build-export`
   and `build-bundle` of a folder with a `metadata` file). `python3 -m http.server`
   serves the folder; the test waits for the port to answer, not for a time. A stale
   address is a copy of the folder taken before a publication. The client's
   `HOME`/`XDG_DATA_HOME` are temporary.
4. **`.github/workflows/ci.yml`**: job `flatpak-remote`, `needs: [changes, flatpak]`, the
   same `if:` as `flatpak`, `ubuntu-latest`, installs the distribution's `flatpak` and
   `ostree` with `--no-install-recommends`, downloads the artifact `hoard-x86_64.flatpak`
   and runs the test. Added to `ci`'s `needs:`. The `flatpak` job does not change: the
   bundle it already uploads is what is published.
5. **`.github/workflows/publish-flatpak.yml`**, on `workflow_run` of `ci`, `completed`.
   `permissions: {}` at the top. One job, `publish`:
   - `if:` the finished run's conclusion is `success`, its event `push`, its
     `head_repository.full_name` this repository, its `path` `.github/workflows/ci.yml`
     and its `head_branch` `main`. The branch's name proves nothing by itself (a tag can
     be called `main`), so a step then asks GitHub's compare API that the run's
     `head_sha` is on `main`, and fails when it is not. That step comes before the key.
   - `concurrency: { group: flatpak-remote, queue: max }`, which keeps up to 100 waiting
     runs and drops none.
   - `environment: github-pages`, with `url` set to the page's address followed by `#`
     and the record. The permissions of tooling.md plus `deployments: read`.
   - Steps: checkout of `github.sha` (`main`'s own copy, `persist-credentials: false`);
     the distribution's packages; the compare step; the bundle from the finished run
     (`download-artifact` with `run-id` and `github-token`); the record, read from the
     newest deployment of `github-pages` that has a `success` status (none: empty; one
     without a readable record: fail); the key, imported from the secret
     `FLATPAK_GPG_KEY` through an `env:` on that one step, by `gpg --batch --import`
     from standard input, into a home under `RUNNER_TEMP`; `restore`; `source`, compared
     with the run's commit by the compare API: only `ahead`, or no source, goes on, and
     anything else ends the job green with a notice, publishing nothing, so a rerun of an
     old run cannot move the branch back; `add`; the key's home is removed (`if:
     always()`); `upload-pages-artifact`; `deploy-pages`.
   - Values of the event reach a script only through `env:`, never by `${{ }}` in `run:`.
   - When the job publishes nothing, the environment's `url` must not become a record that
     replaces the last one: it repeats the record it read.
6. **Documents.** tooling.md: the CI introduction (two workflows), the jobs table, path
   filters, and the Flatpak remote section as built: the bundle in place of a tar, the
   record in the deployment, `queue: max`, the first publication, the owner's steps
   below, and "Starting the remote again". What only a run on `main` can show is said to
   be unseen. gnome.md: only what became true. dependencies.md: the Pages actions are in
   a workflow; the runner's `flatpak` and `ostree`.

### The owner's steps (into tooling.md)

1. Settings, Pages, "Build and deployment", Source: **GitHub Actions**.
2. Settings, Environments, `github-pages` (New environment with that name when it is not
   listed). "Deployment branches and tags": **Selected branches and tags**, with one rule,
   the branch `main`, and no tag rule.
3. The key, in a terminal of the owner's, never through a session:

       export GNUPGHOME="$(mktemp -d)"
       gpg --batch --passphrase '' --quick-generate-key 'Hoard Flatpak remote' rsa4096 sign never
       gpg --armor --export-secret-keys > ~/hoard-flatpak-key.asc
       gh secret set FLATPAK_GPG_KEY --env github-pages --repo danielnoon/hoard < ~/hoard-flatpak-key.asc
       gpg --list-keys --with-colons | awk -F: '/^fpr/ {print $10; exit}'

   The last line prints the fingerprint, which is public. Move
   `~/hoard-flatpak-key.asc` to offline storage and delete it and the temporary home.

### Starting the remote again

For a new key or a remote that cannot be restored: Settings, Pages, unpublish the site,
and delete the `github-pages` deployments. The next publication then finds no record and
nothing at the address, and is a first one. Every install adds the remote again.

## Decisions made here

- The track's pull request holds `migration-copy` and this slice and merges before
  `flatpak-stable`, which gets a second pull request built on the publication seen
  (owner, 2026-12-24).
- CI may make a throwaway key inside a test job, to test the script; it signs nothing
  published and goes with the runner (owner, 2026-12-24).

## State

Approved by the owner, 2026-12-24. Steps 1 to 6 are built and committed: both scripts,
the `flatpak-remote` job, `publish-flatpak.yml` and the documents. The test script passes
in an `ubuntu:26.04` container with a made-up bundle in place of the real one. Not seen:
either workflow file on GitHub, and the test with the real bundle on the runner.

Departures from the plan: `add` takes the address, `add <site> <url> <branch> <bundle>
<sha>`, because it writes it into `hoard.flatpakrepo`; the Pages artifact is named with the
run's attempt, because `deploy-pages` refuses a run with two artifacts of one name.

Things read or seen on 2026-12-24 that the plan rests on: `ubuntu-latest` is Ubuntu 26.04,
whose flatpak is 1.16.6 (the owner's desktop has 1.18.6); the `flatpak` job's artifact is
named `hoard-x86_64.flatpak`, about 7 MB, kept 90 days; Pages answers with
`cache-control: max-age=600`; GitHub's documentation gives `queue: max` for a concurrency
group, not together with `cancel-in-progress: true`. No local Flatpak build and nothing
installed on the host: `ostree` is not on it. The test script runs in CI, or in a
container if one is at hand; it never uses the user's own Flatpak installation.

Seen by the orchestrator: CI run 51662456894 on 442283bd, every job passed, `flatpak-remote`
with the real bundle and every case of its test. Review run once, 2026-12-24 (Fable): no way
found to reach the key from anything but `main`'s workflow, or to publish a commit that is not
on `main`. Its findings are under Next step.

## Next step

The implementer fixes these, in the files the slice already changed:

1. **The record can lag behind the site**, and with a stale cache a publication is then built
   on an older site. Three changes in `publish-flatpak.yml`:
   - A run that publishes nothing writes `record` of the site it restored, not the record it
     read.
   - The record comes from the deployment whose `success` status is newest by time, not the one
     of the highest id. Read the last 100 deployments of `github-pages` with their statuses in
     one GraphQL call in place of one REST call each.
   - When a deployment other than this run's own is newer than that success and ended without
     one (failed or cancelled, perhaps after the site went live), nothing says what it
     published. The job then waits eleven minutes, longer than Pages' cache, before it
     restores, so what the address serves is the newest; `restore` already accepts a branch
     past the record. Say so in a comment and in tooling.md.
2. **The bundle is parsed while the key is readable.** A new subcommand `import <bundle>
   <build>` does what `add` does first (`build-import-bundle` and the check of the ref) and
   the workflow runs it before the key's step; `add` takes that repository in place of the
   bundle. `import`, `source` and `record` do not ask for `GNUPGHOME`.
3. `add` passes `--force` to `build-commit-from`, so a build whose content did not change
   still gets a commit that names its source. Test: the same bundle under another commit
   moves the branch and `source`.
4. Tests that prove what they say: "a bundle of another app" checks the message of the ref's
   check; a new case has commits signed by the right key and a summary signed by another, and
   fails when `gpg-verify-summary` is off. The catch-up case allows 60 seconds, not 30.
5. "Starting the remote again" in tooling.md, as commands that work: GitHub deletes only
   inactive deployments when there is more than one, and every run of the job makes one. Give
   the `gh api` commands that mark each `github-pages` deployment inactive and delete it, say
   that they have not been tried, and that it is not known whether the Pages API still answers
   after unpublishing.
6. The queue: up to 100 waiting runs, a further one is cancelled, and the order is not
   guaranteed; the check that a build is newer covers both. Comment and tooling.md.

Verify each new test by taking the behaviour away once and seeing it fail. Then the
orchestrator: CI, the refused pull request run (after the owner's steps), close out.
