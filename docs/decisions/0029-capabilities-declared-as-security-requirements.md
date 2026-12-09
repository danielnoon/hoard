# 0029: Each operation declares its capability as its OpenAPI security requirement

- Date: 2026-12-08
- Status: Accepted

## Context

auth.md asks that every request become a principal at the boundary and that each
operation declare the capability it requires "in one uniform place". The `auth-principals`
slice built that place; the slices after it (`item-model`, `items-api`, `tus-uploads`
and the rest) add most of the operations, so the place has to be one they cannot forget.
Three ways were weighed:

- An extractor argument per handler (`_: Require<EditItems>`). Visible in the
  signature, but a handler without one is served unguarded, and only review notices.
  The OpenAPI document would not show it.
- Registering routes under a capability in `api::routes()`. Hard to forget there, but
  the document would show it only if the capability were also written in the
  annotation, that is twice.
- The operation's OpenAPI security requirement in its `#[utoipa::path]` annotation,
  which every handler already has. The router and the document already come from one
  route list, so a middleware can read each operation's requirement from it.

A second question was what a request over the local socket becomes. auth.md trusts it
as the library's owner, an admin. A principal with no user row would need special cases
for attribution (who added an item) and for the device's half of the two switches for
sensitive items.

## Decision

Owner's choices, 2026-12-08:

- Each operation declares `security(("device" = ["<capability>"]))`, with exactly one
  capability, or `security(())` when anyone may call it with no credential. The
  boundary middleware reads the requirements from the same route list that builds the
  router and the document; an operation that declares neither, or a capability this
  build does not know, is refused for everyone and, when it is registered in
  `api::routes()`, fails a unit test. The document
  shows every operation's capability to clients.
- The local socket is a real user, the **owner** (an admin who cannot be removed or
  demoted), on a real device, the **local device**, which holds no token and cannot be
  revoked. Both are written by migration 0002.

## Consequences

- Forgetting to declare a capability cannot serve an operation unguarded: it fails
  closed and a test names it.
- A capability is written as a string in the annotation, not checked by the compiler;
  the test that reads every operation's requirement catches a misspelling.
- An operation requires one capability. One that would need "this or that" (an admin
  acting on anyone's device, a user on their own) is two operations, as the device
  endpoints are.
- Requirements are looked up by the path the router matched, so the boundary needs
  axum's `matched-path` feature.
- The owner's and the local device's rows exist in every library, and code that lists
  users or devices sees them; the schema refuses removing either.
