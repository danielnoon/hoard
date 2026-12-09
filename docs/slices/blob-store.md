# Slice: blob-store

- Milestone: M1
- Design areas: [server.md](../design/server.md) (Library directory, Building on the
  server), [dependencies.md](../design/dependencies.md) (Hash)
- Model: medium, as the roadmap proposes; the hardest decision is the filesystem
  sequence that makes a write atomic, durable and safe when two writers store the same
  bytes at once. Run on: Opus 5.5 (planning), Sonnet 5.5 (implementation, the owner's choice)

## Goal

`hoard_server::blobs` stores blobs byte-exact under `b3:<hash>` in the library
directory, written atomically and durably, one file per hash, read back by byte range,
and is the only code that knows they are files on local disk.

## Acceptance checks

- [ ] A blob written through `BlobWriter` (tokio `AsyncWrite`, then `finish`) gets the
  ID `b3:` + BLAKE3 of its bytes in 64 lowercase hex, and reads back byte-identical:
  the empty blob, a small one, and several MiB written in uneven chunks (unit tests).
- [ ] Until `finish` returns, nothing is readable under the blob's ID; a writer dropped
  unfinished leaves no file behind (tests).
- [ ] Temporary files left by a crash, with or without the finished blob beside them,
  are removed when the store opens, and the finished blob is intact (test).
- [ ] Many writers of the same bytes at once all succeed with the same ID, leave one
  file and no temporary file, and a reader that had the blob open before a later
  writer finished still reads the right bytes (test that runs the writers concurrently,
  each finishing at the same moment through a barrier).
- [ ] Reading by range returns exactly those bytes: the start, the middle, to the end,
  an empty range; a range past the end or backwards is an error; an unknown ID is
  "not there" (tests).
- [ ] `adopt` moves a file in the library into the store under its hash and removes the
  source; adopting bytes already stored keeps the one file and removes the source
  (tests).
- [ ] `remove` deletes a blob and says whether it was there; a reader that opened it
  first still reads it to the end (tests).
- [ ] `BlobId` parses only `b3:` + 64 lowercase hex and prints the same text (tests).
- [ ] Opening the store creates `blobs/b3/00` to `blobs/b3/ff` and `blobs/tmp`, mode
  0700; a stored blob's file is mode 0400 (tests).
- [ ] `Server::open` opens the blob store after the library lock and before the socket,
  and `AppState` carries it (integration test over a `TestServer`).
- [ ] `server.md` describes the store, its layout, the write sequence and the seam, and
  what later slices must hold to; `dependencies.md` records blake3 1.8.9 in use.
- [ ] `cargo xtask check --for-main` passes; CI passes.

## Out of scope

- A `blobs` table, references to blobs, and deciding when a blob may be removed:
  `item-model` adds the table, `trash-purge` the removal rule (owner's choice below).
- Listing every blob, verifying stored bytes against their hash, and the reconcile job:
  `trash-purge`.
- Partial uploads and their directory: `tus-uploads`. Hashing and committing an upload:
  `ingest-commit`, which calls `adopt`.
- Serving bytes over HTTP and `From<io::Error>` for the API: `media-serving`.
- Derivatives' storage: `derivatives`.
- A second backend, and a trait for it (owner's choice below).

## Plan

1. Add `blake3 = "1.8.9"` to `hoard-server` and tokio's `fs` feature; `cargo deny`
   passes with no `deny.toml` change.
2. Test-first, `hoard_server::blobs`:
   - `BlobId`: `b3:<64 lowercase hex>`, `FromStr`, `Display`, from a BLAKE3 hash.
   - `BlobStore::open(library_root)`: creates `blobs/`, `blobs/b3/00..ff`, `blobs/tmp/`
     (0700, created once so a write never creates a directory), empties `blobs/tmp/`
     (safe: the library lock is held). Cheap to clone.
   - `BlobStore::writer()` → `BlobWriter`: a temporary file created exclusively in
     `blobs/tmp/`, hashed as it is written (`AsyncWrite`). `finish()`: flush, set mode
     0400, `fsync` the file; if the blob's path exists, delete the temporary file;
     otherwise rename it into place and `fsync` the shard directory. A writer dropped
     unfinished deletes its temporary file. Two writers that race past the existence
     check both rename identical bytes; the second replaces the first atomically, and a
     reader holding the first keeps its file.
   - `BlobStore::adopt(path)`: hashes a file, sets 0400, `fsync`s it and renames it
     into place the same way, or deletes it when the blob is already there; across
     filesystems it copies through a writer.
   - `BlobStore::read(id)` → `Option<BlobReader>` with `size()` and
     `range(Range<u64>)` → `AsyncRead`; `BlobStore::remove(id)` → `bool`, then
     `fsync` the shard directory.
   - All file work runs off the async threads (tokio's `fs` or `spawn_blocking`).
3. Wire it into `Server::open` (`StartError::Blobs`) and `AppState`; integration test.
4. Write server.md: the layout in "Library directory", a "Blob store" section (the
   sequence, the seam, what callers must hold to: write the file before committing a
   row that names it; removal is decided by `trash-purge` against the database), and
   the module in "Where code goes". dependencies.md's Hash row.
5. `cargo xtask check`, then `finish-slice`.

## Decisions made here

Owner's choices, 2026-12-08, each written into server.md or dependencies.md in step 4:

- blake3 1.8.9 with its default features (SIMD code built by `cc`), over 1.8.8, the
  `pure` feature and SHA-256 (dependencies.md).
- The store is files only; `item-model` adds the `blobs` table with what references
  it, over a table in this slice (server.md).
- Layout `blobs/b3/<first two hex digits>/<64 hex>`, temporary files in `blobs/tmp/`
  so a rename never crosses filesystems even if `blobs` is moved to another disk; over
  two levels of folders or one flat folder (server.md).
- The seam is a module, as `local_endpoint` is; a trait comes with a second backend
  (server.md).

## State

Plan approved by the owner on 2026-12-08, with implementation on Sonnet 5.5. Implementation starting.

## Next step

Step 1 of the plan.
