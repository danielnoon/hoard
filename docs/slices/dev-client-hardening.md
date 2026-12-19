# Slice: dev-client-hardening

- Track: backlog-core, Backlog
- Design areas: [core.md](../design/core.md) ("What lives in the core": the developer
  client; "Platform seams": the developer client's token file),
  [tooling.md](../design/tooling.md) ("Tests and time")
- Issues taken: #70, #71, #89, #290 (#290 added by the owner, 2026-12-18).
- Model: medium. The hardest decision left is the cross-process lock of the token file
  (plan step 4), which uses `std::fs::File::lock` (stable since Rust 1.89; the
  workspace pins 1.100.1), so no dependency and no design choice remain.

## Goal

The developer client no longer panics on a value this build does not know, needs no
token file for socket commands, keeps its token file safe across processes, symlinks
and modes, and can add a tag whose name is all digits; the core's tests show a sharing
change taking effect, clean up their socket, stop including another crate's source by
path, send awkward characters through a search, and wait for what they check in the
`hoard-dev events` test.

## Acceptance checks

- [ ] #70 Unknown: an answer holding a value this build reads as `Unknown` (a `Role`,
  `Order` or `ErrorCode`) makes `hoard-dev` fail cleanly, exit 1, with "the answer holds
  a value this build does not know" and no panic: `value()` and every `json!` /
  `to_value` / `to_string_pretty` that may meet one return `Failure` instead of
  `expect`. Unit test: `value(&Role::Unknown)` is a `Failure`, not a panic.
- [ ] #70 socket: `hoard-dev --socket <path> info` with neither `HOME` nor
  `XDG_CONFIG_HOME` set does not ask for `--store` (the store is made only when a
  command needs one). Unit test on the function that picks the store.
- [ ] #70 XDG: a relative `XDG_CONFIG_HOME` is ignored (falls back to `HOME`), as the
  XDG spec says. Unit test of `default_path` with the environment passed in, not set
  process-wide.
- [ ] #70 token file (`hoard-dev/src/store.rs`): each read-modify-write holds an
  exclusive `File::lock` on a sidecar `tokens.json.lock` (made 0600), so two processes
  cannot lose a write (test: two threads, each with its own `FileSecretStore` on the
  same path, set 50 keys each; all 100 are there); a symlinked `tokens.json` stays a
  symlink and its target is written (the path is resolved with `fs::canonicalize` when
  it exists); a leftover temporary file of any mode is replaced by one of mode 0600
  (`set_permissions` after open). Tests for each.
- [ ] #70 poison: `MemorySecretStore`, `FileSecretStore` and their `Debug` keep working
  after a thread panicked holding the lock (`PoisonError::into_inner`). Unit test.
- [ ] #71 sharing: `tests/api_client.rs` turns sharing off and on through the client and
  reads each change back from the server.
- [ ] #71 socket test: `tests/reqwest_release.rs` removes a stale socket directory
  before it binds, and removes it at the end whether the test passes or not (a guard
  that removes on drop).
- [ ] #71 scratch: `hoard-server` exports `scratch` as a public, doc-hidden module, and
  `crates/hoard-core/tests/support/mod.rs` uses `hoard_server::scratch` instead of the
  `#[path]` include (owner, 2026-12-18, over a new testing crate).
- [ ] #89 tags: `hoard-dev item-tags` takes `--add <id>` (IDs only) and
  `--add-name <name>` (a tag by name or alias, made when missing), so a tag named
  `1984` can be added; `commit` and `add` likewise take `--tag <id>` and
  `--tag-name <name>`; the help says so (owner, 2026-12-18, over a `name:` prefix).
  Unit test of the parsing.
