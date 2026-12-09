# Slice: core-calls

- Track: organising, milestone M2. Not a roadmap line of its own: run-track step 4 and
  the roadmap's rule that a track merging after `core-api-client` adds the core's call
  for each endpoint it built, and its command in the developer client, in the track's
  pull request. Done before `sorting` so the check passes while `sorting` is built.
- Design areas: [core.md](../design/core.md) (the API client, `hoard-dev`),
  [server.md](../design/server.md) (Tags, Collections, Fields, Search, Items)
- Model: medium (Sonnet). Every call and command follows a pattern already on main
  (`crates/hoard-core/src/api/calls.rs`, `crates/hoard-dev/src/main.rs`); nothing new is
  decided.

## Goal

`ApiClient` calls every operation this track added, and `hoard-dev` has a command for
each, so `crates/hoard-core/tests/operations_cover_the_api.rs` passes.

## Acceptance checks

- [ ] `cargo test -p hoard-core --test operations_cover_the_api` passes, with each of these
      in `OPERATIONS`: `list_tags`, `make_tag`, `get_tag`, `change_tag`, `delete_tag`,
      `list_tag_items`, `change_item_tags`, `list_collections`, `make_collection`,
      `get_collection`, `change_collection`, `delete_collection`, `list_collection_items`,
      `change_collection_items`, `list_fields`, `define_field`, `change_field`,
      `delete_field`, `change_item_fields`, `search`.
- [ ] Each new call is exercised against a real server in the core's tests, as the
      existing calls are in `crates/hoard-core/tests/api_client.rs`: at least one test per
      area (tags, collections, fields, search, an item's tags and fields), including one
      error answered as its `ApiError` (for example `name_taken`, and `invalid_query`
      with its `mistakes`).
- [ ] `hoard-dev` has a command for each call, following the naming and argument style
      of its existing commands; `hoard-dev --help` lists them.
- [ ] `cargo xtask check` passes.

## Out of scope

- View-models over these calls (`vm-library`, M3's tag manager and collections).
- Any change to the server or `hoard-api`, beyond what a call cannot be written without;
  such a change is a question for the orchestrator.
- The sort form: `sorting` changes the grid calls next.

## Plan

1. `crates/hoard-core/src/api/calls.rs`: one `ApiClient` method per operation, named as
   the existing ones are (a noun for a read, a verb phrase for a change), taking and
   answering `hoard-api`'s types; paths and query strings as `server.md` gives them.
   `GridPlace` gains `Tag(TagId)` and `Collection(CollectionId)` if the grid call is the
   cleanest way to reach `list_tag_items` and `list_collection_items`; otherwise methods
   of their own. Add every operationId to `OPERATIONS`.
2. `crates/hoard-dev/src/main.rs`: a command per call, in the existing style; JSON bodies
   where a change has many optional parts may be read from a flag the way existing
   commands take them.
3. Tests in `crates/hoard-core/tests/` against a real server, following
   `api_client.rs` and its `support`.
4. `docs/design/core.md`: where it lists what the API client covers or what `hoard-dev`
   does, bring it to the code.

## Decisions made here

None.

## State

Built by the implementer, 2026-12-09: the 20 calls and `OPERATIONS`, `ClientError::Refused`
carrying `mistakes`, the `hoard-dev` commands, `tests/api_organising.rs`, `core.md`.
`cargo xtask check` passed (one run failed once in `sharing.rs`'s
`a_port_in_use_is_the_failure_until_a_success_clears_it`, which passed alone and on rerun).

Checking (orchestrator), 2026-12-09: the orchestrator's own `cargo xtask check` passed
(839 tests, none failed; `api_organising` 4, `operations_cover_the_api` 2);
`hoard-dev --help` lists the 20 commands; every changed file is named by the plan. Review
(large model): five defects back to the implementer:

1. `hoard-dev` loses `mistakes` outside `search`: `collection-make --query 'nokey:x'`,
   `collection-change` with a bad `query`, and `collection-items` on a smart collection
   whose query has mistakes print only "refused with 400 (InvalidQuery)"; the
   `ClientError::Refused` Display (`api/mod.rs` ~90) drops them.
2. `field-define`'s help says `yes_no`; clap takes only `yes-no`.
3. `calls.rs` ~258: `tag_items`'s doc says "or any tag beneath it"; it is the tag itself.
4. `core.md` 43-45 says `tag_items` and `collection_items` each take their own query
   type; `tag_items` takes `GridQuery`.
5. `hoard-dev search '-is:inbox'` fails (`unexpected argument '-i'`): the query argument
   must accept a leading `-`.

## Next step

The implementer fixes the five defects under State, a test where one fits (1 and 5),
runs `cargo xtask check` and reports.
