# Learnings from wtag (prior art)

Reviewed 2026-12-06 from the wtag server and client repositories. This is a list of
patterns to keep and patterns to avoid. It deliberately records no implementation
details: nothing here should be ported, only the lessons.

## Keep

**Product shape**

- Self-hosted, small trusted group, invite-only. No open registration ever existed and
  it was never missed.
- The client is not tied to one server: you point it at any instance.
- Sensitive items are hidden by default and only appear when explicitly asked for.
- "Untagged" is a first-class thing you can find, so the backlog of unorganized items is
  always one query away.

**Ingest**

- Items are identified by a content hash, which gives duplicate rejection at ingest and
  an identity that survives renames.
- Small derivatives (thumbnails) are produced up front and are regenerable on demand.
- Bulk add with sidecar files that carry tags for the media they sit next to.
- Bulk add shows progress, a time estimate, and can be cancelled.

**Tagging ergonomics** (the best part of wtag)

- Fuzzy autocomplete against the existing vocabulary; a tag that does not exist yet is
  created by using it.
- Every edit saves itself. There is no save button.
- Keyboard-driven previous/next while the tag editor stays open, so tagging a backlog is
  a rhythm, not a series of dialogs.
- Full-screen view is reachable from the editor and shares its position in the list.

**Search**

- A terse text syntax with a negation prefix. Fast to type, easy to learn.

**Access control**

- Operations check a named capability; roles are just bundles of capabilities.
- An invite is single-use and carries the role the new account will get.

**Engineering**

- Input validated at the API boundary.
- Virtualized grid with incremental loading.
- Tests and CI existed from early on.

## Avoid

**Deployment**

- Self-hosting required an external cloud object store and a separate database server.
  The README itself wished for a single binary. → One binary, embedded database, local
  disk by default, storage behind a seam so other backends are possible later.
- First-run bootstrap was an unauthenticated endpoint: whoever called it first became
  owner, and the docs told you to keep the URL secret until you had. → The bootstrap
  secret must travel out of band (server console, CLI, or the local desktop app).

**Media handling**

- Ingest was lossy. Everything was converted to one format, the original bytes and
  embedded metadata were thrown away, and the identity hash was taken from the
  converted output. → Originals are stored byte-exact and hashed as received;
  everything derived is a disposable cache.
- Images only, baked into naming and the data model everywhere. → The core noun is a
  media item with a kind, from day one.
- Media bytes were publicly readable by URL; permissions only guarded metadata. →
  Every byte served goes through the same authorization as the metadata.
- Uploads were fully buffered in memory and processed inside the request; the client
  sent files strictly one at a time. → Streamed, resumable uploads; derivative work
  goes to a background job queue.
- One thumbnail size in a heavyweight format. → A small ladder of sizes in an
  efficient format.

**Data model**

- Tags were bare strings copied onto each item, with a separate tag list that nothing
  kept in step. No rename, merge, or delete. → Tags are entities; items reference them.
- Flat tags only: no hierarchy, no namespaces, no typed metadata.
- System state was encoded as magic tags living in the user's own namespace (untagged,
  sensitive, auto-tagged). → System state is real fields, never sentinel values.
- Each edit replaced the item's whole tag set, so two editors silently clobbered each
  other. → Edits are add/remove operations.
- Deletion was immediate and permanent, and the storage-side delete was fire-and-forget,
  so database and storage could drift apart. → Trash with undo; storage cleanup is a
  reconciled background task.
- A "deduplicate" maintenance operation existed to clean up after a race that a
  uniqueness constraint should have made impossible.

**Search and browse**

- Only "any of these" plus "none of these". No AND, no grouping, no searching anything
  but tags.
- Query parsing was ad hoc and lived in the HTTP layer. → One query language with a
  real grammar and AST, shared by every client and the server.
- Sort keys went from the client to the database unvalidated.
- Offset pagination with huge pages. → Small ranges fetched by position only where the
  grid needs them ([decision 0014](decisions/0014-grid-fetched-by-position.md));
  cursors for other lists.
- Previous/next only worked across items already loaded into the grid.
- No selection and no bulk operations: tagging was strictly one item at a time.
- Search state was not addressable: no deep links, no back-button, no saved searches.

**Auth**

- Sessions never expired and could not be revoked, though a revocation hook was
  sketched and never wired up.
- Login errors revealed whether an account existed.
- Invite codes were not reliably consumed.
- No user management after signup: no listing, removing, or changing roles.
- Five fixed roles, more than a handful of trusted users needed.
- The credential was handed through every layer and each operation re-verified it by
  hand. Checks were easy to forget and had drifted inconsistent (viewers could not list
  tags). → Authenticate once at the boundary into a principal; declare the required
  capability per operation in one uniform place.

**API**

- A second API version was started, half-built, and abandoned while the client stayed
  on the first. Two surfaces, one maintained. → Do not version until a consumer needs
  it; finish migrations or do not start them.
- Whole-library maintenance tasks ran as synchronous HTTP requests.
- Status codes did not mean what they said, and errors were swallowed into generic
  failures.
- Client and server each hand-wrote the same models, and they drifted (even the
  health-check string disagreed). → One schema is the source of truth; clients are
  generated from it or share the code.

**Client**

- A wrapped web UI stood in for "the app" on every platform and felt native on none.
- One page component owned the grid, upload orchestration, sorting, and session state;
  dialogs coordinated through callbacks passed into each other. → Explicit view-models
  with state owned outside the widgets.
- Auth and error plumbing was copy-pasted at every call site; failed requests returned
  nothing and callers carried on regardless.
- Test-only reset hooks lived in production service code, and most tests were untouched
  scaffolding.
