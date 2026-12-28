# 0107: The repository's rules bind the owner too, and a release tag stays

- Date: 2026-12-28
- Status: Accepted

## Context

Both signing keys rest on `main`'s protection: whoever can put a workflow on `main` can read
them ([decision 0102](0102-ci-signs-the-android-release-on-a-tag.md)). Read through GitHub's
API on 2026-12-28, that protection did not bind administrators, though the design said it
did; both environments with a key let an administrator bypass their rules; and nothing kept
a `v*` tag from being moved or deleted. The owner is the only collaborator, and sessions
work through the owner's login.

## Decision

Each choice below is the owner's, 2026-12-28.

- **`main`'s protection binds administrators**, over leaving the owner's login free to push
  past the pull request and CI.
- **Neither environment lets an administrator bypass its rules.**
- **Signing the Android release waits for no approval**, against the recommendation, which
  was one click by the owner for each release. The pushed tag stays the only thing that asks
  for a signature, as decision 0102 has it.
- **A `v*` tag can be neither moved nor deleted, by anybody.** Over blocking the move alone,
  since deleting a tag and pushing it again moves it in two steps.

## Consequences

- A mistyped or failed release tag stays, and the release takes the next number. This
  replaces the last consequence of
  [decision 0103](0103-the-version-shown-comes-from-the-release-tag.md), "deleted and pushed
  again".
- The signing and publishing workflows now refuse a tag whose build does not carry its
  version ([tooling.md](../design/tooling.md#what-a-release-must-pass)). This replaces the
  consequence of decision 0103 that a tag on an old tip of `main` "would still ship 0.0.0".
- In an emergency the owner has to lift a rule first, which an administrator still can.
- A workflow change merged to `main` can still read the Android key with no further step.
  The review of a pull request that touches `.github/` is what stands before it.