- [ ] #89 search: `tests/api_organising.rs` searches for items whose titles hold `&`,
  `#`, `+`, `%`, `/` and non-ASCII text and finds each; the mistakes path's printed
  failure holds the status and the code (unit test of the failure's text).
- [ ] #290: `hoard-dev`'s `events_stops_cleanly_when_the_stop_comes_and_prints_one_compact_line`
  no longer assumes no line arrives between the stop and its effect: it checks the
  first two lines and that the last is `{"stopped":true}`, or holds the next attempt;
  passes 30 runs of `cargo test -j 2 -p hoard-dev` in a row.
- [ ] Design: core.md says what changed for the developer client (the token file's
  lock, `--add-name`, the store made only when needed, unknown values).
- [ ] `cargo test -j 2 -p hoard-dev`, `-p hoard-core --test api_client --test
  reqwest_release --test api_organising`, the `secrets` unit tests and
  `-p hoard-server --lib scratch` pass locally; CI green.

## Out of scope

- Gating `hoard-dev` and `ReqwestHttpClient::unix_socket` for a Windows build (#70's
  last bullet): with #33, the Windows build; a comment is added there.
- Tying each `OPERATIONS` entry to its method and path (#71): a new issue (the owner
  left it out, 2026-12-18).
- `runtime::tests::dropping_the_future_aborts_the_task` (#71): already waits for
  signals, nothing to do.

## Plan

Each step test-first where a test can show it.

1. **Unknown values** (`crates/hoard-dev/src/main.rs`). `value()` maps a
   `serde_json::to_value` error to a failure whose message is "the answer holds a
   value this build does not know: <serde's error>". Every `json!` that interpolates
   an answer's value goes through `value()` instead (check each of the 20 `json!`
   uses; those holding only strings and numbers this code made need nothing).
   `print_output`'s `expect` stays only if its input can no longer hold an unknown
   value. Unit test: `value(&hoard_api::Role::Unknown)` is `Err`, and so is a struct
   holding one.
2. **The store only when needed** (`execute`, `Context`). `Context` holds the store's
   path as `Option<PathBuf>` (from `--store` or `default_path`) and makes the
   `FileSecretStore` on first use through `fn secrets(&self) -> Result<Arc<..>,
   Failure>`, which fails with today's message when there is no path. Socket commands
   never call it. Unit test: a `Context` with a socket and no store path answers
   `clients()`.
3. **XDG** (`store.rs`): `default_path` wraps `fn path_from(xdg: Option<OsString>,
   home: Option<OsString>) -> Option<PathBuf>`, which ignores an empty or relative
   `XDG_CONFIG_HOME` (and an empty or relative `HOME`); unit-test `path_from`.
4. **The token file** (`store.rs`):
   - `get`, `set` and `remove` each open (creating, mode 0600) `<path>.lock` beside the
     file and hold `std::fs::File::lock()` (exclusive; stable since Rust 1.89, the
     workspace pins 1.100.1) for the read-modify-write, released on drop.
   - The path is resolved with `fs::canonicalize` when the file exists, so a symlinked
     `tokens.json` is written through to its target, the temporary file beside the
     target; a missing file keeps the given path.
   - After opening the temporary file, `set_permissions(0o600)` on it, so a leftover of
     another mode is made private.
   - Tests in `store.rs`: two threads, each with its own `FileSecretStore` on one path,
     each `set` 50 distinct keys: all 100 read back; a symlinked store stays a symlink
     and its target holds the new key; a leftover temporary file of mode 0644 at the
     temporary name ends 0600 or gone after a `set`.
5. **Poisoned locks** (`hoard-core/src/secrets.rs` `MemorySecretStore`, and
   `store.rs`): `lock().unwrap_or_else(PoisonError::into_inner)` everywhere, `Debug`
   included. Unit test: poison from a thread that panics holding it; then `get`,
   `set` and `{:?}` work.
6. **Sharing through the client** (`crates/hoard-core/tests/api_client.rs`):
   `change_sharing(false)` answers `!on` and a fresh read says off; turned back on, the
   same.
7. **The socket test** (`tests/reqwest_release.rs`): `let _ = remove_dir_all(&dir)`
   before creating it and binding; a guard struct removes the directory on drop, so a
   failing assertion cleans up too.
8. **Scratch** (`hoard-server/src/lib.rs`): `#[doc(hidden)] pub mod scratch;`;
   `crates/hoard-core/tests/support/mod.rs` replaces the `#[path]` include with
   `pub use hoard_server::scratch;`. Check a test file that uses it builds
   (`cargo test -j 2 -p hoard-core --test grid --no-run`).
9. **Tags by name**: `item-tags`' `--add` takes IDs (`Vec<i64>`), a new `--add-name`
   names (`TagChoice::Name`). `commit` and `add`, whose `--tag <name or id>` has the
   same ambiguity, get the same split: `--tag <id>` and `--tag-name <name>`.
   `tag_choice` goes. The help texts and core.md's lines for `commit` and `add` say
   each. Unit test with clap's `try_parse_from`: `item-tags --add 1984 --add-name 1984`
   gives one ID and one name, and likewise `add --tag 1 --tag-name 1984`.
10. **Search through the query string** (`tests/api_organising.rs`): items titled
    `a&b`, `c#d`, `e+f`, `g%h`, `i/j` and `ünï`, each found by a search for its title
    (the query form the file already uses) and only that one. A unit test in
    `main.rs`: a search refused with mistakes prints a failure holding `400` and
    `invalid_query` (build the `ClientError::Refused` by hand and format the failure).
11. **#290** (`main.rs` tests): `events_stops_cleanly...` checks that `lines[0]` is
    connecting, `lines[1]` starts with retrying, the last line is `{"stopped":true}`
    and every line before it is a connection line, instead of `lines.len() == 3`. Run
    `cargo test -j 2 -p hoard-dev` 30 times in a row and report the passes.
12. **Design**: core.md's developer-client lines (the token file's lock and modes, the
    store made only when needed, `--add-name`, unknown values) were updated with this
    plan; correct them where the code differs.

