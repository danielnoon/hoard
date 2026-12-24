# 0101: The Flatpak remote is restored from its address, against a record in the deployment

- Date: 2026-12-24
- Status: Accepted

## Context

A Pages deployment replaces the whole site, so each publication starts from the last one,
and [decision 0099](0099-ci-publishes-the-flatpak-to-a-signed-remote.md) left how to the
slice that builds it. Pages is served from a cache of ten minutes, so the address can
answer with an older remote. A run's artifacts expire after 90 days at most, and the job
may not write to the repository. The publishing workflow exists for GitHub only once it is
on `main`.

## Decision

The owner approved each of these on 2026-12-24.

- **The remote is pulled from its own address and checked against a record** of each
  branch's commit. The record is the address of the job's `github-pages` deployment, after
  a `#`. Over an artifact of the last run, which expires, and over a list in the site,
  which the same cache serves.
- **A first publication needs no switch**: it is one with no record and nothing at the
  address.
- **The published build is the bundle CI already uploads**, over a second artifact with
  the build's whole repository, which 0099's design had. The bundle is read before the key
  is on the runner.
- **CI makes a throwaway key in a test job** to test the script against a local web
  server. It signs nothing published and goes with the runner. The real key is still the
  owner's alone.
- **The track merges in two pull requests**: this much first, and `stable` after the first
  publication of `main` has been seen.

## Consequences

- Deleting the `github-pages` deployments deletes the record. With the site still up, the
  next publication then fails; tooling.md has the steps that start the remote again.
- A deployment that fails after its site went live leaves the record behind the site, so
  the next job waits eleven minutes before it restores. If that was the very first
  publication, there is a site and no record, and the remote is started again.
- Nothing else may deploy to the `github-pages` environment: its address would be read as
  the record, and publishing would stop.
