# 0070: CI pulls nothing from Docker Hub

- Date: 2026-12-16
- Status: Accepted

## Context

On 2026-12-16, run 49898431573 of pull request #229 lost two jobs to Docker Hub's limit
on pulls made without a login (issue #257). In `deny`, EmbarkStudios/cargo-deny-action
builds its image `FROM` a Rust image on Docker Hub, and got a 429. In `check`, the pull
of the job's `ubuntu:26.10` container failed. The limit is counted per IP address, and
GitHub's hosted runners share theirs, so other people's jobs spend it. A container
job's image is pulled before any step runs, so a cache cannot help.

## Decision

No CI job pulls from Docker Hub without a login (owner's choices, 2026-12-16):

- The check job pulls the same image, by the same digest, through `mirror.gcr.io`,
  Google's mirror of Docker Hub. AWS ECR Public's mirror served the same digest too.
- The `deny` job drops cargo-deny's action. One step downloads cargo-deny's release
  binary, which is the file the action's image downloads, and checks it against the
  sha256 published with it. It takes the version from `CARGO_DENY_VERSION` in
  `xtask/src/check.rs`, so the check command and CI share one pin (issue #27).
- Logging in to Docker Hub was not chosen. It needs a token kept as a repository secret,
  and pull requests from forks get no secrets.

## Consequences

- Dependabot no longer bumps cargo-deny through the action. The hygiene pass checks the
  constant against upstream, as it already did.
- `mirror.gcr.io` is a cache of popular images, and Google states no guarantee for it.
  If it stops serving the image, the check job fails at the pull, and the next choice
  is ECR Public's mirror under the same digest.
- The `deny` job trusts the GitHub release and its sha256 file, which come from the same
  place. That is no less than the action trusted, which checked nothing.