## Decisions made here

- `hoard-dev` fails cleanly on an unknown value, rather than hoard-api printing
  "unknown" (owner, 2026-12-18; core.md).
- `hoard-server` exports `scratch` for the core's tests (owner, 2026-12-18).
- `--add-name` for a tag by name (owner, 2026-12-18; core.md).
- #290 taken; the OPERATIONS path check left out (owner, 2026-12-18).

## State

Built, all steps 1-12; awaiting the orchestrator's review. Commits on the branch.

- Review (large model, one pass) done; fixes below. Not verified: these fixes are not
  reviewed again; the lock was tested between threads with separate stores, not two
  processes.

## Next step

The implementer makes these fixes, test-first, then reports:

1. **#290's real cause** (`main.rs`, `events_until_retrying` and the test): `events()`
   starts the stream before it subscribes, and a subscriber's first update is the
   latest state, so under load the first line can already be `retrying` (the reviewer
   reproduced it: 1 failure in 150 runs of the binary with `--test-threads 4`). The
   test accepts a first line that is either connecting or retrying, requires at least
   one retrying line before the final `{"stopped":true}`, and that every line before
   it is a connection line. Then run the whole `hoard-dev` test binary 150 times with
   `--test-threads 4` (`cargo test -j 2 -p hoard-dev --no-run`, then loop the binary)
   and report the passes.
2. **A dangling symlinked token file** (`store.rs`, `resolved()`): when
   `symlink_metadata(path)` is a symlink and `canonicalize` fails with `NotFound`,
   resolve it with `fs::read_link`, relative to the link's parent, and use that target
   (the lock and temporary file beside it); any other `canonicalize` error is the
   store's failure. Test: a symlink to a missing target; after `set`, the link is still
   a symlink and the target holds the key. core.md's sentence on symlinks says a
   dangling one is written through too.
3. **`Debug for FileSecretStore`**: lists the keys without the cross-process lock or
   creating anything (read the resolved file directly; a failed read lists none).
