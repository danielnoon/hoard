# 0099: CI publishes the Flatpak to a signed remote, with a `main` and a `stable` branch

- Date: 2026-12-24
- Status: Accepted

## Context

CI's Flatpak was a bundle uploaded as a run artifact
([decision 0009](0009-flatpak-built-in-ci.md)). A bundle has no remote to update from,
an artifact expires and needs a login, and the owner's own install came from a local
build whose origin is a folder on their machine (seen 2026-12-24: a `file://` remote,
no signature check). Nothing could update it. The owner asked whether their install
could update itself from what CI builds on `main`, was wary of making releases often,
and suggested tagging commits.

Read on 2026-12-24: Flatpak 1.18.6 verifies a remote only by GPG (a pull request for
ed25519 is open, flatpak/flatpak#5193); a remote added from a `.flatpakrepo` file with a
key requires signed commits and a signed summary; a GitHub Pages site holds at most
1 GB, and a deployment replaces the whole site; a secret of a GitHub environment reaches
only a job that names the environment, and the environment's rules decide which
branches and tags may; Bazzite's `uupd.timer` updates the user's Flatpaks daily on the
desktop images.

## Decision

Every choice below is the owner's, 2026-12-24.

- **CI publishes the Flatpak to a Flatpak remote** as well as uploading the bundle: an
  OSTree repository of static files on GitHub Pages, at the repository's default
  address, with a `.flatpakrepo` file beside it. Over a custom domain and over another
  host.
- **Two branches of the app.** `main` is republished on every push to `main`; `stable`
  is republished only when a tag `v*` is pushed. A tag alone does it: there is no
  GitHub Release and no release process. Over `stable` alone, over dated tags and over
  one moving tag. The owner's install follows `stable`.
- **The remote is signed with a key used for nothing else**, RSA 4096 with no
  passphrase and no expiry, made by the owner, who keeps a copy offline. Over a signing
  subkey with the primary kept offline, which has no confirmed run with Flatpak, and
  over an unsigned remote.
- **The key is a secret of a GitHub environment that admits only `main`**, read by one
  publishing job that runs no code from the build, on GitHub's plain runner. It is
  imported with `gpg --batch --import`, over a third-party action that would read the
  key. The owner chose an environment that admitted `v*` tags as well; the review of
  this record's pull request found that a tag can be put on any commit and brings
  that commit's workflow, so publishing became a workflow that GitHub starts when
  CI's run ends and always runs from `main`'s copy, and it publishes a tag's build
  only when the tagged commit is on `main`.
- **The site is deployed with GitHub's own Pages actions**
  (`actions/upload-pages-artifact`, `actions/deploy-pages`), over pushing to a
  `gh-pages` branch, which needs a token that writes to the repository and keeps every
  build in git's history.
- **A pull request's build is unchanged**: a bundle as a run artifact, never published.
- **A tag is the owner's gate.** They push one when the build is one they want on their
  desktop and the phone's app works with its server. No mechanism checks that.

## Consequences

- The repository is public, so the remote is: anyone can add it and install either
  branch. The `.flatpakrepo`'s text says the builds are a developer's, with no promise.
- An update can migrate a library with no way back. The server copies the database
  before it migrates ([decision 0100](0100-the-server-copies-the-database-before-it-migrates.md)),
  and the owner's install moves to the remote only after that has merged.
- The desktop can get ahead of the phone, which has no update channel until
  `android-release`. Only the tag stands between them; what happens when an app and a
  library differ in version stays an open question
  ([design/README.md](../design/README.md#open-questions)).
- A leaked key means a new key, and every install adds the remote again. The key is in
  GitHub's hands as well as the owner's, and behind `main`'s protection, no further:
  whoever can merge a changed publishing workflow can read it.
- Every deployment replaces the site, so each publishing run first restores the other
  branch as last published, and fails rather than publish a remote that lost one or
  moved one back. How it restores is the building slice's to settle.
- Unattended updates reach the owner's desktop the night after a tag (`uupd.timer`); an
  app left running in the background keeps the old build until it is quit.
- AppStream metainfo (issue #126) is still missing, so a software centre shows little
  of the app; `flatpak update` does not need it.
