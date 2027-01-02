# Server

`hoard-server` is one Rust binary. It needs no external services. Library choices and
their reasons are in [dependencies.md](dependencies.md). How its code is laid out and how
a slice adds to it: [building on the server](#building-on-the-server).

## Command line

| Command | Does |
|---|---|
| `hoard-server serve --library <dir> [--socket <path>] [--local-only] [--port <port>] [--stop-when-stdin-closes]` | Opens the library, creating the directory if it is missing, opens its [database](#database-access) and applies any pending migrations, [copying](#migrations) a database that already holds a library first, opens its [blob store](#blob-store), recovers the [jobs](#jobs) a crash cut off and enqueues reconciling the blob store, opens its [uploads](#uploads), sweeping the expired and pruning old [pairing codes](auth.md#pairing), and serves it on the [local socket](#listening) and on the [network listener](#listening), on every IPv4 interface at `--port` (4673 unless told), and works its jobs until SIGTERM or SIGINT, on Windows Ctrl-C or Ctrl-Break, or, with `--stop-when-stdin-closes`, until its standard input closes (owner, 2026-12-28, on every system: how the [Windows app](windows.md#starting-and-watching-the-server) stops it). With `--local-only` the network listener starts closed, for an admin to open through the API. Then it stops accepting connections, on both, and taking jobs, ends every open [event stream](#events) and its connection, gives the requests, in-flight commits, [deletes of an item for good](#trash) and jobs in progress up to ten seconds (`DRAIN_DEADLINE`) to finish and drops any still open, connections included, gives a [step](#jobs) a dropped job began up to three seconds more (`STEP_GRACE`), queues the dropped jobs again, removes the socket, releases the library and exits with status 0. A library already in use, a database it cannot open or migrate (one written by a newer Hoard among them), a blob store it cannot open, a socket it cannot create, or a port it cannot listen on, in use or refused (the message names the port), is an error on standard error and a non-zero exit. The exit status says why, for the app that supervises the server to put into words (`hoard_api::serve::ServeFailure`, `StartError::failure`): 3 when another server holds the library; 4 when the library's directory, or anything the server makes in it (the lock file, the database, its copy before migrating, the blob store, `derivatives/`, `uploads/`), cannot be created or written (permission denied, a read-only file system, SQLite unable to write the database, or SQLite unable to open it while the permissions of its directory or of its `-wal`, `-shm` or database file stop it being written); 5 when its database was written by a newer Hoard; 1 for any other failure to start |
| `hoard-server invite --library <dir> [--socket <path>] --name <name> --role <viewer\|editor\|admin>` | Asks the `serve` running on the library, over its local socket (`server.sock` in the library directory, or on Windows the library's [pipe](#on-windows), unless `--socket`), as the owner, to make an invite for a new user, and prints the link on standard output and when it can be used on standard error. With no server answering on the socket (`NotFound` or `ConnectionRefused`) it says so and exits non-zero; any other socket error (such as permission denied or a path too long) or a server that does not answer within ten seconds (`invite::TIMEOUT`) prints that error; with the network listener closed (`--local-only`), or open but with no address to report, it prints the API's message saying which; a name another user has, or any other refusal, is the API's message. It is a client of `POST /api/invites` (`hoard_server::invite`), not a second way into the database |
| `hoard-server openapi` | Prints the API's [OpenAPI document](#openapi-document) |

The log goes to standard error, one line per event, which the app that supervises the
server keeps. The server logs starting (with the library, its ID, the socket, the
network listener's addresses, `on` when it has none to report or `off`, and the version),
opening and closing the network
listener, the beginning and the end of a [database upgrade](#migrations), stopping and
failures; per-request logging comes with the first slice that needs it.

## Library directory

Everything a library consists of lives under one directory. The server creates the
directory if it is missing, readable only by its user (mode 0700); an existing one keeps
its mode.

- `server.lock`, held with an exclusive lock while a server has the library open, so one
  library has at most one server. A second server says the library is in use and exits.
  The file stays; only the lock matters.
- `server.sock`, the [local socket](#listening), while the server runs.
- `hoard.db`, the [database](#database-access), with SQLite's `hoard.db-wal` and
  `hoard.db-shm` beside it while the server runs.
- `backups/`, mode 0700, made by the first [migration](#migrations) of a database that
  already holds a library: the copies of the database made before migrating,
  `hoard-<NNNN>.db`.
- `blobs/`, the [blob store](#blob-store): files, byte-exact, addressed by
  `b3:<hash>` (BLAKE3, with the algorithm in the ID so another can be added), and
  `blobs/held/`, where [reconcile](#jobs) keeps for 30 days a file that no row names.
- `derivatives/`, mode 0700, made when the library opens (`hoard_server::thumbnails`):
  `thumbnails/<2 hex>/<64 hex>-256.avif` and `-512.avif`, named by the blob of the
  version they stand for ([Derivatives](#derivatives)), in 256 folders as the blob
  store's, and `tmp/`, where a write is staged and which
  opening empties. Disposable; can be deleted and regenerated.
- `uploads/`, mode 0700, made when the library opens: one file per [upload](#uploads),
  named by its ID, holding the bytes that have arrived. A finished upload stays until it
  expires; the commit adopts its file into the blob store.
- Temporary files.

Blob storage sits behind a [seam](#the-seam) so another backend is possible later. Local
disk is the only one built.

Moving a library to another machine goes through [export](#export), not by copying this
directory.

## Database access

SQLite, compiled into the server with FTS5 (rusqlite's `bundled` feature,
[dependencies.md](dependencies.md#server)). One dedicated writer and a pool of readers,
matching SQLite's single-writer model; the pool and the migration runner are Hoard's own
code in `hoard_server::db`
([decision 0028](../decisions/0028-own-pool-and-migration-runner.md)).

- Every connection is in WAL mode with `synchronous` FULL, so a committed write survives
  a power cut and not only a crash (owner's choice, 2026-12-08), foreign keys on, and a
  busy timeout of five seconds, and has Hoard's SQL functions `hoard_fold`,
  `hoard_fold_value`, `hoard_sort_key` and `hoard_shuffle` ([Search](#search)),
  `hoard_base` ([Tags](#tags)), and
  `hoard_name`, `hoard_key` and `hoard_blank`, which migration `0013-names-normalized` calls: the
  migration runner adds them before it migrates, so a bare connection can be migrated.
- `Database::write(f)` runs `f` with an immediate transaction on the one writer,
  commits it when `f` returns `Ok` and rolls it back when `f` returns `Err`. Writes run
  one at a time, in the order they asked.
- `Database::read(f)` runs `f` on one of the readers, as many as the machine has cores
  between 2 and 8. Readers are `query_only`, so a write there is an error. A read runs
  in a transaction, so it sees the database as of its first query, whatever a write
  does meanwhile.
- `Database::inserts(table)` is woken after each write that inserted a row into `table`
  has committed, never before and not for one that rolled back (an insert undone by a
  savepoint in a write that commits still wakes it); a wake that finds nobody waiting
  is kept for the next wait. It is SQLite's update hook on the writer
  (rusqlite's `hooks` feature). The [jobs](#jobs) runner waits on `jobs`.
- Both are async and run `f` on tokio's blocking threads. `f` returns its own error type,
  which converts from `rusqlite::Error`. A panic in `f` resumes in the caller. `f` never
  changes a connection's settings or ends its transaction; nothing enforces that.
- A read or write that has started finishes even if its caller is dropped, so a
  cancelled request cannot leave half a change. An abandoned read keeps its reader until
  it ends, so a query that can run long has to be bounded by the slice that writes it.
- The server opens the database after taking the library's lock. When it stops,
  `Database::close` waits for the reads and the write in progress and closes every
  connection, for every handle, before the lock is released; a request dropped at the
  drain deadline that asks for the database afterwards gets an error.
- The library's identity is the one row of the `library` table: a random 128-bit ID as
  32 lowercase hex characters, and when the library was created. Migration 0001 writes
  it (owner's choice, 2026-12-08, over starting with no table). `GET /api/server-info`
  and [a proof](auth.md#proving-the-library) report it, so that a client knows a
  library by more than its address.

### Migrations

Schema changes are numbered migrations: SQL files in `crates/hoard-server/migrations/`,
named `NNNN-slug.sql`, listed in order in `db::migrations::MIGRATIONS`. The database's
`PRAGMA user_version` is the number of the last one applied.

- At start the server applies every migration after that number, each in its own
  transaction together with the new `user_version`. A migration that fails leaves the
  database at the one before and stops the server with the migration's name.
- Foreign keys are not enforced while migrations run, so that rebuilding a table (the
  only way to change its constraints) does not cascade into the tables that refer to
  it; `PRAGMA foreign_key_check` after each migration fails one that left a broken
  reference. Enforcement is back on before the server serves.
- The database is put in WAL mode after migrating, so a database the server refuses is
  left as it was.
- A database that holds a library and has migrations pending is upgraded: the server logs
  "upgrading the library's database" before the copy and, once every migration has
  succeeded, "the library's database is upgraded"; a new or an up-to-date database logs
  neither. The app that supervises the server sets no time limit between the two
  (`hoard_api::serve::Upgrade`, which knows a line by how it ends).
- Before it applies pending migrations to a database that already holds a library (a
  version of 1 or more), the server writes a complete copy of the database to
  `backups/hoard-<NNNN>.db` in the library, `NNNN` being the version the database is at,
  and migrates only once the copy is there (`db::copies`,
  [decision 0100](../decisions/0100-the-server-copies-the-database-before-it-migrates.md);
  owner's choices, 2026-12-24). A new library, and a database with nothing pending, are
  not copied. The copy is made with `VACUUM INTO` under a temporary name,
  `hoard-<NNNN>.db.tmp`, synced and then renamed, so a copy that is there is whole; it
  replaces an earlier one of the same version. A copy that fails leaves neither that
  file nor its `-journal`. A copy it cannot write stops the server
  before any migration has run, and where permissions or a read-only file system are
  why, as a library it cannot write does (exit status 4).
- After the migrations succeed, three copies are kept: the one just made, whatever its
  version, and the two others of the highest versions (owner's choice, 2026-12-24). The
  other copies are removed; files of other names in `backups/` are left alone. A removal
  that fails is logged and the server starts. After a failed migration nothing is
  removed.
- Only the database is copied: no migration touches the blob store, and
  [reconcile](#jobs) holds a file no row names for 30 days from when it finds it so, so a
  copy put back before then loses no file, with one exception: a file whose item was
  deleted for good (the Trash emptied, or one item deleted) after the copy was made is
  gone at once and is not held, so its row comes back without its file. Putting a copy
  back also undoes later changes to users and devices, so one removed since the copy was
  made has access again. A copy is put back by hand:
  1. Quit the app, or stop the server.
  2. In the library's folder, move `hoard.db`, `hoard.db-wal` and `hoard.db-shm` away.
  3. Copy `backups/hoard-<NNNN>.db` to `hoard.db`.
  4. Start a Hoard that knows version `NNNN` or later, which migrates it again after
     copying it. That copy takes the place of `hoard-<NNNN>.db`.
- A database whose version is higher than the server knows was written by a newer
  Hoard, and a negative one by none; the server refuses either and does not start. There
  are no down migrations: a database never goes back to an older version.
- A merged migration is never edited; a change is a new migration.
- A migration may call Hoard's SQL functions: the runner adds them to the connection
  first. Migration `0013-names-normalized` does, to rewrite every stored name, alias,
  key and choice name to the form `names::valid_name` (`fields::valid_key` for a key)
  keeps (NFC without invisible characters, trimmed; a row those would refuse is left as
  it is) and its folded column to the current fold, with `UPDATE OR IGNORE`: a row
  whose new form collides with another keeps its old text rather than failing the
  server's start; and to clear the blank text values (`items.title`, `description`,
  `artist`, and the text rows of `item_fields`).

### Schema conventions

Owner's choices, 2026-12-08, for every table:

- Every table is `STRICT`; a test fails for one that is not. Virtual tables (full-text
  search) are exempt.
- A time is an `INTEGER` of milliseconds since the Unix epoch, UTC, in a column named
  `*_at`. It becomes the API's format at the boundary.
- A boolean is an `INTEGER` with `CHECK (x IN (0, 1))`.
- Uniqueness that the design relies on (one blob per hash, one name per tag) is a
  constraint, and so is every reference: a foreign key with its `ON DELETE` written out.
- A table of many rows has a plural name (`jobs`); `library`, which has one, does not.

## Blob store

A blob is bytes, identified by the hash of exactly those bytes
([data-model.md](data-model.md#duplicates)). A file is stored byte-exact and hashed as
received, and never changed, stripped or re-encoded; a [conversion](#formats) is a
second blob, stored beside the file it was made from. `hoard_server::blobs` holds the
store; it needs the library's lock and no database.

- A blob's ID is `b3:` and its BLAKE3 hash in 64 lowercase hex digits, `BlobId`. Text in
  any other form (upper case, another length, another prefix) does not parse. The ID is
  what the database, the API and the logs carry.
- On disk a blob is `blobs/b3/<first two hex digits>/<64 hex digits>`, a read-only file
  (mode 0400). The 256 folders are made when the store opens, so a write never creates
  one; the folders it makes are mode 0700, and one that already exists keeps its mode,
  as the library directory does. There is one file per hash.
- `BlobStore::open(library)` makes the folders, makes them durable, and empties
  `blobs/tmp/`, where writes are staged: whatever is there is a write that never
  finished, which is safe to say because the library's lock is held. `Server::open`
  opens the store after taking the lock and before the socket.
- **Writing.** `BlobStore::writer()` gives a `BlobWriter`, which is a tokio `AsyncWrite`
  that hashes what is written into a new file in `blobs/tmp/`. `finish()` flushes it,
  makes it read-only and `fsync`s it; then, unless the blob is already stored, renames
  it into place; then `fsync`s the blob's folder. It returns the `BlobId` and the size
  once the blob would survive a power cut, and not before. Nothing is readable under the
  ID until the move into place, and a writer dropped unfinished deletes its file. An
  error from `finish` does not promise the blob is absent, since the last `fsync` can
  fail after the move; writing the same bytes again is always safe. A `finish`
  dropped before its flush deletes the file; after that the move into place completes
  even if the future is dropped, so either way a whole blob or none is left.
- **Two writers of one hash** need no lock. Each has its own staging file. A blob that
  is already there is left untouched (the writer's file is deleted); two that both found
  none rename identical bytes to the same name, and the later rename atomically replaces
  the earlier, so the name is never without a whole file and a reader that had opened
  the first keeps it. Either way one file remains and no staging file is left.
- **Adopting.** A file that is already in the library directory (a finished upload, say)
  is stored in two parts, so that what takes long for a large file is done without the
  [gate](#blob-store). `BlobStore::hash(path)` makes the file durable and hashes it, and
  gives a `Hashed`; it moves nothing, leaves the file's mode alone and needs no `Pin`.
  The file must be a regular file with one name (a symlink or a file with another hard
  link is refused as invalid input, since the stored blob would stay reachable through
  the other name) and must not change until it is placed. `BlobStore::place(hashed)`,
  called under a `Pin`, moves it into the store with the same sequence as a writer's
  file, without copying the bytes; the source is gone afterwards, whether or not the
  blob was already stored. A failed place leaves the file with the mode it had, unless
  the blob was already moved in before the error. If the move crosses filesystems (a
  `blobs/` that is a mount of its own) the bytes are copied in, under the pin, and the
  source removed. `BlobStore::adopt(path)` is the two in a row.
- **Reading.** `BlobStore::read(id)` gives `None` for an ID nothing is stored under, or a
  `BlobReader` with the blob's `size()`. `range(start..end)` gives the bytes from
  `start` up to, not including, `end` as an `AsyncRead` that knows its `len()`; the empty
  range at any point up to the end is fine, and a range that ends after the blob or
  starts after it ends is `Error::RangeNotSatisfiable`. The caller turns HTTP's
  suffix and open-ended ranges into these ([Media](#media)). The store does not hash
  again on reading.
- **The gate.** The store holds a write-preferring tokio `RwLock<()>`. `BlobStore::pin()`
  holds it shared and gives a `Pin`; `BlobStore::removal()` holds it exclusively, once
  every pin is dropped, and gives a `Removal`; a pin asked for while a removal waits
  waits behind it. Both are owned guards, held across `.await`. Who takes which:
  [below](#what-the-code-around-the-store-must-hold-to).
  `BlobStore::waiting()` is a `watch::Receiver<Waiting>` of how many pins and removals
  (`Waiting { pins, removals }`) have asked and not yet got the gate: each counts itself
  before it awaits the lock and stops counting when it has the gate or is dropped. A test
  that must see one parked waits for the count instead of a time. The count rises just
  before the waiter queues on the lock, so a counted waiter is about to be, or is, parked.
- **Removing.** `BlobStore::remove(id, &Removal)` deletes the file and says whether it
  was there; it cannot be called without the exclusive guard, and it asserts that the
  guard is this store's. A reader that had the blob open reads it to the end. The store
  never removes anything by itself, and it does not know what refers to a blob.
- **Holding** ([decision 0074](../decisions/0074-reconcile-holds-what-no-row-names.md)).
  `BlobStore::open` makes `blobs/held/` (mode 0700) and, unlike `tmp/`, does not empty
  it. `hold(id, &Removal)` sets the modified time of a blob's file to now and makes it
  durable while the file is still in its folder, then moves it to
  `blobs/held/<64 hex digits>` and syncs both folders, so no file is ever held with an
  older time; the blob no longer reads. `put_back(id, &Removal)` moves it back into its
  folder. `held()` lists the held blobs with their modified times, skipping and logging a
  name that is not a blob or an entry that is not a regular file, and
  `expire_held(id, &Removal)` deletes one. Each of the three that take a `Removal` says
  whether there was a file to act on and asserts its guard as `remove` does. For the
  [reconcile](#jobs) job.
- **Listing.** `BlobStore::list(folder)` gives the blobs stored in
  `blobs/b3/<folder as two hex digits>/`; a name that is not a blob of that folder is
  skipped and logged, as `Thumbnails::list` does for a name that is not a thumbnail. For
  the [reconcile](#jobs) job.
- Every operation is async and runs its file work on tokio's blocking threads, except
  creating a writer's staging file and deleting it when the writer is dropped unfinished:
  one system call each, on the calling thread, so that a dropped future cannot leave a
  file no writer owns.

### The seam

`hoard_server::blobs` is the only code that knows a blob is a file on local disk, as
`local_endpoint` is for the socket: its types hide paths, and a caller holds a `BlobId`,
a `BlobWriter`, a `Hashed` or a `BlobReader`. When a second backend is wanted the module's operations
become a trait with the local disk as its first implementation; until then a trait would
only be a generic parameter on everything that uses the store (owner's choice,
2026-12-08).

The one operation that shows a path is `BlobStore::local_path(&BlobId) -> Option<PathBuf>`
(owner's choice, 2026-12-09): the stored file, for a program outside the process,
`ffprobe` or `ffmpeg`, to read; `None` when nothing is stored
under the ID. The caller only reads it. A backend that is not the local disk would stage a
temporary copy here and the callers would not change.

### What the code around the store must hold to

- **The file is stored before the row that names it commits.** An item's version row is
  written after `finish` or `place` returns, in the transaction that creates the item. A
  blob with no row is harmless leftover, which the [reconcile](#jobs) job finds;
  a row with no blob is a bug.
- **Whether a blob may be removed is decided against the database**, by the `purge` and
  `reconcile` jobs, by the request that deletes [one trashed item](#trash) and by the
  jobs that [refuse](#from-a-file-to-a-ready-item) an item, which must hold to what
  ingest does at the same moment: a blob that an ingest has just found
  "already stored" and is about to reference must not be
  removed under it. The store's [gate](#blob-store) keeps the two apart (owner's choice,
  2026-12-09, over having the commit's write check that each file is still there, which
  would lose that upload; [decision
  0049](../decisions/0049-the-trash-is-emptied-by-a-job-behind-a-gate.md)): a [commit](#the-commit) holds a `Pin` from before it places
  its first file until its write has returned, hashing its files before it takes it, and
  whatever removes blobs holds a `Removal` while it decides which to remove, deletes their rows and removes their files, one batch (or
  one folder) at a time. Code that stores bytes for a row it is about to write does the
  same as the commit (the tests' `TestServer::add_item` does). One server has the
  library, so a lock in memory covers every writer. The gate is taken before the
  database's writer, never after.
- **The `blobs` table exists** (migration 0006): the store is files only (owner's choice,
  2026-12-08), so the table that names blobs is the database's, not the store's. A row is
  an ID and the size the store returned; `items::record_blob` writes it, once per blob,
  for a new item, a conversion's version and a sound's cover. A row a version or
  attachment still
  refers to cannot be deleted, so purging cannot leave one dangling.
- The store lists a folder but verifies nothing: finding blobs no row refers to is the
  reconcile job's, and hashing stored files against their names is not built (an
  issue).

## Jobs

Background work is a row in the `jobs` table in the same database, worked by async tasks
in the server (`hoard_server::jobs`). A job is enqueued in the same transaction as the
change that needs it, so the two cannot disagree. No whole-library work ever runs inside
an HTTP request. New kinds of analysis are added as new job kinds.

Job kinds built: `probe` and `thumbnails` (below, [Derivatives](#derivatives)), `convert`
([Formats](#formats)), `purge` and `reconcile` (below). To come, each with its slice: fetch a URL, apply an
image edit, import, export. How a slice adds one: [adding a job kind](#adding-a-job-kind).

- **`probe`** (`hoard_server::probe`): one job per
  new item, enqueued alone by the commit that makes it, payload `{item, time_zone,
  device}`, `device` the one that committed the item (a payload without it reads as
  null); concurrency 2, the other settings the defaults. For a processing item it first
  judges each page's default version against [the set](#the-set) (`formats::judge`;
  attachments are not judged), every page's whatever the others' are: a version the store has no local file for, one `ffprobe`
  cannot read, or one that is neither in the set nor convertible [refuses](#from-a-file-to-a-ready-item)
  its page. When `ffprobe` fails on one in a way worth retrying (killed, over its time),
  the run fails at once before the last attempt, reading no more pages and refusing
  nothing; at the last that page is refused as `not_convertible` and the others are still
  read. The
  refused pages are deleted together in a step (`Context::step`), as one of `purge`'s batches
  is: take the store's `Removal`; in one write `items::refuse::refuse_pages` deletes them, while the item is
  processing or the page itself is pending, and the `blobs` rows nothing else names
  (`purge::delete_unnamed`), closes up the positions of the pages left, and keeps
  a `refused_pages` row for each, `not_media` for a file `ffprobe` refused or that is neither
  and `not_convertible` for a version with no local file; remove those blobs' files and
  thumbnails (`purge::remove_files`); drop the guard; publish a `page_refused` for each with the
  payload's device and the item's sensitivity as `hidden`. When that leaves no page, the
  same write refuses the item (`items::refuse::refuse`) for the reason of the first page,
  `item_refused` alone is published, and the run ends there, failing if `ffprobe`'s
  failure was among the reasons. A file that cannot be
  removed is logged and left to reconcile. For the pages left it reads every version, sets each version's
  kind, media type, width, height and duration where they differ, and fills the item's
  content date, title, description, artist, album and rating where they are empty, from
  the first page not refused. For a
  processing item whose first such page is a sound and that has no `cover` attachment, it
  takes the sound's embedded cover out once every page is judged, stores it holding the
  store's `Pin` until its row is written, and adds the attachment in the same write,
  which looks again that the item is there without one; a cover that cannot be taken out
  or stored is logged, and the item goes on without it. In the same write it sets
  `versions.convertible` (migration `0019-originals`) on each default version it
  judged: 1 for a convertible file, 0 otherwise. That write and its notice are a step
  too. For a ready item, which it never
  judges, it then publishes `items_changed` with `device: null` when it changed
  anything; for a processing one it publishes nothing of its own (below). The write
  that ends it, when it fails for good (a missing `ffprobe`, its last attempt) and the
  item is still processing, [refuses](#from-a-file-to-a-ready-item) the item's own pages
  (`items::refuse::refuse_chain`) with `not_convertible` and leaves the files to reconcile.
  With no [added page](#pages) left that is the whole item: the job answers `item_refused`
  with its payload's device and enqueues nothing. With one left it answers a `page_refused`
  for each, enqueues nothing either, and the item goes on with the added pages. Otherwise,
  on success or on failing for good on an item ready or gone, when the item still exists
  and is processing, it enqueues a `convert` for each page whose default version is
  convertible and not an original (`convert::enqueue_for`, unless a `convert` of the
  item is queued or running already), and when it enqueued none, the item's
  `thumbnails` if it has no `thumbnails` job queued or running
  (`items::ready::awaits_thumbnails`), so a refused item gets none. Details under
  [Derivatives](#derivatives).
- **`convert`** (`hoard_server::convert::Convert`): one job per page
  to convert, enqueued by the write that ends the item's `probe`, payload `{item, page,
  device}`, `page` the page's row ID and `device` as `probe`'s; concurrency 1, the other
  settings the defaults. It reads the page's default version, and does nothing when the
  item is no longer processing, the version is not convertible or the page has an
  original already (it ran before). For an added page it works while that page is pending,
  whatever its item's state. It judges the conversion (`formats::conversion`,
  [Converting](#converting)). A picture or an animation it converts in memory; a video or
  a sound it converts by `ffmpeg` into a staged file, `derivatives/tmp/convert-<job ID>`
  (`Thumbnails::staging`; opening the library empties `derivatives/tmp/`), with `-progress
  pipe:1 -nostats`. From its `out_time_us` lines it publishes `converting`
  ([Events](#events)) at most once a second and reports `context.progress(done, total)` at
  most once every 30 seconds (job events are kept in the event ring, which one a second
  would turn over in minutes), both in milliseconds, counting all the item's own pages, or
  an added page alone: `total` the durations, as the probe read them, of the pages
  converted or to convert, `done` that of the converted ones and how far this one has got
  (a page with no duration counts nothing, and with no `total` nothing is reported),
  `hidden` the item's sensitivity. A job that is run again starts its page over, so `done`
  falls back to the pages converted. Every 200 ms, and at each line, it looks whether the
  server is stopping, and if so kills `ffmpeg`, waits for it, removes the staged file and
  gives up (`Failure::stopped`), so the job is requeued and starts over; once the server
  is stopping, any end of `ffmpeg` gives up so. While it converts, it reads every 2
  seconds whether the page still has something to convert; once it does not, its item
  deleted for good or no longer processing, it stops `ffmpeg` by the same check, removes
  the staged file and succeeds with nothing written. An animation's `ffmpeg` is killed by
  being dropped; a picture stops between its decode and its encode. An `ffmpeg` that
  writes no line for 10 minutes, or is ended by a signal (killed for memory, or a stop
  sent to the process group), is killed if need be and the job retried; one that runs over
  24 hours is killed and fails it for good, since starting a film that slow over would not
  end sooner; one that fails fails it for good with its last line of errors. The staged
  file is removed on every way out, and a job dropped at the stop deadline kills `ffmpeg`
  and leaves it to the next opening. It then stores the conversion: it hashes a staged
  file (`BlobStore::hash`), takes the store's `Pin`, writes a picture's bytes through a
  `BlobWriter` or moves the staged file into the store (`BlobStore::place`), and holds the
  pin through one write that, only if the page still has no original and the item is
  processing or the page pending, records the blob, sets the version it converted
  `is_default = 0, is_original = 1`, and adds the conversion as the page's default version
  (kind, media type, width and height of the conversion, a video's or a sound's duration
  as `ffprobe` reads them from the conversion, the original's file name with the
  conversion's extension, added now). So a stop or a crash at any point leaves the page
  unconverted or converted, and a second run finds it converted. A file the store does not
  have, one `ffprobe` cannot read, a picture `image` and `ffmpeg` cannot decode, one whose
  decoded pixels would take more than 1 GiB, a missing encoder or a missing `ffmpeg` fail
  it for good; a picture's `ffmpeg` running over 10 minutes, or failing to start, is
  retried. The write that ends it, when it fails for good and the item is still processing
  or the page pending, refuses its page, unless that was converted already
  (`refuse_pages`, `not_convertible`, the files left to reconcile). Once no `convert` of
  the item is queued or running (`items::ready::converting`), it also refuses every page
  whose default version is still convertible and not an original (its `convert` failed by
  the runner at recovery, which ends nothing), and, the item still there, enqueues its
  `thumbnails` if none is (`awaits_thumbnails`). It answers a `page_refused` for each
  page, or `item_refused` alone when no page was left. The decode's and the encode's
  output read from `ffmpeg` is bounded at 1 GiB and 64 MiB more: past that it is stopped
  and fails for good. The job gives up before the decode, before the encode and before the
  write when the server is stopping, an animation's during its `ffmpeg`, and a video's or
  a sound's between its progress lines.
- **`thumbnails`** (`hoard_server::thumbnails::MakeThumbnails`): one job
  per new item, enqueued by the write that ends its `probe`, or its last `convert`, payload `{item, device}` as
  `probe`'s; concurrency 2, the other settings the defaults. It makes the thumbnails of
  the default version of every page of the item's own, one job for them all, leaving
  pending pages out; a page that fails does not stop
  the rest, and the job then fails. Migration `0024-page-thumbnails` enqueues it too
  ([Pages](#pages)). Details under [Derivatives](#derivatives).
- **Ready** ([decision
  0057](../decisions/0057-an-item-appears-once-its-thumbnails-are-made.md)). A new item
  is [processing](#items) until its `probe`, its `convert` jobs and its `thumbnails` job
  have ended: `probe` succeeded, each `convert` succeeded or lost its page, and `thumbnails` succeeded (a file
  that has no thumbnail included) or failed after its attempts; a `probe` that fails for
  good, or refusals that leave no page, refuse the item instead (above; [decision
  0071](../decisions/0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)). Each, in the write that ends it ([Finishing](#jobs), below;
  `items::ready::settle`), looks, through an index of the queued and running jobs by
  the item their payload names (migration `0012-items-processing`), for a `probe`,
  `convert` or `thumbnails` job of the item still queued or running; when there is none it sets the
  item ready, and once that has committed publishes `items_changed` with its payload's
  device, the item's places and its sensitivity as `hidden`. The probe's ending write
  enqueues its `convert` jobs or `thumbnails` before it looks, as the last `convert`'s
  enqueues `thumbnails`, so each finds a job pending and
  `thumbnails` is the one that makes the item ready, its first notice carrying the
  device that committed it: that device reloads at once, others read "may have
  changed". When pages were added to it meanwhile and the last job to end is one of
  theirs, the notice, or the `item_refused`, carries the device that added that page. No
  `items_changed` names a processing item but one that says it was deleted from the Trash
  ([Events](#events)), so nothing about a tile changes after it appears. Each item's own
  jobs end and announce it, so a second item sharing a blob whose thumbnails exist is
  announced as the first was (issue #108). The pages added to it while it was processing
  have their own jobs (below), which it waits for too, and they join in the write that
  makes it ready, which is no edit: the changed date and changed by stay. A job requeued
  by a stop or a crash leaves the item processing until it ends; an item purged or refused
  while processing is gone, and its jobs find nothing to set.
- **An added page's jobs** ([decision
  0168](../decisions/0168-a-page-joins-its-item-once-it-is-ready.md)). Each page
  [added to an item](#pages) has a `probe`, a `convert` if its format is outside the set,
  and a `thumbnails` of its own, whatever its item's state. Their payloads carry `added`,
  the page's ID, left out of the item's own jobs' (`json_extract(payload, '$.added')`
  tells them apart, through the same index by item). A job with it works on that page
  alone, and does nothing once the page is gone, nor a `convert` once it has joined; one
  without it leaves the pending pages out. The probe judges the page, sets its version's
  metadata and fills nothing of the item. A failure worth retrying, `ffprobe`'s included,
  fails the run as any job's does, and the write that ends a `probe` or a `convert` for
  good refuses the page (`items::refuse::refuse_chain`). Each ends with
  `items::ready::settle`: for a ready item it lets its pending pages join in order, up to
  the first that still has a job queued or running. `thumbnails` that fail for good do not
  keep a page from joining.
- **The ready sweep.** `Server::open`, after recovering the jobs, ends in one write
  (`items::ready::sweep`) every processing item that has no queued or running `probe`,
  `convert` or `thumbnails` job: those whose job the runner ended itself (failed at recovery after
  its attempts, or of a kind it did not know). It makes ready one that a failed
  `thumbnails` job names (`json_extract(payload, '$.item')`, read from the jobs table,
  since failed jobs are in no index), since only `thumbnails` may fail and leave its
  item to become ready. For one a failed `convert` names, and no failed `probe`, it refuses
  the pages still unconverted (`refuse_pages`) and, a page left, enqueues the item's
  `thumbnails` with that job's device, the item staying processing. Of any other it
  refuses its own pages with `not_convertible`, and so the whole item when no added page
  is left (`items::refuse`: its rows deleted, its `refused_items` row kept). One whose own
  jobs all succeeded, and that waited for its pending pages alone, loses nothing. Before
  that it goes through the pending pages that have no such job: it refuses one that a
  failed `probe` names, or a failed `convert` and it is still unconverted, and enqueues
  the `thumbnails` of one that a failed `convert` names and that was converted. Then it
  settles each item it touched, so that the other pages join. Files are left to reconcile.
  It answers the four counts (items made ready, items refused, pages refused and items given
  `thumbnails`), which `Server::open` logs when one is above 0. It publishes
  nothing: no stream is open yet, a client reads every place again at its
  (re)connection, and an upload waiting for a refused item, or page, reads its 410 then.
- **`purge`** (`hoard_server::purge::Purge`): emptying the Trash or deleting a selection
  of it, payload `{until, device, named}`, `named` false when absent (so a job an older
  server enqueued empties the Trash); concurrency 1, the other settings the defaults.
  `POST /api/trash/empty` ([Trash](#trash)) enqueues it, with the time read inside its
  write as `until` and the asking device (owner's choice, 2026-12-09, over deleting every
  trashed item in the request's own write, which would hold every other write for seconds
  in a large Trash). `POST /api/trash/delete` enqueues it `named`, with the items it may
  delete in `purge_items` (migration `0023-purge-items`: `job_id` and `item_id`, the
  primary key, each a foreign key that deletes its row with its job or item, and an index
  on `item_id` for the items' cascade). They are a table and not a list in the payload,
  since a selection of everything can name a whole library and the payload is read whole
  at every attempt. A named job takes its batches from its rows alone: the next 500 whose
  item is in the Trash, trashed at or before `until`, ready ones before processing ones,
  by item ID. A row whose item was restored, or restored and trashed again since, is left
  alone and goes with the job when it succeeds; nothing else of the job differs. It counts
  the ready items trashed at or before `until` that are not sensitive (the total), then
  works in batches of at most 500 (`purge::BATCH`), each a step (`Context::step`), so that
  a job dropped at the stop deadline still finishes the batch it began: take the store's
  `Removal`; in one write, `purge::batch` deletes the oldest 500 such items (by
  `trashed_at`, then ID, read from the Trash's index, which holds ready items only; once
  the ready ones run short, the batch is filled with processing ones, read from their own
  partial index), which cascades to their pages, versions, attachments, tags, collection
  memberships and field values, then deletes each `blobs` row they referred to that no
  version, attachment or [upload](#uploads) refers to; remove those blobs' files and both
  thumbnails; drop the guard; publish `items_changed` with the batch's ready items, places
  `trash` and the asking device, the sensitive ones in a notice of their own with
  `hidden`. `purge::delete_for_good` holds this order, for this job and for deleting
  [one item](#trash). Its processing items are named in those notices too, after the ready
  ones (`purge::Batch::processing`, with each one's sensitivity), so that an upload
  waiting for one reads it at once and finds it gone (owner's choice, 2026-12-17, issue
  #198); an item hidden while processing from an uploader who does not see sensitive items
  still leaves that upload waiting until its stream next connects, which is accepted,
  since only another device can mark a processing item sensitive. It reports
  `progress(done, total)` after each batch, counting only the ready items that are not
  sensitive, so that the job events every stream carries betray no sensitive item (owner's
  choice, 2026-12-09); sensitive items are purged all the same. It gives up with
  `Failure::stopped` between batches when the server is stopping. An item restored before
  its batch is reached is kept; one trashed after the request's millisecond has a later
  `trashed_at` and is kept, but one trashed later in that same millisecond, or under a
  wall clock stepped back, is purged. Running it again deletes what is left. A file that
  cannot be removed is logged and the job retried; a crash between a batch's write and its
  removals leaves files no row names, which reconcile moves to `held/` and deletes 30 days
  later. Each request enqueues its own job; a second finds less to do.
- **`reconcile`** (`hoard_server::reconcile::Reconcile`): payload `null`;
  concurrency 1, the other settings the defaults. For each of the store's 256 folders in
  turn, under the store's `Removal`: list the folder's blobs (`BlobStore::list`) and
  thumbnails (`Thumbnails::list`), read in one read the `blobs` rows and any adopted
  `uploads.blob_id` of that folder (a range of the key, `id >= 'b3:xx' AND id < 'b3:xxg'`),
  move each stored file no row names to `blobs/held/` (`BlobStore::hold`), and delete each
  thumbnail whose blob has no row and is neither stored nor held (`held()`, listed once
  when the run begins): the thumbnails of a held blob stay with it. For each row whose
  file is missing, move the file back if it is held (`put_back`) and otherwise log an
  error naming it, which does not fail the job. It reports `progress(folder + 1, 256)`
  after every 16th folder, and gives up between folders, and before the last step, when
  the server is stopping. After the last folder, under one `Removal`, it deletes the held
  files whose modified time is more than 30 days old (`blobs::HELD_FOR`; [decision
  0074](../decisions/0074-reconcile-holds-what-no-row-names.md)) with their thumbnails,
  except a file a row names whose `put_back` failed in this run; rows are not read again
  for this step. Then, in one write, it deletes the `refused_items` and `refused_pages` rows older than 30
  days (`items::refuse::prune`; [Refusing](#from-a-file-to-a-ready-item)), a failure
  counting as one of the step's. So a database restored from an older backup loses no file for 30 days,
  except the files of items deleted for good since the backup, which are gone at once and
  are not held. Putting the newer one back restores the held files with their thumbnails. A file it cannot
  hold, put back or expire, or a thumbnail it cannot delete, is
  logged and counted, and the run goes on; at the end a count above 0 fails the run as
  retryable. A folder (or `held/`) it cannot list, or rows it cannot read, fail it at
  once. Each folder, and the deleting of held files, is a step (`Context::step`), as each of
  `purge`'s batches is, so that a job dropped at the stop deadline holds the gate until
  the moves and removals of the step it began have finished. It does not hash files against their names (verifying
  them is an issue). `Server::open` enqueues it after recovering the jobs, and
  `Server::run` every 24 hours (`RECONCILE_EVERY`), both with
  `jobs::enqueue_unless_pending`, so never while one is queued or running; it has no
  endpoint (owner's choices, 2026-12-09).

- **Enqueuing.** `jobs::enqueue(tx, &job)` inserts the row in the caller's transaction.
  A write that inserts into `jobs` wakes the runner once it commits, through SQLite's
  update hook (`Database::inserts`); one that rolls back wakes nobody and leaves no job
  (owner's choice, 2026-12-08, over waking on every commit or having callers wake it;
  [decision 0029](../decisions/0029-jobs-woken-by-the-update-hook.md)).
  `jobs::enqueue_unless_pending(tx, &job)` does the same unless a job of the same kind
  is queued or running, and then writes nothing and answers `None`; a failed one is not
  in the way.
- **Order and concurrency.** Due jobs are taken oldest first. Each kind sets how many of
  its jobs run at once (one by default); there is no cap across kinds (owner's choice,
  2026-12-08). One scheduler task claims jobs, in one write that marks them running and
  counts the attempt, and runs each in a task of its own.
- **The clock.** The runner reads the time (what is due, a retry's `at`, when a requeue is
  written) once it has started and waits for the next due time through a `Clock`
  it is given: `Clock::System`, the wall clock and tokio's timer, in `Server` and every
  production caller, or in tests (`#[cfg(test)]`) `Clock::Manual`, which moves only when the
  test calls `advance`, handed to a runner with `Runner::with_clock`. `jobs::enqueue`
  dates a row with the system clock, so a manual clock starts an hour ahead of it, and
  rows enqueued during a test are due at once. The stop deadline is not read from it: it
  is a time limit, on `Instant`. A test of backoff reads each `Retrying { at }` against
  the manual clock, advances to one millisecond before it, shows another job run first, and
  advances to `at`.
- **Finishing.** A job that succeeds is deleted. One that fails for good stays, as
  `failed` with its last error and when it failed; nothing prunes failed jobs yet
  (owner's choice, 2026-12-08). Showing, retrying, dismissing and forgetting them is
  designed, in [Library settings](#library-settings). A kind may write in the transaction that ends its job,
  on success and on failing for good alike, and publish once it has committed: `probe`
  and `thumbnails` set their item [ready](#jobs) there, and a `probe` failed for good
  refuses its item (`Job::ended`, given the transaction after the job's own row is
  written and the `jobs::Outcome`, `Succeeded` or `Failed`, answering the
  `events::Notice`s to publish, in order: `Items(ItemsChange)`, `Refused(Refusal)` or
  `PageRefused(PageRefusal)`, which the runner hands to `Events::notice`).
  If that write fails, it alone is tried again, not the job's work: five tries in all,
  waiting between them as between attempts (`ENDING_TRIES`; a stop ends the wait and
  leaves one more try). The job keeps its slot meanwhile. When all fail, the
  row stays `running`, the job's slot is free again, nothing is published, and the job
  is queued again when the server stops or next starts (owner's choice, 2026-12-28, over
  failing the job, whose item the ready sweep would refuse though its file was read).
  If the server crashes first, and the job was at its last attempt, recovery fails it
  and the ready sweep does refuse the item of a `probe`, and the page of a `convert` it
  left unconverted (issue #395).
  A job requeued
  by a stop or a crash has not ended. A job the runner fails itself (an unknown kind,
  or at recovery after its attempts) runs no such write; the ready sweep ends its
  item. A job may run more than once (below), so a kind's effects are the same when it
  runs again.
- **Retries.** A job's failure is either worth retrying (a network error, a busy
  database) or permanent (a file that is not an image); a panic is retryable. A
  retryable failure waits the kind's first delay (10 s by default), twice that after the
  next one and so on, up to an hour; a job has five attempts unless its kind says
  otherwise. A permanent failure, or the last attempt's, fails it (owner's choice,
  2026-12-08).
- **What a job is given.** Its context ([`jobs::Context`]) has the database, the blob
  store (`blobs()`), the thumbnails (`thumbnails()`) and the server's event hub
  (`events()`), which `Jobs::recover` takes
  from `Server::open`, so a job reads a file through `BlobStore::local_path` and
  announces its change with `items_changed` and `device: None`, unless it acts for a
  device, as `purge` does for the one that asked for the emptying or the deletion, and `probe` and
  `thumbnails` for the one that committed the item when they make it ready. It also names
  programs a job runs (`programs()`, a `probe::Programs`: `ffprobe` and `ffmpeg`), which
  are those on the `PATH` unless a test names others (`Server::with_programs`). `probe`
  runs those; `convert` and `thumbnails` find their programs on the `PATH`. Scheduling
  does not depend on any of them.
- **Progress.** A job reports done-of-total through its context. Progress is published
  to subscribers and not stored: a job that runs again starts over (owner's choice,
  2026-12-08).
- **Events.** `Jobs::subscribe` gives every event after it, and `Runner::subscribe`,
  before the start, every event from the start on: started (with the attempt),
  progress, succeeded, retrying (when, and the error), failed (the error), and requeued
  by a stop, each with the job's ID and kind. An event for a change of state is
  published once that state is written down. A subscriber more than 1024 events behind misses some and is told so.
  IDs are never reused. The [event stream](#events) carries these to clients as `job`
  events.
- **After a crash.** The library's lock admits one server, so a job still marked running
  when the server opens a library was cut off by a crash. It is queued again and that
  attempt counts, so a job that crashes the server is failed after its attempts instead
  of crashing it at every start (owner's choice, 2026-12-08). Jobs of a kind the server
  does not know are failed, at the start and as soon as one is enqueued.
- **Stopping.** When the server is told to stop, the runner starts no more jobs and the
  running ones are told; they have the same [deadline](#command-line) as requests in
  progress. A job that can stop part-way gives up then; those still running at the
  deadline are dropped, and the runner waits until they are before it writes them down.
  Either way the job is queued again and the attempt does not count (owner's choice,
  2026-12-08). Work a job hands to a blocking thread is not
  interrupted by the drop, nor waited for by the stop, so a kind that blocks for long checks whether it is stopping
  between steps. Nor is a step a job runs in a task of its own (`Context::step`):
  `purge` finishes the batch, `reconcile` the folder, and `probe` the refusal or the
  write it began. The stop waits for such a step up to three seconds past the deadline
  (`jobs::STEP_GRACE`), then cuts it at its next await, before the database closes. A cut
  leaves running at most one database write, which still commits, or one call already on
  a blocking thread, which may be removing the thumbnails of a whole batch (owner's
  choice, 2026-12-28; the GNOME app kills a server 15 seconds after telling it to stop).
  The step may land after the job is written down as requeued. That is safe because running any of them
  again does the same (a purged batch is not found again, and a probe run again finds
  its refused item gone) and reconcile holds, and later deletes, whatever a cut-off
  batch left.

Not built yet: listing, retrying, dismissing and pruning failed jobs, which
[Library settings](#library-settings) designs as the library's problems; priorities
and a cap across kinds (issue #42).

## Formats

Hoard takes media and nothing else, and shows it in a fixed **set** of formats that the
server and every client show or play (owner's choices, 2026-12-16,
[decision 0071](../decisions/0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)).
The server is the judge. It reads each new file and finds its format **in the set**,
**convertible**, or neither: a file in the set is stored and shown as it was added, a
convertible one is converted into the set with the file kept as the page's
[original](data-model.md#items-and-their-files), and any other is [refused](#from-a-file-to-a-ready-item) with its page.

### The set

| Kind | In the set |
|---|---|
| Image | JPEG; PNG; WebP; AVIF of up to 8 bits a channel; a GIF of one frame |
| Animation | GIF; animated WebP |
| Video | In MP4, WebM or Matroska: one picture stream of H.264 (Baseline, Main or High profile), HEVC (Main profile), VP8, VP9 (profile 0) or AV1 (Main profile), each 4:2:0 at 8 bits a channel, AV1 at 10 bits too; its sound streams, if it has any, each AAC, MP3, Opus, Vorbis or FLAC |
| Audio | MP3; AAC in MP4 (an M4A file); Opus or Vorbis in Ogg; FLAC; WAV holding PCM |

- Whether a file is in the set is read from the file: the container, each stream's
  codec, its profile and its pixel format, as `ffprobe` reports them. The file's name
  and the type its uploader declared decide nothing.
- **Why these.** They are what Android's documents promise on every device from Android
  12, the app's minimum, and what the GNOME runtime decodes
  ([gnome.md](gnome.md#images)). Windows promises less, and the Windows app will meet
  the set with decoders of its own
  ([decision 0087](../decisions/0087-how-the-windows-app-shows-media.md)). Read on 2026-12-16, in Android's supported-formats page
  and the Android 16 compatibility definition: JPEG, PNG, GIF and WebP pictures on every
  version and 8-bit AVIF from Android 12; H.264 Baseline and Main, HEVC Main, VP8 and
  VP9 decoders, and AV1 Main at 8 and 10 bits (required from Android 14; a software
  decoder ships from Android 10); AAC, MP3, Opus, Vorbis, FLAC and PCM sound. HEIC and
  10-bit AVIF are "device optional". JPEG XL, TIFF, APNG, 10-bit H.264 and HEVC, 4:4:4
  video and VP9's profiles 1 to 3 are promised nowhere, so they are outside it.
- **Five members go beyond what those documents promise**, and are in the set because
  phones decode them in practice. Three by the owner's choice, 2026-12-16: H.264's High
  profile, which nearly every MP4 uses; FLAC beyond stereo at 48 kHz; and AV1 on Android
  12 and 13, where a phone without a hardware decoder plays it in software. Two found
  by the pivot's review the same day: an AVIF with full chroma, which Android's "AVIF
  (baseline profile)" does not cover and which every thumbnail both apps show already
  is ([Derivatives](#derivatives)); and a WAV of more than 16 bits, which Android's
  page does not list and Media3 reads with its own WAV reader (from Media3's
  documents; not tried on a phone).
- **The set bounds no resolution, frame rate, level or bit rate.** A file in the set
  that a device still cannot decode (a damaged file, a 4K video on a weak phone, a
  desktop runtime without its codecs extension) is a failure the viewer reports as one
  ([interaction.md](interaction.md#waiting-nothing-and-trouble)).
- **The rule** (owner's choices, 2026-12-17, where marked), read from `ffprobe`'s
  `-show_format -show_streams` report:
  - The streams that count are its **picture streams**, video streams that are not an
    attached picture, and its **sound streams**. Cover pictures, subtitle, data and
    attachment streams decide nothing.
  - A file with no stream that counts, one `ffprobe` cannot read, one the store has
    no local file for, and an SVG (codec `svg`) are **neither**.
  - The container is read from `format_name` and, for the MP4 family (`mov,mp4,...`),
    the `major_brand` tag: `qt  ` is MOV and a brand that starts `3g` is 3GP, both
    outside the set; the picture brands are those of the image table below (`avif`,
    `avis`, `heic`, `mif1`, `avci`, ...); any other brand, or none, is MP4. `ffprobe` names
    WebM and Matroska alike (`matroska,webm`), and the set holds both, so they are one
    container here.
  - The kind is the probe's ([Derivatives](#derivatives)), and each kind is judged on
    its own. A file of a kind that is not in the set is **convertible**.
  - **Image**: JPEG (`jpeg_pipe`), PNG (`png_pipe`), a still WebP, a GIF of one frame,
    and an AVIF (brand `avif`) whose picture's `pix_fmt` holds 8 bits a channel (its
    name ends in no bit depth: `yuv420p`, `yuv444p`, `gray`, ...; not `yuv420p10le`).
  - **Animation**: a GIF of more than one frame, and an animated WebP.
  - **Audio**: MP3 (format `mp3`, codec `mp3`); MP4 whose sound streams are all AAC;
    Ogg whose sound streams are all Opus or all Vorbis; FLAC (format `flac`); WAV whose
    sound streams are all PCM (a codec named `pcm_*`).
  - **Video**: MP4 or WebM/Matroska holding exactly one picture stream (owner's
    choice: a second one makes the file convertible, and its conversion keeps the
    first), which is H.264 of profile `Baseline`, `Constrained Baseline`, `Main` or
    `High`, HEVC of profile `Main`, VP8, VP9 of profile `Profile 0`, or AV1 of profile
    `Main`; its `pix_fmt` `yuv420p` or `yuvj420p`, or for AV1 also `yuv420p10le`; and
    not interlaced, its `field_order` absent, `progressive` or `unknown` (owner's
    choice: an interlaced video, `tt`, `bb`, `tb` or `bt`, is convertible and its
    conversion deinterlaces it). Each sound stream is AAC, MP3, Opus, Vorbis or FLAC.
    Any container holds any of these: the set promises no pairing beyond them.

### Converting

A file outside the set that the installed `ffmpeg` decodes is convertible, if it holds a
picture or a sound:

| A file that is | Becomes |
|---|---|
| A still picture stored without loss: TIFF, BMP, PSD, QOI, TGA, PNM, EXR, a lossless JPEG XL | PNG, with up to 16 bits a channel kept |
| Any other still picture: HEIC and HEIF (whatever codec they hold, raw video excepted), AVIF of more than 8 bits, a lossy JPEG XL, JPEG 2000 | AVIF: 8 bits, full chroma, at quality 95 ([measured](#measured-conversion-quality)) |
| An animation outside the set: APNG, animated AVIF, animated JPEG XL, animated HEIF | Animated WebP, lossless when the source is, with its transparency |
| A video with a stream or a container outside the set | MP4. A picture stream outside the set becomes AV1 (Main profile, 4:2:0) by SVT-AV1, at 10 bits when the source has more than 8 and at 8 otherwise; a sound stream outside it becomes Opus. A stream already in the set is copied, so a file whose streams are all in it (H.264 in MOV or MPEG-TS) is only repackaged; one in an AVI that has B-frames is encoded |
| Sound whose codec is in the set, in a container that is not: AAC as ADTS, Opus in WebM or Matroska, FLAC in Ogg | Repackaged without encoding again, into the container the set names for that codec; FLAC is encoded again as FLAC, without loss |
| Sound stored without loss: ALAC, WavPack, APE, TAK, AIFF, Windows Media Lossless, DTS-HD Master Audio, MPEG-4 ALS, DSD | FLAC (DSD at 24 bits and 88.2 kHz) |
| Any other sound: WMA, AC-3, DTS and the like | Opus in Ogg, at 80 kbit/s a channel (160 for stereo), at most 512 |

Owner's choices, 2026-12-16: PNG for a lossless picture and AVIF for a lossy one, over
AVIF for all and PNG for all; AV1 over VP9 (larger files, a far slower encoder, and
10-bit that Android does not promise) and over H.264 (x264 is GPL, which
[dependencies.md](dependencies.md) rules out, and the base runtime has no H.264
encoder); FLAC and Opus over FLAC for everything and over AAC.

- A JPEG XL is lossless when its header says its pixels are not XYB-encoded, which is
  what `jxlinfo` reports as "(possibly) lossless", and it does not hold a recompressed
  JPEG. A JPEG XL made from a JPEG is not XYB-encoded either, yet its picture was
  stored with loss, so it becomes AVIF and not a PNG several times its size; such a
  file has a `jbrd` box, or a frame coded with VarDCT (from the format's description;
  no file was tried). `ffprobe` says none of this, so the server reads the file's own
  header with code of its own (owner's choice, 2026-12-17, over the jxl-oxide crate
  and over taking every JPEG XL for lossless): its codestream's `xyb_encoded` bit, and
  whether its container holds a `jbrd` box. XYB-encoded or a `jbrd` box is lossy;
  anything else, a lossy frame that is not XYB-encoded included, is taken for lossless.
  Where the server cannot tell whether a picture was stored without loss, it becomes
  PNG. The reader is `formats::jxl::lossless`, given the file (read off the async threads): in a
  container it walks the boxes to a `jbrd` box (lossy) or the codestream (the `jxlc`
  box, or the first `jxlp`), then reads the SizeHeader and the ImageMetadata up to
  `xyb_encoded` by ISO/IEC 18181-1's bit layout; bytes that end first or do not parse
  cannot tell. It seeks over the boxes it does not want, at most 10,000 of them, so a
  codestream may start anywhere; of the codestream it reads at most 64 KiB.
- **Which conversion** (`formats::conversion`, from the `ffprobe` report, the probe's
  facts and, for a JPEG XL, its own header): a still HEIF or AVIF whose codec is not
  `rawvideo`, a still picture whose picture stream is `hevc`, `av1` or `jpeg2000`, or a
  lossy JPEG XL, becomes AVIF, any other a PNG; an animation
  becomes animated WebP, lossless unless it is `av1` or `hevc` (an animated AVIF or
  HEIF) or a lossy JPEG XL. An animated JPEG XL, which `ffprobe` names `jpegxl_anim`,
  is an animation. A video's and a sound's are below.
- Pictures are decoded at full size and encoded in-process by `image` (its PNG encoder;
  ravif for AVIF), so they need no encoder of ffmpeg's. `image` decodes what it can,
  with its ICC profile and its EXIF orientation; anything else `ffmpeg` writes as one
  PNG of the whole picture to a pipe, grey (`gray`, `ya8`, `gray16be`, `ya16be`) for a
  grey source and RGB (`rgb24`, `rgba`, `rgb48be`, `rgba64be`) for any other, 16 bits
  a channel when its pixel format has more than 8 (RGB packed in 12, 15 or 16 bits,
  such as `rgb565le`, counts as 8), with alpha when its pixel format has it or its
  alpha plane is a second stream (merged as a thumbnail's is, falling back to the
  picture alone), and turned as its display matrix says; that PNG carries the ICC
  profile ffmpeg found. An EXR's samples are linear light, and the server encodes them as
  sRGB itself: ffmpeg's decoder had an option for it, `-apply_trc`, which 9.1 lacks. An ICC profile whose colour space is not the
  picture's (RGB, or grey for a grey picture), such as CMYK, is dropped: carried into
  no PNG and used for no conversion to sRGB. A PNG conversion keeps 16 bits a channel. An
  AVIF's pixels are made 8-bit RGB or RGBA and converted to sRGB, those of a picture of
  more than 8 bits converted at 16 and cut to 8 after. A picture with no usable profile
  whose stream names Display P3, DCI-P3 or BT.2020 primaries, and no PQ or HLG
  transfer, is given a profile for them (made by moxcms, with sRGB's curve for DCI-P3, and for BT.2020 whose transfer is sRGB's):
  an AVIF is converted from it and a PNG embeds it. `ffmpeg`'s PNG of such a picture
  carries no profile (tried, 2026-12-28, ffmpeg 8.1.2). A still of high dynamic range is
  taken as it is. Animations, video and
  sound are converted by the `ffmpeg` program, with its `libwebp_anim`, `libsvtav1`,
  `libopus` and `flac` encoders ([dependencies.md](dependencies.md#server)); an
  animated WebP is `ffmpeg -c:v libwebp_anim` with `-lossless 1`, or `-quality 90` and
  `yuva420p` for one with alpha, `-loop 0`, read from its standard output. Its picture
  stream is the one of most frames (an animated AVIF's sequence, not its still item);
  a gray stream of the same size that follows it is its alpha plane, merged with
  `alphamerge`, falling back to the picture alone. `-fps_mode passthrough` and
  `-enc_time_base 1/1000` keep each frame's own delay, in WebP's milliseconds, and the
  conversion's version has the sum of its frames' delays as its `duration_ms`, read from
  the WebP's `ANMF` chunks.
- What is convertible therefore depends on the installed ffmpeg, its encoders as well
  as its decoders. A conversion whose encoder is missing fails for good, saying so.
- A conversion keeps the picture's size, frame rate and orientation. For a picture
  (owner's choices, 2026-12-17): a PNG embeds the source's ICC profile; an AVIF, whose
  encoder cannot carry one, has its pixels converted from that profile to sRGB (with
  moxcms, [dependencies.md](dependencies.md#server)), so a wide-gamut photo's colours
  are mapped into sRGB, over dropping the profile and over making such a picture a
  PNG; the orientation is applied to the pixels, and the conversion carries no EXIF or
  XMP, over copying EXIF into a PNG. An AVIF's quality is 95, at which the
  measured photos score 88.7 to 90.2 on SSIMULACRA2, about visually lossless, and each
  is smaller than its source (owner's choices, 2026-12-17: aiming at 90, over about
  80; then 95 over 98, the lowest that reaches 90 on every photo, at which a phone
  photo's AVIF is larger than its JPEG). An animation that is not lossless becomes animated WebP
  at libwebp's quality 90. For a video and a sound (owner's choices,
  2026-12-17): a video of high dynamic range stays so, its AV1 at 10 bits with its
  transfer, primaries and HDR metadata passed through, over tone-mapping it to 8-bit
  SDR; every sound stream is kept, copied or converted, text subtitles (SubRip, ASS,
  WebVTT) become MP4's `mov_text` and picture subtitles (PGS, DVD) are dropped, and
  chapters and tags are kept, over keeping no subtitles and over keeping the first
  sound alone; a sound keeps its tags, and its cover art where its new container
  carries one (FLAC, M4A, MP3), and when a page's default version has no cover art its
  thumbnail is made from its original's ([Derivatives](#derivatives)), over making
  lossy sound Opus in MP4, which the set does not hold. The fields the probe reads are read from
  the file as it was added, before it is converted. SVT-AV1's preset and quality were
  measured on the owner's desktop ([Measured video conversion](#measured-video-conversion)).
- **A video's conversion** (`formats::VideoPlan`, stream by stream, each by its index in
  the file): an MP4 (`-f mp4 -movflags +faststart`), with the file's tags and chapters
  (`-map_metadata 0 -map_chapters 0`). A copied HEVC is tagged `hvc1` (`-tag:v hvc1`),
  which Apple's players want.
  - The first picture stream that is not an attached picture is copied when it is in
    the set (as [the set](#the-set) judges a picture stream: codec, profile, pixel
    format, not interlaced), is not VP8, which MP4 does not hold, and does not have
    B-frames in an AVI (`has_b_frames` over 0). AVI holds no presentation times, so a
    copy would show such frames in the order they are decoded, and neither `-fflags
    +genpts` nor `dts2pts` makes the right times (tried, 2026-12-28;
    [decision 0162](../decisions/0162-an-avis-picture-with-b-frames-is-encoded-again.md)). Its encode starts at 0 with the sound
    (`setpts=PTS-STARTPTS`), not the frames late that the reordering makes it. Otherwise it is
    encoded by `libsvtav1` at `convert::AV1_PRESET`, `convert::AV1_CRF` and `lp=3`
    (`-svtav1-params`), with a side under 4 pixels scaled to 4, which SVT-AV1 needs (and then not deinterlaced: `bwdif` refuses the size), as
    `yuv420p10le` when its pixel format holds more than 8 bits a channel and `yuv420p`
    otherwise, through `bwdif=mode=send_frame` when it is interlaced (one frame for
    each frame, so the frame rate is kept), with its colour primaries, transfer, matrix
    and range passed on where `ffprobe` knows them and ffmpeg's options name them
    (`formats::colour_tags`): not `reserved` or `unknown`, and for an RGB source
    (`gbr`) neither its matrix nor its range, which describe RGB and not the YUV it
    becomes. An HDR source's
    mastering display and content light level are passed through by ffmpeg's
    `libsvtav1` from the decoded frames' side data, with nothing asked of it (the HDR
    test reads them on the conversion's first frame).
    Other picture streams and attached pictures are dropped.
  - Each sound stream is kept: copied when it is AAC, MP3, Opus or FLAC, and otherwise
    encoded as Opus (`libopus`) at 80 kbit/s a channel, at most 512 kbit/s (stereo when
    `ffprobe` gives no count). Vorbis becomes Opus: MP4 holds none. Every Opus encode,
    a sound's too, is given the layout libopus takes for its channel count
    (`-filter:a:<n> aformat=channel_layouts=...`: mono, stereo, 3.0, quad, 5.0, 5.1, 6.1,
    7.1; more than eight channels mixed down to 7.1), since it refuses any other, such
    as AC-3's `5.1(side)`.
  - Text subtitles (`subrip`, `ass`, `ssa`, `webvtt`, `mov_text`, `text`) become
    `mov_text`; other subtitles, and data and attachment streams, are dropped.
- **A sound's conversion** (`formats::SoundPlan`): its first sound stream alone, with the
  file's tags and that stream's, which is where Ogg and Matroska keep them
  (`-map_metadata 0 -map_metadata:g 0:s:<stream>`; the file's win where both have one),
  less the old container's own fields that come with them (`handler_name`,
  `vendor_id`, `language`, `encoder`, `major_brand`, `minor_version`,
  `compatible_brands`, each cleared with `-metadata:g <key>=`; the new muxer writes its
  own `encoder`).
  - Repackaged (`-c:a copy`): AAC into M4A (ffmpeg's `ipod` muxer, `.m4a`,
    `audio/mp4`, `-movflags +faststart`); Opus into Ogg (`.opus`) and Vorbis into Ogg
    (`.ogg`), both `audio/ogg`; MP3 into MP3 (`.mp3`, `audio/mpeg`).
  - Stored without loss (`flac` not in a FLAC file, which copied would carry no length;
    `alac`, `wavpack`, `ape`, `tak`, `tta`, `shorten`, `mlp`, `truehd`, `wmalossless`,
    `mp4als`, `dts` of a profile that starts `DTS-HD MA`, `dst`, `dsd_*`, any `pcm_*`,
    AIFF's included): FLAC, its sample format kept where FLAC holds it (16 bits as 16,
    24 as 24), `.flac`, `audio/flac`. DSD (`dst` and `dsd_*`) has no sample format to
    keep: it becomes 24 bits at 88,200 Hz (`-sample_fmt s32 -ar 88200
    -bits_per_raw_sample 24`).
  - Anything else: Opus in Ogg (`.opus`) at the bit rate above.
  - Its attached pictures go into FLAC, M4A and MP3, PNG and JPEG copied and any other
    encoded as PNG (`-c:v:<n> copy` or `png`, `-disposition:v attached_pic`); Ogg gets
    none. When a sound with a picture to encode fails for good, it is converted once more
    without the pictures to encode: `ffmpeg` may not decode one.
- **Load** (owner's choice, 2026-12-28): every `ffmpeg` a conversion runs has a low
  priority, niceness 10 on Unix (set as it starts) and `BELOW_NORMAL_PRIORITY_CLASS` on
  Windows, so that it gives way to the rest of the machine; an SVT-AV1 encode takes
  `lp=3`, and an AVIF's encoder half the cores, at least one (`image`'s `rayon` feature):
  ravif encodes the colour and the alpha side by side, so a picture with alpha gives each
  a quarter. A 12 MP phone photo took 7.6 s on one thread and 2.3 s on 6, for a file of the
  same size (0.98 MB; release build, one run each, 2026-12-28). The encoder runs in the
  server, at its own priority. The thumbnails' `ffmpeg` is left as it is.
- **Running it**: one `ffmpeg` (`-v error -nostdin`, with `SVT_LOG=1` so that SVT-AV1
  prints only its errors) writes the staged file and reports
  progress on its standard output ([Jobs](#jobs)); the conversion's size and duration
  are then read from it by `ffprobe`. A missing encoder, or a file `ffmpeg` fails on,
  fails the job for good, which refuses the page `not_convertible`.
- **Refused**, as neither: a file with no picture and no sound (a zip, a text file); a
  file ffmpeg cannot decode; SVG, which has no one size to convert to; PDF, comic
  archives and e-books, for now.

### Measured conversion quality

Measured on 2026-12-17 by the throwaway `convert-avif-quality` spike, on the owner's
desktop as [the thumbnails' cost](#measured-thumbnail-cost) was (AMD Ryzen 5 5600X, 6
cores, 12 threads; in the dev container; another build running, load average about 3),
with the same eight CC0 sources at full size. Each source is decoded as a conversion
decodes it (oriented, its ICC profile converted to 8-bit sRGB with moxcms 0.8.1),
encoded by image 0.25.10's `AvifEncoder` (ravif 0.13.0, 8-bit 4:4:4) at speed 8 with
the encoder's default threads, decoded again by ffmpeg 8.1 (dav1d), and scored with
SSIMULACRA2 (ssimulacra2 0.5.1) against the decoded source, alpha composited over mid
grey. One run each. The spike and its raw results are in commit `eda62a4`
(`spikes/convert-avif-quality/`), deleted in the commit after this section.

SSIMULACRA2 at each quality; for the five photos the AVIF's size and encode time at 95:

| Source | 80 | 85 | 88 | 90 | 92 | 95 | At 95 |
|---|---|---|---|---|---|---|---|
| small-1280.jpg, 1.2 MP | 77.6 | 83.4 | 86.2 | 88.2 | 89.8 | 92.2 | 0.61 MB (JPEG 0.49 MB), 1.5 s |
| phone-12mp.jpg | 72.5 | 79.7 | 83.0 | 84.9 | 86.5 | 88.7 | 5.1 MB (JPEG 5.7 MB), 11.8 s |
| camera-24mp.jpg | 71.9 | 79.4 | 83.0 | 85.4 | 87.2 | 90.2 | 6.4 MB (JPEG 12.1 MB), 19.5 s |
| large-45mp.jpg | 69.9 | 77.5 | 81.3 | 83.9 | 86.0 | 89.2 | 26.1 MB (JPEG 54.0 MB), 63.1 s |
| alpha-photo-31mp.png | 75.5 | 81.3 | 84.1 | 85.8 | 87.4 | 89.3 | 2.3 MB (PNG 15.1 MB), 22.2 s |
| alpha-small.png | 89.3 | 91.3 | 92.9 | 93.2 | 93.8 | 94.8 | |
| screenshot.png | 84.3 | 86.8 | 88.3 | 88.8 | 89.4 | 89.9 | |
| logo-alpha.png | 93.8 | 94.0 | 94.2 | 94.2 | 94.2 | 94.2 | |

Above 95, for two of them:

| Source | 96 | 97 | 98 | 99 | 100 |
|---|---|---|---|---|---|
| small-1280.jpg | 92.8 | 93.5 | 94.2 | 94.7 | 95.3 (1.6 MB) |
| phone-12mp.jpg | 89.0 | 89.5 | 90.0 (6.7 MB) | 90.4 | 90.7 (11.1 MB) |

No quality up to 95 reaches 90 on every photo, and 98, the lowest that does, makes a
phone photo's AVIF larger than its JPEG; quality 100 itself stops near 91 on that photo,
so the 8-bit round trip, not the setting, bounds the score. The photos are JPEGs, lossy
already, scored against their own decoded pixels. **The quality is 95**
(`convert::AVIF_QUALITY`, owner's choice, 2026-12-17), at speed 8 (`convert::AVIF_SPEED`).

### Measured video conversion

Measured on 2026-12-17 by the throwaway `convert-av1` spike, on the owner's desktop (AMD
Ryzen 5 5600X, 6 cores, 12 threads; in the dev container; ffmpeg 8.1.2 with SVT-AV1's
library 4.1). The desktop was under other load besides the encoder: the load average
ran from 6 to 23, median 16, so the speeds may read low. Five CC clips the owner
approved, each 1080p VP8 or VP9 WebM of 2.4 to 27.5 Mbit/s: 20 s from the middle of
each (the two of 15 s whole) cut into lossless FFV1 so that decoding the source is not
timed, then encoded by `ffmpeg -c:v libsvtav1` (8-bit `yuv420p`, the encoder's default
threads, nothing else running of the spike's own) at presets 4 to 12 and CRF 20 to 44,
timed by wall clock, and 20 frames sampled evenly scored with SSIMULACRA2
(ssimulacra2 0.5.1) against the FFV1. One run each. The spike and its raw results are in
commit `3f0c6ed` (`spikes/convert-av1/`), deleted in the commit after this section.

Encode speed against real time (the clip's own frame rate), lowest to highest over the
seven CRFs:

| Preset | Caminandes (24 fps) | Dustforce | Japanmakaken | Mudpot | Rio Grande |
|---|---|---|---|---|---|
| 4 | 1.20 to 1.30 | 0.77 to 0.92 | 0.79 to 0.83 | 0.75 to 0.90 | 0.54 to 0.70 |
| 6 | 2.12 to 2.27 | 1.42 to 1.52 | 1.31 to 1.40 | 1.37 to 1.41 | 1.07 to 1.26 |
| 8 | 3.35 to 3.70 | 2.60 to 2.80 | 2.29 to 2.53 | 2.25 to 2.66 | 1.70 to 1.99 |
| 10 | 4.74 to 5.18 | 3.88 to 4.49 | 3.14 to 3.47 | 2.47 to 2.95 | 2.43 to 2.81 |
| 12 | 5.12 to 5.39 | 4.16 to 4.66 | 3.11 to 3.69 | 2.83 to 3.01 | 2.59 to 3.02 |

At preset 6, the mean SSIMULACRA2 of the sampled frames and the bit rate:

| CRF | Caminandes | Dustforce | Japanmakaken | Mudpot | Rio Grande |
|---|---|---|---|---|---|
| Source | 2.4 Mbit/s | 3.8 Mbit/s | 5.0 Mbit/s | 7.1 Mbit/s | 27.5 Mbit/s |
| 4 | 90.5, 17.1 Mbit/s | 88.7, 27.6 | 88.5, 36.7 | 90.5, 48.0 | 89.4, 97.0 (0.98x) |
| 10 | 86.9, 6.8 | 83.4, 11.3 | 82.6, 12.0 | 85.8, 19.8 | 83.9, 44.0 |
| 14 | 85.3, 4.6 | 80.3, 7.9 | 79.2, 8.0 | 83.2, 13.8 | 80.4, 30.4 |
| 20 | 83.1, 3.0 | 76.0, 4.9 | 74.5, 4.9 | 79.2, 9.0 | 75.2, 18.3 |
| **24** | **82.0, 2.4** | **73.2, 3.9** | **71.6, 3.7** | **76.9, 7.1** | **72.0, 13.5** |
| 28 | 80.1, 1.7 | 68.8, 2.8 | 67.5, 2.6 | 73.2, 5.2 | 67.2, 8.5 |
| 32 | 78.2, 1.2 | 64.4, 2.1 | 63.0, 1.9 | 70.1, 3.9 | 62.6, 5.4 |
| 36 | 76.0, 0.9 | 59.1, 1.6 | 57.9, 1.4 | 65.7, 3.0 | 57.7, 3.7 |
| 40 | 73.9, 0.7 | 53.4, 1.2 | 52.8, 1.1 | 61.0, 2.3 | 52.7, 2.6 |
| 44 | 71.2, 0.5 | 47.1, 0.9 | 46.9, 0.8 | 55.3, 1.7 | 46.8, 1.9 |

(CRF 4, 10 and 14 are from a second run at preset 6 only.) The rule set beforehand
(owner's choice) was the slowest preset that encodes every 1080p clip at least as fast
as it plays, and at it the highest CRF at which every clip's sampled frames average at
least 85. Preset 6 is that preset; but at it no CRF from 20 to 44 reaches 85 on every
clip, and 85 takes about CRF 5 to 9, files several times their sources. **Preset 6,
CRF 24** (`convert::AV1_PRESET`, `convert::AV1_CRF`; owner's choice, 2026-12-17, over
CRF 20, over keeping 85 at about CRF 8, and over CRF 28): its lowest clip mean is 71.6,
at 2.4 to 13.5 Mbit/s, none above its source's own bit rate. The scores are against
sources that are lossy already. The clips are VP8 and VP9: no phone HEVC or HDR clip was
measured, and a 10-bit encode's speed is not known.

`lp`, measured on 2026-12-28 on the same desktop with another build running: 4 s of
1080p `testsrc2` with noise at preset 6 and CRF 24, one run each. `lp` 2 took 8.1 s at
264 % CPU, 3 6.7 s at 390 %, 4 6.5 s at 438 %, 5 5.9 s at 476 % and 6 6.6 s at 430 %.

### From a file to a ready item

- The commit makes the item [processing](#items) and enqueues `probe`. The probe
  reads every version and, in the write that ends it, enqueues what its findings call
  for: a `convert` job for each page whose default version is outside the set, or
  `thumbnails` at once when none is. The write that ends an item's last `convert`
  enqueues `thumbnails`. So thumbnails are made of the file that has become the first
  page's default version, and the item is [ready](#jobs) when the last of its jobs has
  ended. An [original](data-model.md#items-and-their-files) is outside the set by
  definition and is never converted: a page that arrives with its original and its
  conversion, as an [import](#export)'s does, has nothing to convert.
- **`convert`**: one job per page to convert, one running at a time, since a video
  encode takes most of the machine ([Converting](#converting), "Load"). It writes the conversion through a `BlobWriter`, then in one
  write adds it as a version of the page, makes it the default, and marks the file
  that was added as the page's original ([Jobs](#jobs)). A video's or a sound's reports
  progress as any job does, for the upload list to show (owner's choice, 2026-12-16);
  a picture's reports none. A stop or a crash starts it
  over.
  A `job` event names its job and kind and no item, so a video's or a sound's
  `convert` also publishes a `converting` event ([Events](#events)) with the item,
  the time encoded and the whole length, to the streams a ready notice would reach,
  which the upload list ties to its row (owner's choice, 2026-12-17, over naming the
  item on `job` events, which go to every stream). A conversion stops when the server
  stops, and when its item is deleted for good ([Jobs](#jobs)). An item still processing
  cannot yet be cancelled by a call of its own (issue #407).
- **Refusing.** A page is refused when the probe finds that its file is neither in the
  set nor convertible, or still cannot have it read at its last attempt, and when its `convert`
  ends in any way but success: failed for good, or failed by the runner itself, at
  recovery after its attempts or as a kind it does not know. It goes by itself and the
  item is made of the rest ([Pages](#pages), [decision
  0169](../decisions/0169-a-new-item-is-made-of-the-files-that-are-fine.md)). The item is
  refused when no page is left, and when its `probe` fails for good (a missing `ffprobe`, a last
  attempt) or is failed by the runner, unless pages were [added](#pages) to it meanwhile,
  which it is then made of. A page added to an item is refused the same ways, its own
  `probe` failing for good included, and a ready item is not touched by it. So no item is
  ready whose default versions were not judged and found in the set. Only `thumbnails` may
  fail and leave its item to become ready (owner's choice, 2026-12-16, over keeping such
  an item processing and trying again at each start;
  [decision 0071](../decisions/0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)
  says what this replaces of decision 0057). A long encode cut off by a crash five
  times costs its page, and its file is added again.
  - The item, or the page, is deleted (it is processing or pending, so it is in no list),
    as [`purge`](#jobs) deletes one: its rows, its other jobs' work, and the `blobs` rows
    nothing else names. A probe that refuses a file deletes it in its own write,
    before its job ends, and then removes those blobs' files and thumbnails as purge
    removes them, under the store's `Removal`. A job that ends any other way but in
    success deletes it in the write that ends it, and the [ready sweep](#jobs) refuses
    an item whose `probe`, and a page whose `convert`, the runner
    ended itself: both leave the files to [`reconcile`](#jobs), which holds them and
    deletes them 30 days later (owner's choice, 2026-12-17, over the runner taking the
    store's `Removal` around an ending write).
  - The devices of the user who added it are told on the [event stream](#events), with
    the item and the reason: not media Hoard takes, or the library could not read or
    convert it. So is every other stream that would have been told of the item
    becoming ready: an upload that matched the item while it was processing waits for
    it ([Ingest](#ingest)), another user's included, and fails with it; the page it
    matched may also be refused by itself. The core's
    upload list shows that file as failed with the reason ([core.md](core.md)).
  - A commit that matched a ready item made no item and is not affected.
  - **The notice** (owner's choice, 2026-12-17, over a field on `items_changed`): an
    `item_refused` event ([Events](#events)) with the item, the reason and the device
    that committed it (or that added a page, when that page's job ended last), published
    once the refusing write commits, to the streams a ready notice would reach: every
    stream, or only those that see sensitive items when the item is sensitive. The reason
    is `not_media` (the file is not media Hoard takes: `ffprobe` refused it, or it holds
    no stream that counts, or it is an SVG) or `not_convertible` (the library could not
    read or convert it: no local file, a `probe` or a `convert` that failed for good or
    that the runner failed itself, a conversion that failed).
  - **A missed notice** (owner's choice, 2026-12-17, over no record and over keeping
    it forever): the refusing write keeps a row of the item's ID, the reason, whether
    it was sensitive, whether it was trashed and when (`refused_items`), and `GET /api/items/{id}` answers 410
    with the reason as its code ([Errors](#errors)) to whoever could have seen the
    item, a sensitive one only to those who see sensitive items. So a waiting upload
    learns the reason by the read it makes when its stream connects again, the
    sweep's refusals included, which no stream hears. `reconcile` deletes the rows
    older than 30 days.
- **The API.** A version says whether it is an original; a page's versions are listed
  default first, the original last. `Kind` has four values. A conversion and an
  original are addressed, checked and cached as any version's file is
  ([Media](#media)): a conversion's bytes are a blob, so its address never changes
  ([decision 0048](../decisions/0048-media-is-addressed-by-item-and-blob.md)).
- **Cost.** A converted page stores its conversion on top of its original. A picture or
  a sound converts in seconds. A 1080p video outside the set is encoded at least as fast
  as it plays on the owner's desktop ([measured](#measured-video-conversion)), so a long
  one is processing for up to as long as it lasts; one whose streams are in the set is
  repackaged in seconds.
- **No upgrade path** (owner's choice, 2026-12-16: nothing is released). A library made
  before the set is not converted; its files are added again to a new one. Migration
  `0017-four-kinds` deletes each item that has a version of the fifth kind `other`,
  with the `blobs` rows nothing else names; reconcile then holds their files and
  deletes them 30 days later (owner's choice, 2026-12-17). Items already ready are
  not judged again: a probe runs once, on a new item or an added page, and nothing probes
  an item again (owner's choice, 2026-12-17).

## Derivatives

- A thumbnail is the whole picture, cut to 2:1 from its middle when it is longer than
  that, so that a grid can show pictures whole in square tiles
  ([interaction.md](interaction.md#grids)).
- Thumbnails are AVIF in two sizes, 256 and 512 pixels on the long edge: 256 for dense
  grids and lists, 512 for larger and HiDPI tiles. A 2:1 picture keeps 128 or 256 pixels
  on its short edge. A picture is never made larger than its original's long edge; the
  2:1 cut-out of a longer picture may be enlarged up to that (owner's choice,
  2026-12-09). The full-screen viewer shows
  the file itself, so there is no screen-size preview; one can be added later as its own
  derivative if viewing huge pictures remotely is slow.
- Thumbnails are encoded with ravif (through `image`, which fixes 8-bit output) at speed
  8, quality 70, one thread per encode: SSIMULACRA2 63 to 78 on photos, about 44 KiB per
  item for both sizes ([measurements](#measured-thumbnail-cost),
  [decision 0011](../decisions/0011-avif-kept-after-measurement.md)). Building rav1e's
  assembly needs `nasm`; without it encoding is 2.5× slower.
- Still images are decoded by the `image` crate (JPEG, PNG, GIF, WebP, TIFF, BMP). What
  it cannot decode, AVIF, HEIC and JPEG XL among them, is decoded by the same
  `ffmpeg` that makes poster frames, for a thumbnail and for a
  [conversion](#converting) alike, so the server links no dav1d, libheif or JPEG XL
  decoder; which of those formats it reads depends on the ffmpeg installed
  (owner's choice, 2026-12-09,
  [decision 0046](../decisions/0046-ffmpeg-decodes-what-image-cannot-and-no-video-previews.md)).
- A video's thumbnail is a poster frame; an audio file's is its embedded cover art, and
  one without has none. Every page's default version gets thumbnails
  ([Pages](#pages)), which for a converted file is the conversion; when the conversion
  carries no picture (an Opus made from a sound with cover art) and the page has an
  original, the thumbnails are made from the original's (owner's choice, 2026-12-17).
  They are named by the default version's blob either way.
- There are no short video previews in v1: a video's tile is its poster-frame thumbnail.
  A design slice that wants previews (on hover, while scrubbing) chooses their format
  then (owner's choice, 2026-12-09, decision 0046).
- Video and audio are probed, and poster frames extracted, by spawning `ffprobe` and
  `ffmpeg`, which have to be installed beside the server and are found on the `PATH`.
  The GNOME runtime has them. A missing `ffprobe` fails a `probe` job for good, saying
  so.
- **Probing.** The `probe` job runs
  `ffprobe -v error -print_format json -show_format -show_streams` on each version's file
  (60 seconds at most, then a retry). Its error exit, 1, or a zero exit with no report it
  can parse, means the file is not media, which is not a failure: a page's default
  version of a processing item refuses its page ([Jobs](#jobs)), any other stays as
  committed. An `ffprobe` killed by a signal, or exiting with any other code, says
  nothing of the file: the job is retried, naming the status. The same report, with the kind read
  below, is judged against [the set](#the-set) (`formats::judge`). From the report:
  - The first video stream that is not an attached picture gives width and height, as
    they are shown: for a `video` the width is stretched by a stream's `sample_aspect_ratio`
    when it is not 1:1 (both parts above 0; rounded, at least 1; an animation's is not,
    since players and `image` ignore it); then, for a `video` or an `animation`, the two
    trade places when the display matrix (`side_data_list`, "Display
    Matrix", `rotation`; else the older `rotate` tag) turns it 90 or 270 degrees (the
    rotation rounded to the nearest 90). An `image` keeps its size, apart from a photo's
    EXIF orientation below, or a HEIF's or AVIF's own turn, so nothing is turned twice. With
    none and an audio stream the file is `audio`; with neither the commit's guess stays.
    A gif of more than one frame, or an apng (ffprobe's apng demuxer is used only for
    an animated PNG, and gives no frame count), is `animation`; the format `image2`, one
    ending `_pipe`, or a one-frame gif, is `image`; any other video stream is `video`.
    An AVIF, HEIC or HEIF reaches ffprobe as an MP4, so in the MP4 formats the
    `major_brand` tag decides first: `avif`, `heic`, `heix`, `heim`, `heis`, `mif1`,
    `avci`, `vvic` and `jpeg` (the last three hold H.264, VVC and JPEG)
    are `image` (`image/avif`, `image/heic`, `image/heif`); `avis`, `msf1` and `hevc` are
    `animation`; the format `ico` is `image`. An animated WebP is reported as 0 by 0
    with no frame count by an ffprobe before 9.0, so for a `webp_pipe` file the probe reads the first 30 bytes:
    a `VP8X` header with the animation flag makes it `animation`, its width and height
    the canvas. A later one names its format `webp_anim`, with its size. An AVIF, HEIC or HEIF that is an `image` may be made of tiles, each a
    stream of its own (an iPhone's are 512 by 512), so for these a second run,
    `ffprobe -show_stream_groups`, is read for its default "Tile Grid" group
    (`disposition.default`, the main picture), else its first, whose size replaces the stream's; when that run fails (an `ffprobe` before 7.0 has no such
    option) the stream's stays. Such an `image`'s width and height trade places when its
    primary item's `irot` property turns it a quarter (`embedded::quarter_turned`: `pitm`,
    then `ipma`'s associations among `ipco`'s boxes); its EXIF orientation only informs,
    and a file that does not parse is not turned. `ffprobe` 8.1 prints no display matrix
    for a tile grid, so the file is read. Duration, in milliseconds, is the format's, for video,
    audio and animation. A media type comes from a table of format names (and, for
    Matroska, codecs: `video/webm` when all are VP8, VP9, AV1, Opus or Vorbis; for Ogg,
    `video/ogg` when it has a picture stream; for the MP4 family, `audio/mp4` with sound
    only, else by `major_brand` `video/quicktime` (`qt`), `video/3gpp2` (`3g2…`),
    `video/3gpp` (`3g…`) or `video/mp4` (a QuickTime file without an `ftyp` box, which gives
    no brand, is `video/mp4` too); for ASF, `audio/x-ms-wma` or
    `video/x-ms-wmv` by the kind), which holds the convertible formats too; for a
    format not in the table the committed one stays.
  - What a picture, an animation or a video of the MP4 family says of itself
    (`hoard_server::embedded`; of a video only its XMP) is read
    in-process, each field from the first of these that has a value, trimmed, that is
    not blank:

    | Field | XMP | then IPTC | then EXIF |
    |---|---|---|---|
    | Title | `dc:title` | 2:05 | `XPTitle` |
    | Description | `dc:description` | 2:120 | `ImageDescription` |
    | Artist | `dc:creator`, all, joined with ", " | 2:80, all, joined with ", " | `Artist` |
    | Rating | `xmp:Rating`, 1 to 5, a decimal rounded; 0 and -1 are none | | |

    Keywords are every `dc:subject` of XMP, then every 2:25 of IPTC, each once, the
    first 1,000 ([Tags](#tags) says what they do). They are read from the first page's
    default version of a new item, so before any conversion. For a `video` the XMP comes
    before `ffprobe`'s tags for the texts and the rating, and after them for the date; for
    a picture or an animation it comes before them for both.

    An XMP text in several languages gives its `x-default`, else its first. A
    description that cameras write by themselves ("SONY DSC", "OLYMPUS DIGITAL CAMERA",
    DJI's `DCIM\` paths and the like, a constant list) is skipped in every source, since
    photo software copies it into XMP and IPTC, and the next is looked at. The date is
    the EXIF's (below), then XMP's `exif:DateTimeOriginal` and `photoshop:DateCreated`,
    IPTC's 2:55 with 2:60, and `xmp:CreateDate`; a part an XMP date lacks is the
    earliest, and a date without an offset is read in the commit's zone. One of XMP's or
    IPTC's in year 1 or before is none: `0001-01-01` is written for no date. From any
    source, EXIF and `ffprobe`'s tags included, a date outside 0001-01-02 to 9999-12-30
    UTC is none, and the next is looked at (`fields::DATES`,
    [data-model.md](data-model.md#fields)).
  - XMP is found in a JPEG (an APP1 segment), a PNG (an `iTXt` chunk that is not
    compressed), a WebP, a TIFF (tag 700), a HEIF or AVIF (the `meta` box's first item of
    type `application/rdf+xml`), a GIF (the application extension `XMP DataXMP` before the
    first image, without its 258-byte trailer) and a video of the MP4 family (a top-level
    `uuid` box `BE7ACFCB-97A9-42E8-9C71-999491E3AFAC`, else `moov` / `udta` / `XMP_`);
    IPTC in a JPEG (APP13, joined over segments) and a TIFF (tag 33723). A JPEG's extended
    XMP (APP1 segments, the parts of the GUID the standard packet's
    `xmpNote:HasExtendedXMP` names, all of them or none, at most 4 MiB) is a packet of its
    own that fills what the standard one lacks; keywords are the standard's, then its
    own. XMP in any other video or in a sound, sidecar files, and the properties for
    copyright, places and people, are not read. These files are anyone's: the reader seeks
    to what it wants and checks every length against the file, a packet over 4 MiB is
    none, a file is walked through 100,000 segments, chunks or boxes at most (a GIF's sub-blocks, a packet's text among them, through 4,194,304), and XMP
    with a DTD, over 100,000 nodes, over 1000 namespace declarations or over 5000 `=`
    between one `<` and the next is none (roxmltree copies the list of namespaces in scope
    for each element that declares one, which could take gigabytes, and compares an
    element's attributes pairwise). What does not parse says nothing, and is never an error.
  - A photo's EXIF is read in-process with kamadak-exif: `DateTimeOriginal`, else
    `DateTimeDigitized` (also where the first does not parse or is outside a date's
    range), with its offset tag when present, else in the commit's zone
    (UTC without one) ([decision
    0045](../decisions/0045-a-zoneless-date-is-read-in-the-clients-zone.md)); an
    orientation of 5 to 8 swaps the width and height read. Anything else comes from
    ffprobe's tags, the format's then the first audio stream's, ignoring case: `title`,
    `description` (then `com.apple.quicktime.description`), `artist`, `album` (which fills
    a sound's item only, not a video's or a picture's), and a date, the first of these that parses: QuickTime's
    `com.apple.quicktime.creationdate` (when the video was shot), a `date` that holds a
    moment, `creation_time` (when it was muxed), a `date` that is a year or a day. A
    moment is RFC 3339, or ISO 8601 with a `+hhmm` offset as Apple writes it; a year or a
    day is midnight in the zone. `ffprobe` names the
    `DESCRIPTION` of an Ogg or a FLAC `comment`, as it does a comment, so the probe reads
    it itself where the tags give no description (`embedded::vorbis`): the first
    non-blank `DESCRIPTION`, its name in any case, of a FLAC's comment block or of the
    second packet of an Ogg's first Vorbis, Opus or FLAC stream; an ID3v2 tag before either
    is read past. A comment block of over
    4 MiB is none, but its `METADATA_BLOCK_PICTURE`s are read past and do not count, up
    to 64 MiB in all. A `comment` is not a description.
  - A sound's cover ([decision
    0092](../decisions/0092-what-a-files-own-metadata-fills.md)) is its first attached
    picture that is a JPEG or a PNG, taken out as it is by `ffmpeg -map 0:<index> -c
    copy` (at most 64 MiB, 60 seconds). It becomes the item's `cover` attachment,
    `cover.jpg` or `cover.png`, its media type told by its first bytes; sounds with the
    same cover share its blob. It is taken from the file as added, so a converted sound
    has it whatever its new container holds. An item that is ready gets none.
  - Item-level fields come from the default version of the first page only, and only
    where empty: a value set by hand, before or after, is never overwritten. Keywords'
    tags are added beside those of the commit. A title, artist or album is cut at 1,000
    characters and a description at 10,000, wherever it came from, and then trimmed. The probe
    does not touch the item's changed date or changed by. Running it again changes
    nothing.

- **Thumbnails.** `hoard_server::thumbnails` has the store, the
  picture pipeline and the job.
  - *The store.* `Thumbnails::open(library)` makes `derivatives/` as above, after the
    blob store; `Server::open` holds it and `AppState` and the jobs' `Context` carry it.
    `path(&BlobId, Size)` is the file when it exists, `None` otherwise (what
    [`api::media`](#media) reads); `write` stages the bytes in `derivatives/tmp/` and renames
    them into place, with no fsync. `remove(&BlobId)` removes both sizes (one absent is
    fine), for `purge` and `reconcile`; `list(folder)` gives the blobs with at least one
    thumbnail in that folder, for `reconcile`, and skips and logs a name that is not one. There is no table: a file that exists is
    a thumbnail made, and duplicate items share it.
  - *The job* goes through the item's pages in order, reading of each its default
    version, and its original when it has one. An item gone (purged while
    processing included) is success with nothing to set or announce. A page
    whose two files both exist already (another item's job, or an earlier run, made
    them) is skipped, so a run again makes only what is missing. A blob not stored is a
    permanent failure. Otherwise the
    picture is decoded and both sizes are made and written (the server stopping is
    checked before each page and between sizes, and ends the run at once). A file with
    no picture (an audio file without cover art,
    random bytes) is decoded again from the page's original, if it has one and it is
    stored, and with no picture there either is success with nothing made. A page that
    fails does not keep the later pages from theirs: once all have been tried the job
    fails with the first failure's message, as retryable when any page's failure was,
    else for good. Its run publishes nothing and reports no progress: every ending
    but a requeue may make the item ready ([Jobs](#jobs)), and the runner publishes that
    notice once the ending's write has committed.
  - *The source.* The file is decoded by `image` first, with its EXIF orientation applied.
    The decoder's output is reserved against `image`'s default 512 MiB allocation limit
    before decoding (`image` does not do it itself), and a picture with no pixels or a
    panic inside a decoder counts as a failure; a file `image` cannot decode, or fails
    on, goes to ffmpeg: `ffmpeg -ss 1 -i <file> -map 0:v:0 -frames:v 1`, with the filter
    that squares the pixels (an anamorphic video is shown in its shape), cuts to 2:1 from
    the middle when longer, and only then scales down to at most 1024 px; the frame is a
    PNG on stdout (at most 64 MiB, 120 seconds, then a retry). When that gives no frame
    the same is run without `-ss`. An AVIF keeps its alpha as a second video stream: when
    the file's first bytes are an `ftyp` box with `avif` or `avis` among its brands and
    `ffprobe` shows a second picture stream in a `gray` format of the first's size,
    ffmpeg runs `-filter_complex "[0:v:0][0:v:1]alphamerge,<filter>,format=rgba"` in
    place of `-map 0:v:0 -vf <filter>`, so the frame is an RGBA PNG; a failed `ffprobe` is
    no alpha, and when the alpha command gives no frame the plain command runs as for
    any file. The `ftyp` box's 64-bit size and its size 0 (to the end) are read. (A video shorter than a second has no frame at 1 s;
    cover art has none after any seek.) A non-zero exit or no output at the second try
    is no picture. ffmpeg missing is a permanent failure, saying so, and only when the
    file needed it. ffmpeg applies a video's rotation itself.
  - *The pipeline.* A picture longer than 2:1 is cropped to 2:1 from its middle (a
    picture with no pixels is refused). Each size is resized with fast_image_resize
    (Lanczos3) so that the long edge is the size or the original's long edge if that is
    less (so a 2:1 cut-out of a long picture may be enlarged a little, never a picture
    as a whole), the short edge rounded and at least 1, then encoded with `AvifEncoder`
    at speed 8, quality 70, on one thread, and one more for the alpha: RGBA when the picture has alpha, else RGB.
  - Debug builds compile rav1e and ravif optimised (`[profile.dev.package]` in the
    workspace `Cargo.toml`), so tests encode in reasonable time.

### Measured thumbnail cost

Measured on 2026-12-06 by the throwaway `spike-avif-throughput` benchmark, on the
owner's desktop: AMD Ryzen 5 5600X (6 cores, 12 threads), 32 GB, Bazzite, in the Ubuntu
26.10 dev container, Rust 1.100.1, default release profile for the default x86-64
target (no `target-cpu=native`). Stack: image 0.25.10, whose AVIF encoder is ravif
0.13.0 over rav1e 0.8.1 with its assembly built (the `nasm` feature), 8-bit 4:4:4;
fast_image_resize 6.2.0, Lanczos3; lossy WebP from libwebp through libwebp-sys 0.14.5
at method 4, alpha lossless (libwebp's default). Quality is scored with SSIMULACRA2
(ssimulacra2 0.5.1) against the resized source, alpha composited over mid grey, which
hides some alpha errors; about 90 is visually lossless, 70 high, 50 medium. The
benchmark, its raw results and the list of sources are in commit `98c6c31`
(`spikes/avif-throughput/`), deleted in the commit after it.

Sources were eight CC0 files from Wikimedia Commons, read into memory first so disk is
not counted: a 1280×960 JPEG, JPEGs of 12, 24 and 45 MP, a 31 MP PNG photo with
transparency, a 1.4 MP PNG with transparency, a 2438×1254 PNG screenshot and a 4020×1601
PNG logo with transparency. Each timing is the median of up to five runs, one thread per
encode. For images with transparency ravif encodes the colour and alpha planes at the
same time, so those encodes can use two threads and their times understate CPU cost. The
desktop was in use during the runs (load average 2 to 10). Encode times repeated within
about 4 % between runs; decode and especially resize times were noisier.

**Decode and resize, per source (ms).** Resize is to one long edge from the full decode;
the range covers all target sizes and two runs.

| Source | Decode | Resize |
|---|---|---|
| 1280×960 JPEG | 6 | 1–3 |
| 12 MP JPEG | 80 | 8–15 |
| 24 MP JPEG | 159 | 20–28 |
| 45 MP JPEG | 598 | 26–118 (the same cell measured 49 and 118) |
| 31 MP PNG, transparency | 188 | 115–138 |
| 1.4 MP PNG, transparency | 6 | 2–3 |
| Screenshot PNG | 9 | 3–16 |
| Logo PNG, transparency | 25 | 10–17 |

**Per source, AVIF s8 q70 (the chosen setting), 256 / 512 px.** WebP bytes are
interpolated to the AVIF thumbnail's SSIMULACRA2 score.

| Source | Encode ms | KiB | SSIMULACRA2 | AVIF ÷ WebP bytes |
|---|---|---|---|---|
| 1280×960 JPEG | 59 / 208 | 16.9 / 50.3 | 73.8 / 72.6 | 0.69 / 0.83 |
| 12 MP JPEG | 44 / 166 | 8.8 / 35.1 | 68.0 / 64.9 | 0.94 / 0.93 |
| 24 MP JPEG | 39 / 135 | 6.9 / 21.6 | 77.6 / 74.8 | 1.03 / 0.96 |
| 45 MP JPEG | 48 / 171 | 7.5 / 28.7 | 66.5 / 63.0 | 0.91 / 0.94 |
| 31 MP PNG, transparency | 55 / 163 | 11.6 / 27.5 | 76.8 / 73.8 | 0.71 / 0.69 |
| 1.4 MP PNG, transparency | 35 / 239 | 13.0 / 38.1 | 85.3 / 86.2 | 0.67 / 0.65 |
| Screenshot PNG | 52 / 89 | 3.1 / 10.3 | 79.0 / 80.0 | 1.11 / 1.11 |
| Logo PNG, transparency | 25 / 69 | 5.0 / 10.1 | 84.0 / 86.5 | below WebP's range / 0.57 |

At q60 the photos score 4 to 8 points lower (12 MP: 61.7 / 57.0; 45 MP: 59.0 / 54.7).
Every source at every size and setting is in the raw results.

**Encode time (ms) and size (KiB), mean over the sources, by long edge.** AVIF speed is
rav1e's 0 to 10 (10 fastest); quality is ravif's 1 to 100. Score is the mean
SSIMULACRA2, which the logo, the small transparent PNG and the screenshot pull up; the
photos score lower (see above). The 1600 column covers six sources, since the two small
ones are not upscaled.

| Setting | 256 | 384 | 512 | 768 | 1024 | 1600 | Score at 512 |
|---|---|---|---|---|---|---|---|
| AVIF s4 q60 | 72 ms, 7.3 | 133, 13.7 | 220, 21.8 | 444, 42.2 | 772, 68.6 | 1604, 130 | 70.6 |
| AVIF s4 q80 | 237, 9.8 | 445, 18.7 | 761, 30.0 | 1522, 59.3 | 2671, 96.8 | 5233, 192 | 80.2 |
| AVIF s6 q50 | 41, 6.3 | 67, 11.6 | 113, 18.4 | 238, 35.4 | 410, 57.2 | 851, 105 | 64.1 |
| AVIF s6 q60 | 53, 7.5 | 95, 14.2 | 164, 22.5 | 348, 43.7 | 605, 70.7 | 1292, 131 | 70.1 |
| AVIF s6 q70 | 58, 9.0 | 99, 17.1 | 189, 27.2 | 368, 53.3 | 648, 86.6 | 1358, 164 | 75.3 |
| AVIF s6 q80 | 66, 10.6 | 105, 20.3 | 183, 32.6 | 390, 64.2 | 681, 104 | 1564, 199 | 79.6 |
| AVIF s8 q50 | 32, 6.4 | 50, 11.9 | 89, 18.8 | 235, 36.3 | 312, 58.5 | 690, 107 | 64.0 |
| AVIF s8 q60 | 44, 7.6 | 77, 14.4 | 137, 23.0 | 326, 44.7 | 505, 72.2 | 1121, 133 | 70.0 |
| AVIF s8 q70 | 44, 9.1 | 82, 17.3 | 155, 27.7 | 308, 54.4 | 537, 88.3 | 1155, 166 | 75.2 |
| AVIF s8 q80 | 51, 10.7 | 94, 20.6 | 148, 33.1 | 315, 65.4 | 533, 106 | 1168, 201 | 79.7 |
| AVIF s10 q60 | 16, 9.1 | 25, 17.3 | 41, 27.3 | 82, 52.6 | 139, 84.1 | 312, 152 | 69.3 |
| AVIF s10 q70 | 16, 10.9 | 27, 20.8 | 43, 32.8 | 84, 63.8 | 145, 102 | 324, 188 | 74.3 |
| WebP q40 | 4, 9.5 | 9, 18.0 | 13, 28.4 | 27, 54.9 | 46, 88.0 | 141, 154 | 67.4 |
| WebP q50 | 4, 10.3 | 9, 19.5 | 14, 31.1 | 28, 60.3 | 48, 96.9 | 144, 173 | 71.3 |
| WebP q60 | 5, 11.0 | 10, 21.1 | 16, 33.7 | 30, 65.9 | 54, 106 | 146, 190 | 74.3 |
| WebP q75 | 5, 12.3 | 11, 23.6 | 16, 38.1 | 31, 74.8 | 53, 121 | 162, 223 | 78.3 |

Speeds 4, 6, 8 and 10 were each run at qualities 50, 60, 70 and 80, and WebP at 20 to
90; the rows above are the useful ones. Speed barely changes the score at a given
quality; it trades time against bytes. Speed 4 at quality 80 is three times slower than
at 70.

**AVIF against WebP at the same score.** For each source and size, the WebP size and
time were interpolated to the AVIF thumbnail's SSIMULACRA2 score; the ratios are means
over the sources.

| AVIF setting | AVIF bytes ÷ WebP bytes (256 / 512 / 1600) | AVIF time ÷ WebP time |
|---|---|---|
| s4 q60 | 0.76 / 0.75 / 0.71 | 15–21× |
| s6 q60 | 0.79 / 0.79 / 0.74 | 12–16× |
| s6 q70 | 0.81 / 0.82 / 0.77 | 12–14× |
| s8 q60 | 0.79 / 0.80 / 0.76 | 10–13× |
| s8 q70 | 0.82 / 0.84 / 0.79 | 9–11× |
| s10 q60 | 1.00 / 1.01 / 0.96 | 3–5× |

The saving depends on content: at s8 q70, opaque photos range from 9 % smaller to 3 %
larger, images with transparency are 29 to 43 % smaller, and the screenshot is 11 %
larger. Over the library mix below, a 256+512 item is 43.8 KiB in AVIF against 49.7 KiB
in WebP at the same scores, 12 % smaller. The transparency figures favour AVIF partly
because its alpha is lossy at the colour quality while libwebp's is lossless. Whether
4:2:0 chroma, which ravif does not offer, would help photos was not tested.

**Throughput, whole items.** Each item is decoded from memory, resized to each size of
the ladder and encoded; workers are threads, each taking the next item. Peak memory is
the process's resident peak, including the sources held in memory (about 88 MB for all
eight, 10 MB for the 12 MP JPEG alone). Runs lasted 5 to 26 seconds for the two-size
ladders and 39 to 142 for the three-size one. The load average before each run ranged
from 1.2 to 6.4, mostly the decaying load of the previous run, so the counts above one
worker carry more noise than the single-thread timings.

| Ladder, setting | 1 worker | 2 | 4 | 6 | 8 | 12 |
|---|---|---|---|---|---|---|
| 256+512, AVIF s6 q60, all eight sources | 2.6 items/s, 416 MB | 4.5, 523 | 7.1, 757 | 7.8, 984 | 10.1, 1185 | 10.9, 1621 |
| 256+512, AVIF s8 q60, all eight | 2.8, 421 | 5.1, 531 | 8.5, 782 | 10.8, 977 | 11.4, 1213 | 13.0, 1586 |
| 256+512, WebP q50, all eight | 5.0, 381 | 9.3, 589 | 17.4, 826 | 23.5, 1089 | 25.9, 1482 | 27.9, 1975 |
| 256+512+1600, AVIF s6 q60, all eight | 0.62, 690 | 0.96, 854 | 1.5, 1175 | 1.6, 1414 | 1.8, 1640 | 2.0, 1862 |
| 256+512, AVIF s6 q60, 12 MP JPEG only | 3.0, 111 | 5.4, 168 | 9.8, 258 | 12.5, 351 | 13.5, 454 | 15.2, 619 |

- Twelve workers gave 4.2 to 5.1× one worker for AVIF and 5.6× for WebP; six workers
  gave most of that (4.2× for the 12 MP photo). Why AVIF scaled less was not isolated:
  the runs were short and shared the machine.
- Memory per worker is roughly the decoded original: about 45 MB for a 12 MP JPEG and up
  to about 130 MB for the 31 and 45 MP sources. The encoder's own memory is small.
- Without rav1e's assembly (a build without `nasm`) AVIF encodes are 2.5× slower and a
  256+512 item about 2× slower (12 MP photo, s6 q60: 333 ms against 686 ms per item).

**First-time generation, estimated.** Single-thread cost per item, weighted for a
library of 60 % 12 MP photos, 10 % 24 MP, 5 % 45 MP, 15 % small JPEGs, 5 % screenshots
and 5 % images with transparency, divided by the speed-up measured with all 12 threads
busy (4.2 to 5.1×; for the ladder with 1600, 3.3 to 5.1×; WebP measured 5.6×, and 4.2×
is used as its lower bound). Sources smaller than a ladder size are costed at their
largest measured size, so the ladder with 1600 is slightly underestimated.

| Ladder, setting | ms per item, one thread | KiB per item | 100k items | 1M items |
|---|---|---|---|---|
| 256+512, AVIF s8 q70 (chosen) | 335 | 43.8 | 1.8–2.2 h | 18–22 h |
| 256+512, AVIF s8 q60 | 319 | 35.5 | 1.7–2.1 h | 17–21 h |
| 256+512, AVIF s6 q60 | 362 | 35.1 | 2.0–2.4 h | 20–24 h |
| 384+768, AVIF s8 q60 | 594 | 76.8 | 3.2–3.9 h | 32–39 h |
| 256+512+1600, AVIF s8 q70 | 1649 | 332 | 9–14 h | 3.7–5.8 days |
| 256+512, WebP q60 (about the scores of AVIF s8 q70) | 142 | 47.5 | 0.7–0.9 h | 7–9 h |

Video items, ffmpeg poster frames, HEIC, JPEG XL and AVIF originals, reading originals
from disk and any other machine were not measured; a low-power always-on server would be
several times slower.

**A page of an item**, measured on 2027-01-01 by the ignored test `what_a_page_costs`
(`tests/thumbnails.rs`) on the same desktop, in the Ubuntu 26.10 dev container, Rust
1.101.0, release profile: one item of 100 different 12 MP JPEGs (3.3 MB each), its
`thumbnails` job timed from running to gone. The machine's load average was between 3
and 6.

| Per page | Measured |
|---|---|
| Time, both sizes: decode, resize, encode and write | 235 ms (23.5 s for the item) |
| 256 px | 2.1 KiB (1.9 to 2.3) |
| 512 px | 6.5 KiB (5.5 to 7.1) |

The job takes the pages one after another, so at that rate an item of `ITEM_PAGES`
(1,000) such pages takes about 4 minutes and holds one of the two `thumbnails` jobs
that run at once. The pictures are `ffmpeg`'s `testsrc2` with noise, which leaves
little detail at thumbnail size: photographs take more bytes, about 44 KiB for both
sizes in the mean above, and more time, about 335 ms there, so the times here, the
estimate for 1,000 pages included, are low for them.

## HTTP API

- Plain HTTP with JSON bodies, resource-style. Every path starts with `/api`, which
  leaves the rest of the origin to the later web client and share links (owner's choice,
  2026-12-08).
- Request and response types live in the `hoard-api` crate, used by both server and core.
  An [OpenAPI document](#openapi-document) is generated from them and checked into the
  repository; the check command fails if it is stale.
- Input is validated at the boundary. Errors use [one shape](#errors) with a stable
  machine-readable code; status codes mean what they say.
- What a grid shows (the All view, search results, a collection's or tag's contents) is
  fetched by position: offset and limit in, that range of the grid's contents and the
  total count out
  ([decision 0014](../decisions/0014-grid-fetched-by-position.md)). The children of a tag
  or a collection are ranges by position too ([Tags](#tags),
  [Collections](#collections)); users, devices, custom fields and (designed) the invites that are waiting are returned whole, and
  tag suggestions are the best few up to a limit. No list uses a cursor ([decision
  0105](../decisions/0105-no-list-uses-a-cursor.md)).
- Grids of items, the snapshot and the item operations are under [Grids](#grids) and
  [Items](#items).
- A time is an integer of milliseconds since the Unix epoch, UTC, as the database keeps
  it, in a field named `*_at` (owner's choice, 2026-12-08, over RFC 3339 strings: no
  parsing or time crate on either side).
- Edits are operations (add this tag, remove that one), never whole-object replacement.
- `GET /api/server-info` returns
  `{"api_version": 1, "server_version": "0.2.0", "library_name": "lounge",
  "library_id": "<32 hex>"}`. `library_id` is [the library's identity](#database-access),
  which a client keeps at pairing and knows the library by, whatever address it is
  reached at.
  `api_version` is `hoard_api::API_VERSION`, one integer raised only by a change that
  breaks existing clients; an addition does not raise it. A client built for version N
  that meets a server reporting more than N says to update the app, and one reporting
  less, to update the server. `server_version` is the version the build shows
  (`hoard_api::VERSION`, [tooling.md](tooling.md#the-version-a-build-shows)), which
  `hoard-server --version` prints too; it is for display and bug reports, and clients do
  not compare it (owner's choice, 2026-12-08).
  `library_name` is what a person recognises the library by: the host's name (Linux's
  `/proc/sys/kernel/hostname`, trimmed), or `Hoard` when that cannot be read or is
  blank, read when the server opens the library. An admin will change it
  ([Library settings](#library-settings), designed and not built), and it is then
  kept in the library and no longer follows the host.
- Unversioned paths until a consumer needs a second version.

### Grids

`GET /api/places/all/items`,
`/api/places/inbox/items` and `/api/places/trash/items` answer a range of the place:

| Query | |
|---|---|
| `offset` | Items to skip, default 0 |
| `limit` | 1 to 500, default 100; with `only=ids`, 1 to 10,000, default 1,000 |
| `only` | `ids` answers the range's IDs alone ([The IDs of a range](#many-items-at-once)); left out, its items |
| `sort` | A sort as `hoard_api::Sort` writes it ([search-and-viewing.md](search-and-viewing.md#query-language)): `<key>:asc` or `<key>:desc` by any field, built-in or custom, its key compared as `names::fold` compares it, ignoring case and surrounding whitespace (owner's choice, 2026-12-11; a space after the direction is refused); `random:<seed>`, a seed from 0 to 4294967295; `collection` in a regular collection; `trashed:asc` or `trashed:desc` in the Trash. The place's default when left out: `added:desc`, `collection` in a regular collection, `trashed:desc` in the Trash |
| `until` | The snapshot of an earlier range of the same grid |

The answer is `total`, `offset`, `sort` (the sort in force, its key as the library
spells it: a built-in key in lowercase, a custom field's as defined), `default_sort`
(the place's), `until` and `items`, each with its ID, kind, title, the file name and
duration of its first page's default version, `file` (that version's blob as `b3:` and
64 hex digits, the one its thumbnail is made from; null for an item with no page), its
page count, `has_original` (whether that page keeps the file as it was added beside its
conversion, [Converting](#converting); false for an item with no page), `sensitive`
and `sort_value`: the
item's value for the sort's key as a `FieldValue` (a string, a number, an integer or a
boolean; a date in milliseconds, a choice's or a user's name, a kind's name), the
item's position in `collection`, and null when it has no value and in random. A client
learns the sortable fields from `GET /api/fields` and the built-in keys, so a grid
answers no list of sorts. A thumbnail's address is made of the item's ID and `file`
([Media](#media)). Every grid and search answer builds its items in
`items::grid::grid_items`, which reads `file` with the kind, file name, duration and `has_original`.

- **What is sensitive.** Each item of a range says whether it is `sensitive`, so that
  a tile can show it
  ([decision 0115](../decisions/0115-a-tile-shows-that-its-item-is-sensitive.md)).
  Only a caller who sees sensitive items is ever answered a sensitive one, so for
  anyone else it is always false. Every place's index already holds the column.
- **A Trash not all seen.** A range of the Trash, for a caller with `empty_trash`, has
  `unseen`: true when the Trash holds a [ready](#items) sensitive item and the caller
  does not see sensitive items, read in the range's transaction ([decision
  0117](../decisions/0117-the-library-tells-an-admin-of-a-trash-they-do-not-see-all-of.md),
  issue #316; `items::grid::unseen`). It is not bounded by the range's `until`, because
  an emptying is not. An emptying also deletes processing items, which `unseen` does not
  count, because no place shows one yet. It is false for a caller who sees sensitive
  items, and absent in every other place, in a search, in an answer of IDs and for a
  caller without `empty_trash`. No notice reaches such a caller's stream when a hidden
  item is trashed or restored, so the value is as fresh as the read. A client reads the
  Trash's range again when a `purge` job ends, whose `job` notices do reach it, so the
  value is right after an emptying.
- **IDs alone.** `only=ids` answers a range's IDs alone
  ([The IDs of a range](#many-items-at-once)). The OpenAPI document shows both answers
  of each grid and search, as `hoard_api::GridAnswer`.
- **A slideshow asks nothing new** (`design-gnome-slideshow-playing`, 2026-12-29,
  [core.md](core.md#a-slideshow)): it reads ranges of a place, a search or a
  collection as a grid does, in the grid's sort or in `random:<seed>`, and every
  item it plays one at a time, as a viewer reads the item it shows. Its soundtrack is a collection's range in its default order, regular or smart.
- **The places.** All holds every item not in the Trash, the Inbox's included; the Inbox
  every untrashed item in it; the Trash every trashed item; a tag's place
  (`items::grid::Place::Tag`, [Tags](#tags)) every untrashed item carrying that tag itself; a collection's place
  (`items::grid::Place::Collection`, [Collections](#collections)) every untrashed item in
  that regular collection itself.
  All, the Inbox, a tag's place and a collection's need `view`, the Trash `triage`.
- **Only ready items.** Every place, and every [search](#search), holds only
  [ready](#items) items: a processing one is in no range, total or snapshot. So every
  item a grid answers has its thumbnails made, or none can be made.
- **Sorts** (`items::order`, used by every grid and by [search](#search)). One total
  order: items with no value for the key come last both ways, and ties are broken by
  the item's ID in the same direction (in random, ascending). A key reads its value as
  a search reads it (`search::compile`'s value expressions for the built-in keys; a
  custom field through a `LEFT JOIN` on its row of `item_fields`, the field's ID
  bound). Text, and a user's name, sort by `hoard_sort_key(text)`, a blob folded by
  `names::fold` with each run of ASCII digits written as a `0`, its length without
  leading zeros in four bytes, then those digits, so that case is ignored and "Part 2"
  comes before "Part 10". Letters compare by their base letter first: the key is that
  of the folded text decomposed with its combining marks removed, then the folded text
  itself breaks ties, so "Émile" sorts among the E's (owner's choice, 2026-12-11, issue
  #92; text that is all ASCII skips the decomposition); a single choice by its position among the field's choices;
  `kind` by its name; yes/no as 0 and 1, no first. Random sorts by
  `hoard_shuffle(seed, id)`, SplitMix64's finalizer over the seed and the two halves of
  the item's ID, ties by the ID. Both functions are registered on every connection by
  `db::add_functions`. The missing-value term (`key IS NULL`) is written only where the
  value can be missing, so `added`, and `trashed` in the Trash, keep their index.
- **The snapshot** (owner's choice, 2026-12-09). The first range, which sends no
  `until`, answers the newest added date in the place, read in the same transaction as
  the range, whatever the sort; but in `collection` the greatest position, and in the
  Trash, in every sort, the newest trashed date (owner's choice, 2026-12-11, issue #93,
  [decision 0061](../decisions/0061-the-trash-bounds-every-sort-by-its-trashed-date.md)). Every later range of the grid sends it
  back, and the range and the total leave out whatever has a greater one: items added
  after it, or filed after it in a collection's own order, or trashed after it in
  its trashed date in the Trash. A reload sends none and sees the place as it is; an empty place answers
  `until: null` and no items. It holds still the items added after it (and in a
  collection's own order and in the Trash, filed or trashed after it), since the bound is `added_at <= until` (or the
  position, or `trashed_at`). It does not hold still what changes
  place otherwise: an item that leaves shifts the positions after it (trashed, moved out
  of the Inbox, marked sensitive for a caller who does not see them), and one that comes
  in with a snapshot value no greater than `until` shifts them too: a restore from the
  Trash (its added date is old), an item tagged after the first read (its added date is
  old too), an item filed into a collection after the first read, in any sort but
  `collection` (its added date is old), an item that became ready after the first read (its added date is its
  commit's), an item put back in the Inbox, an item un-marked sensitive for such a
  caller, in the Trash, in every sort, two items trashed in one millisecond, and an item added while the wall
  clock stood behind an earlier add (no guard keeps `added_at` and `trashed_at`
  increasing). Either way the
  client's grid may have changed, which the [event stream](#events) says; a reload starts
  again.
- **The sensitive filter** is applied to the range, to the total and to the snapshot, so
  neither a count nor an `until` betrays an item the caller does not see.
- **Indexes.** One partial index per place, on its default sort's value, the ID and
  `sensitive`, its condition the place's with the item ready (first made by migration
  `0007-grid-indexes`, remade with the readiness condition by `0012-items-processing`,
  which adds `processing`): in `added:desc` and `added:asc` in All
  and the Inbox, and `trashed:desc` and `trashed:asc` in the Trash, the range, the count
  and the snapshot are served by an index with or without the filter, with no sort in a
  temporary B-tree and no read of the rows skipped over to reach an offset. A unit test
  checks the plan of every such query, on a library with no statistics: nothing runs
  `ANALYZE` or `PRAGMA optimize`, and a slice that adds either checks the plans again on
  a filled library, where `sqlite_stat1` can change them. Any other sort orders the range in a temporary
  B-tree (accepted, issue #85). The Trash's count and snapshot in a field sort are
  served by its index, since its snapshot is the trashed date in every sort (a unit test
  checks their plans); only its range is ordered in a temporary B-tree there.
- **Refused** as `invalid_request`: a sort that does not parse, a key no field has or
  that no value sorts by (`text`, `in`, `is`), `collection` outside a regular
  collection, `trashed` outside the Trash, a `limit` of 0 or over 500 (with `only=ids`,
  over 10,000), an `only` that is not `ids`, and a query string that does not parse. An offset past the end answers no items and the total.

#### Measured at 1M items

Positional fetching has no budget at 1M items (owner's choice, 2026-12-09, issue #19);
the owner doubts a library reaches 1M, and the budget is set at 100k items: a range of
200 (a grid, a search, the Trash) or a list of 100 tags or collections with their counts
within 100 ms, a tag suggestion within 20 ms (owner's choice, 2026-12-11, `search-cost`,
[decision 0063](../decisions/0063-search-and-lists-have-a-budget-at-100k-items.md)).
This records
what it costs. `crates/hoard-server/tests/grid_at_scale.rs` (ignored; run by hand in
release mode) fills a library with 1,000,000 items (one page and one version each, 5 %
sensitive, 2 % trashed, 30 % in the Inbox, blobs as rows) and times `items::grid` with
its count for All as a caller who does not see sensitive items (930,000 items), 200 items
in `added:desc`, five runs each. Measured on 2026-12-09 on the owner's desktop (AMD
Ryzen 5 5600X, Bazzite), SQLite 3.54.1 bundled by rusqlite, release build:

| Range of 200 | Median of five |
|---|---|
| offset 0 | 54 ms |
| offset 500,000 | 77 ms |
| the last full range (offset 929,800) | 95 ms |

The count reads every entry of the place's index, which is most of the time at offset 0
(not measured apart); the rest grows with the offset, as OFFSET does, by about 0.05 ms
per 1,000 items skipped. A faster way
to a position than OFFSET, or a count kept apart, is for an issue if these numbers prove
too slow in an app.

#### Measured at 10k and 100k items

`crates/hoard-server/tests/search_at_scale.rs` (ignored; release mode, `HOARD_SCALE_ITEMS`
items, two build jobs, one run at a time) fills a library of one page and one version per
item, 5 % sensitive, 2 % trashed, 30 % in the Inbox, titles of a few words (one in ten
with an accented word), a custom text field on half, a tag per 20 items in a tree three
deep with two on each item, a collection per 50 (a fifth of those below the top level
smart), and times as a caller who does not see sensitive items. Measured on 2026-12-11 on
the owner's desktop (AMD Ryzen 5 5600X, Bazzite), SQLite 3.54.1 bundled by rusqlite,
release build, medians of five, with nothing else building, on the code of the track's
commit 237a48b, after the fixes below:

| Operation (ranges of 200 unless said) | 10k | 100k | Budget (100k) |
|---|---|---|---|
| search, empty query | 0.7 / 7.5 ms | 5.3 / 67 ms | 100 ms |
| search, `text:` common word | 4.8 / 6.6 ms | 58 / 72 ms | 100 ms |
| search, `text:` rare word | 0.2 / 0.2 ms | 1.4 / 1.2 ms | 100 ms |
| search, `text:` prefix | 4.9 / 6.3 ms | 57 / 69 ms | 100 ms |
| search, `title:` contains | 3.0 / 7.6 ms | 28 / 72 ms | 100 ms |
| search, a tag term, root | 1.3 / 2.1 ms | 4.5 / 4.8 ms | 100 ms |
| search, a tag term, leaf | 0.4 / 0.4 ms | 0.3 / 0.3 ms | 100 ms |
| search, an `in:` term | 1.4 / 1.5 ms | 2.1 / 2.1 ms | 100 ms |
| search, 20 `title:` terms joined by `or` | 18 / 37 ms | 176 / 357 ms | over, accepted |
| the Trash, first range with its count, `title:asc` / `added:asc` | 0.6 / 0.5 ms | 4.4 / 2.7 ms | 100 ms |
| `GET /api/tags`, 100 with counts | 14 ms (50 tags) | 87 ms | 100 ms |
| `GET /api/collections`, 100 with counts | 5.4 ms (50) | 47 ms | 100 ms |
| tag suggestion of one / three letters | 1.3 / 1.6 ms | 7.3 / 6.6 ms | 20 ms |

(Search times are `added:desc` / `title:asc`.) Ten times the items is eight to ten times
the time for everything that reads each item's row (a sort by title, `text:` of a common
word, `title:` contains, the 20-term query, the lists' counts), so 1M items would be
about ten times the 100k column; what reads an index by key (a tag or `in:` term, the
Trash's range, a rare word) grows by much less. The 20-term query folds each title once
per item (`hoard_fold_value` keeps its last text) and still misses its budget; the owner
accepted that on 2026-12-11 (stored folded columns: issue #220). A run beside an Android
emulator on the same machine gave figures 30 to 90 % higher, so these are a quiet
machine's.

What was changed to meet the budgets, each re-measured at 100k: a tag or `in:` term reads
the pairs by key and looks the items up (`items.id IN (SELECT item_id FROM item_tags
WHERE ...)`), where each item had been tested for a pair (539 ms before for a root tag);
the item counts of a range of tags or collections are one grouped query over all their
subtrees, not one query per tile (101 ms before for 100 tags); tag suggestions break ties
by the tag's own pairs and read the shown counts only for the tags answered (55 ms
before). Only the scope `all` is measured; a tag's or a collection's scope has the same
form but its time is not measured.

### Items

**Ids.** `items::create` makes an item's ID a version-7 UUID of the millisecond it is made in,
except that the ID's millisecond is at least one after the last ID's this process made
(a process-wide atomic, updated by compare-and-swap), so ids made
in one process strictly increase and sort in the order the items were made, however fast
they are made. Under a burst an ID's time can run ahead of the item's `added_at`, which
stays the clock's own; nothing reads one as the other. Tests rely on it in place of a wait
between two items.

`GET /api/items/{id}` (`view`) answers the item with its pages (`id`, `position`), their versions
(`is_default` first, then by ID, the one with `original: true` last), its attachments, its tags (`id`, `name` and `path` from the root,
ancestors nearest last, by lowercase name; not those they imply), the regular
collections it is in (`id`, `name` and `path` from the top level, by lowercase name),
built-in fields (`added_by` and `changed_by`, each with the user's name beside it as
`added_by_name` and `changed_by_name`, null once the user is removed: owner's choice,
2026-12-10, with `vm-item`, so that a details pane needs one request and a user who
cannot list users still sees who added an item), its custom field values (`fields`: key
and value, only those the item has, by the field's lowercase name) and state; blobs are
named `b3:` and 64 hex digits. The paths are those `GET /api/tags/{id}` and
`GET /api/collections/{id}` give; `PATCH /api/items/{id}/tags` still answers `TagRef`s.
`not_found` answers an ID that is no item, a sensitive item for
a caller who does not see them, and a trashed one for a caller without `triage`. An ID
that is no item but was [refused](#from-a-file-to-a-ready-item) in the last 30 days
answers 410 with the reason as its code, `not_media` or `not_convertible`
(`items::refuse::refused`), to a caller who could have seen the item by the same rules
(a sensitive one only to a caller who sees sensitive items, one refused in the Trash
only to a caller with `triage`), and `not_found` to any other. A row older than 30
days answers nothing, whether or not reconcile has pruned it yet. The item's other endpoints answer `not_found` for it.
`items::find` reads pages through their versions, so it relies on every page having a
default version ([data-model.md](data-model.md#items-and-their-files)); M3's operations
on versions keep that rule.

**Processing and ready** ([data-model.md](data-model.md#state), [decision
0057](../decisions/0057-an-item-appears-once-its-thumbnails-are-made.md)). An item is
processing from the write that makes it (a commit, an import, a fetch by URL) until
both its `probe` and its `thumbnails` jobs have ended ([Ready](#jobs)), then ready; the
column `items.processing` (0 or 1, default 0) holds it, and the migration that adds it
leaves every existing item ready. A processing item is in no
grid, search, count or suggestion count: the places of [Grids](#grids), a tag's and a
collection's items, [search](#search) and a smart collection's items, the Inbox's
count, a tag's and a collection's item count, a tag suggestion's `item_count`, and the
Trash's grid. `GET /api/items/{id}` still answers it, with `processing: true` in the
`Item` beside `inbox` and `sensitive` (`hoard_api::Item::processing`, in the OpenAPI
document), and its [files and thumbnails](#media) are
served, so the uploader and Show reach it. Its tags and collections are written at the
commit and show once it is ready. Becoming ready sets neither the changed date nor
changed by: it is not an edit. `PATCH /api/items/{id}` changes the other states of a
processing item and leaves it processing. No `items_changed` names a processing item
but one that says it was deleted from the Trash: its commit, its probe and any edit to it
(its states, tags, fields or collections) publish nothing about it, and the notice that
makes it ready, or the `item_refused` that refuses it, is its first, but for a
`page_refused` for each page [refused by itself](#pages) before. Emptying
the Trash, deleting a selection of it ([Jobs](#jobs)) and deleting [one item](#trash) in it
delete a trashed processing item too, naming it in their notices.

`GET /api/items/processing` (`empty_trash`, operation `processing_items`) answers
`{"count": n}`, `hoard_api::ProcessingItems`: how many items have `processing` set, in
every place, trashed or not, sensitive or not. It is a count and nothing else, so it
shows no item the caller may not see. No place lists a processing item, so this is how a
client that empties the library (`hoard-dev seed --reset`) learns when none is left; it
reads the count again after each `items_changed`, the first notice of an item becoming
ready.

`PATCH /api/items/{id}` (`triage`) takes `inbox`, `sensitive` and `trashed`, each a
boolean and each optional, and applies those given in that order in one write: all or
none, answering 204. An unknown field or a body that does not parse is `invalid_request`;
an item the caller does not see is `not_found`, also for an empty body. Whether the
caller sees the item is decided once, at the start; once it is found, every change in
the body applies, so a caller who does not see sensitive items can mark one sensitive
and trash it in one request, though they no longer see it afterwards. Edits to fields,
built-in ones included, are [`PATCH /api/items/{id}/fields`](#fields); a change over a
selection is [`PATCH /api/items`](#many-items-at-once).
`POST /api/items` is [Ingest](#ingest)'s.

### Many items at once

Designed by `design-gnome-selection` on 2026-12-28 for
[a selection](interaction.md#a-selection) and built: a selection, `PATCH /api/items` with
its changes of state (`change-items`), its edits (`edit-items`) and its filing
(`file-items`), what a selection has in
common (`edit-items`), the IDs of a range, and deleting a selection of the Trash for good
(`delete-items`, [Trash](#trash)).

**A selection, as a request names it** (`hoard_api::Selection`; `items::selection`
resolves it), is one of:

| Form | Names |
|---|---|
| `{"items": [id, …]}` | Those items |
| `{"all": {"in": …, "sort": …, "until": …, "except": [id, …]}}` | Everything a grid holds, less `except` |

- `in` (`hoard_api::Within`) says which grid: `{"place": "all"}`, `"inbox"` or
  `"trash"`; `{"tag": id}`; `{"collection": id}`, a regular one, or `{"collection": id,
  "query": …, "utc_offset": …}`, a smart one; or `{"search": {"q": …, "scope": …,
  "utc_offset": …}}`, whose parts default as a search's do; each as [Grids](#grids),
  [Tags](#tags),
  [Collections](#collections) and [Search](#search) read it. It holds what that grid's
  range holds for the caller when the request is carried out: the place's or the
  search's condition, ready items only, through the sensitive filter. The condition is
  made by the code that makes the range's (`items::grid::holds`, `search::holds`), and a
  sort the grid would refuse is refused here.
- **The Trash** needs `triage`, whatever the operation's own capability: without it `in` the
  Trash is `forbidden`, and a trashed item named by `items` is passed over as one the caller
  does not see.
- `until` is the snapshot the client's grid was answered ([Grids](#grids)), and is
  required: what the snapshot leaves out of a range is left out here, so items added
  after the grid was read are not named. What the snapshot does not hold still is
  named as it stands at the request.
- `sort` is the sort the client's grid was read with, spelled as the grid's range
  takes it, and its default when absent. It orders nothing here: it says what `until`
  bounds, which in a collection's own order is a position and anywhere else a date
  ([Grids](#grids), "The snapshot").
- A smart collection is named with the query its grid was read by, which its range
  says (`GridRange.query`, [Collections](#collections)), and with the
  `utc_offset` its dates were read at, 0 when left out, since another would name other
  items than the grid showed; without `query` it is `invalid_request`. When the
  collection's query is another by the time of the request,
  "everything" is no longer what the person saw: nothing is changed and the answer is
  `result_changed`. A regular collection takes no `query`: `invalid_request`;
  an `utc_offset` with one is ignored, as its range ignores it.
- `except` holds the items taken out of "everything". An ID in it that the grid does
  not hold is ignored.
- A tag or a collection that is not there is `not_found`; a query with mistakes is
  `invalid_query`; `all` with no `until`, and either form with an unknown field, is
  `invalid_request`.
- **The limit on IDs.** `items` and `except` each take at most `hoard_api::SELECTION_IDS`
  IDs, 100,000; more is `invalid_request`. The routes of `PATCH /api/items`,
  `POST /api/items/summary`, `POST /api/trash/delete`,
  `PATCH /api/collections/{id}/items`, `PATCH /api/collections` and `PATCH /api/tags` alone take a body larger than axum's default of
  2 MB, which every other JSON body keeps: `hoard_api::SELECTION_BODY`,
  twice what [replaced values](#many-items-at-once) may weigh (`SELECTION_WAS`) and 64 KiB
  beside, 32 MiB in all. `all` has no limit on how many items it names. A client
  knows the constant, so it never sends more: what it does with a selection above it is
  [core.md](core.md#a-selection)'s.

**`PATCH /api/items`** (operation `change_items`) changes one thing for every item of
a selection ([decision
0110](../decisions/0110-a-change-over-many-items-is-one-request-and-one-write.md)).
Its body, `hoard_api::SelectionChange`, is `of`, a selection, and exactly one change:

| Change | Requires | Does |
|---|---|---|
| `inbox`, a boolean | `triage` | As `PATCH /api/items/{id}` does for each |
| `sensitive`, a boolean | `triage` | The same |
| `trashed`, a boolean | `triage` | The same |
| `add_tag`, `remove_tag`, `field`, `restore` | `edit_items` | [Edits](#many-items-at-once), below; `restore` takes no `of` |
| `file`, `unfile`, `refile` | `edit_items` | [Filing](#arranging-and-filing-many) into a collection, out of one, and its undo; `refile` takes no `of` |

- **One write, all or none.** The selection is resolved to a condition over `items`
  (`selection::resolve`, which only reads) and the change made in the same write, by one
  `UPDATE … RETURNING` where the condition holds and the state differs
  (`selection::change_state`). A body with no change or with two is `invalid_request`.
- **Passed over, and no error:** an item already in the state asked for; an ID that is
  no item; an item the caller does not see, by the rules of `PATCH /api/items/{id}` (a
  sensitive one for a caller who does not see them, decided at the start of the write,
  so such a caller can mark items sensitive and no longer sees them). An item in the
  Trash is seen by anyone with `triage`, so `items` reaches it whatever is changed, and by
  no one else. A
  [processing](#items) item named by `items` is changed as `PATCH /api/items/{id}`
  changes one; no grid holds one, so `all` never names one.
- **It answers** 200 with `hoard_api::ItemsChanged`: `count`, how many items it
  changed, and `changed`, their IDs in no promised order ([decision
  0111](../decisions/0111-the-library-answers-what-it-changed-and-undo-reverses-exactly-that.md)).
  Nothing says which of the others were passed over or why, so the answer betrays no
  hidden item. An undo is this operation again with the opposite value and `{"items":
  changed}`.
- **A change of more than the limit on IDs** is made like any other, and answers
  `changed: null` with its `count`: the list could not be sent back as `items`, so
  there is nothing to undo it by (owner's choice, 2026-12-28, [decision
  0119](../decisions/0119-a-change-of-more-items-than-a-request-can-name-asks-first-and-has-no-undo.md)).
  Only `all` can name so many.
- **Each changed item** has its changed date and changed by set, as by the single
  operation.
- **Its notice** is `items_changed` with the caller's device, split by `hidden` as
  every notice is. A notice names at most 500 items; a change of more is announced
  with `many` ([Events](#events)).
- **The capability.** A caller is checked for the capability of the change it sends and
  no other: the operation declares both as alternatives
  ([auth.md](auth.md#the-boundary)), and its handler checks the change's own.
- **Budget:** 2 s for a change of 100,000 items in a library of 1,000,000, from the
  request to its whole answer. One write of that size holds every other write meanwhile;
  if that proves too long, the question goes back to the owner
  ([decision 0110](../decisions/0110-a-change-over-many-items-is-one-request-and-one-write.md)).

`crates/hoard-server/tests/selection_at_scale.rs` (ignored; run by hand in release mode,
its library on a disk) measures it through the API over the local socket, in the library
of [`grid_at_scale.rs`](#measured-at-1m-items) with a tag on every tenth item, as a caller
who sees sensitive items, every item of the selection being changed. Measured on
2026-12-29 on the owner's desktop (AMD Ryzen 5 5600X, Bazzite, btrfs on NVMe), release
build, medians of five:

| Selection of 100,000 | `inbox` | `sensitive` | `trashed` |
|---|---|---|---|
| `items`, every tenth of the library | 1.19 s | 1.65 s | 1.69 s |
| `all`, a tag on every tenth of the library | 1.22 s | 1.42 s | 1.71 s |
| `all`, the oldest of All | 0.37 s | 0.53 s | 0.48 s |

An undo by `items` takes about as long as its change (1.15 to 1.77 s over the scattered
items). The budget is judged by the medians (the owner's choice, 2026-12-29), which are
all within it; of the 90 changes timed two were over it, undos of `trashed` at 2.02 and
2.34 s. Items that lie together, as those of one import do,
cost a third of items scattered over the whole library.

**Edits over a selection** (designed by `design-gnome-selection-edits` on 2026-12-28,
built by `edit-items`; [interaction.md](interaction.md#edits-over-a-selection)) are four more
changes of `PATCH /api/items`, one to a request like the others, each needing
`edit_items`:

| Change | Does | Answers, with `count` and `changed` |
|---|---|---|
| `add_tag`, a tag's ID or a name | Gives the tag to every item of the selection that does not carry it. A name is matched as `PATCH /api/items/{id}/tags` matches one, and a name no tag has makes a tag at the root, which also needs `create_tags_and_collections` (403 and nothing applied otherwise) | `tag`, the `TagRef` of the tag given |
| `remove_tag`, a tag's ID | Takes the tag off every item that carries it itself | |
| `field`, `{"key": …, "value": …}` | Sets the field on every item whose value is another, or clears it where `value` is null. The key and the value are checked as `PATCH /api/items/{id}/fields` checks them, and `title` and `description` are not taken: `invalid_request` | `was`, the values replaced: `[{"value": …, "items": [id, …]}, …]`, one entry for each value that was held, null for none, naming between them exactly the items of `changed` |
| `restore`, `{"key": …, "was": […]}`, with no `of` | Puts back what a `field` change answered: sets or clears the field on each item named, to the value of its entry, whatever the item holds now. The key and every value are checked as `field` checks them, `title` and `description` refused among them, and one that fails (the field is no more, or no longer takes the value: its type is another, the choice was removed or renamed) is `invalid_request` with nothing applied. The entries together name at most `hoard_api::SELECTION_IDS` items, none of them twice: `invalid_request` otherwise | |

- **One tag or one field to a request**, so that what a request changed can be
  reversed exactly: an item that already carried one of two tags would lose it to
  the undo of both ([decision
  0122](../decisions/0122-an-edit-over-a-selection-has-an-undo.md)).
- **Undo** of `add_tag` is `remove_tag` with `{"items": changed}`, and the reverse; of
  `field`, `restore` with what it answered. A tag the first made stays. `add_tag`
  and `remove_tag` with the ID of no tag are `not_found`, so the undo of a removal
  whose tag was deleted since changes nothing.
- **More than the limit on IDs** answers `changed: null` and, for `field`, `was:
  null`, as any change does. So does a `field` change whose replaced values take more than
  `hoard_api::SELECTION_WAS`, 16 MiB, as the JSON of `was`: it answers `was: null` with its
  `count` and `changed`, and has no undo. That is room for 100,000 different values of some
  100 bytes each. Whatever `was` is answered fits the body of a `restore`. `tag` and `was`
  are left out of the answer to any other change.
- **The items first.** What an edit writes (a tag, a value, the changed date) may be what
  its selection's condition reads, so each edit reads the items it will change once, into
  `temp.edited`, a temporary table on the writer (`items::selection::Edited`), and writes by
  those IDs (`tags::add_over` and `remove_over`, `fields::set_over` and `restore_over`). The
  table goes with the edit, or with its write rolled back.
- **Exactly as they were.** Values are compared as they are stored, and answered in `was` as
  an item answers them. A number survives the way there and back only because `serde_json`
  is built with `float_roundtrip` ([dependencies.md](dependencies.md#server)). An album of
  more than 1,000 characters, which migration `0020-item-album` may have made of a custom
  text, is taken by `restore` though `field` refuses it.
- **A field that changed since** is known by its values alone, since a `restore` carries the
  field's key and no type (owner's choice, 2026-12-29). One whose type changed refuses what
  the type now does not take, and is given back what both types take, such as a URL put back
  into a field that was text. A choice is known by its name, as an item answers it: one
  renamed since is refused, and if another choice has its old name by then, the items get
  that one.
- Everything the operation says of one write, of what is passed over, of the changed
  date and of its notice holds. An item passed over for already carrying the tag, or
  holding the value, is not in `changed` and its changed date stays.
- **Budget** (owner's choice, 2026-12-29): 2 s for a tag and 5 s for a field or its undo,
  over 100,000 items in a library of 1,000,000, judged by medians.
  Measured by `tests/selection_at_scale.rs` (`an_edit_over_100_000_of_a_million_items`) on
  the developer's machine on 2026-12-29, release build, library on disk, the median of five
  runs, the 100,000 items named by `items` and by `all` in a tag:

  | Change | `items` | `all` |
  |---|---|---|
  | `add_tag` | 1.20 s | 1.21 s |
  | `remove_tag`, its undo | 1.15 s | 1.17 s |
  | `field`, 100,000 different values of a custom text field | 2.55 s | 2.56 s |
  | `restore`, its undo | 2.57 s | 2.49 s |
  | `field`, 100,000 different artists | 2.13 s | 2.10 s |
  | `restore`, its undo | 2.17 s | 2.15 s |

  A custom value is written with `INSERT OR REPLACE`: an upsert fires the update trigger of
  `item_fields`, which writes the item's full-text row twice, and took 7.2 s.

**What a selection has in common.** `POST /api/items/summary` (`view`; operation
`summarise_items`) takes `of`, a selection, and reads; it changes nothing. It answers
`hoard_api::SelectionSummary`:

- `count`, the items of the selection the caller sees, trashed ones only with `triage`;
- `tags`, the tags every one of them carries itself, by lowercase name, empty when the
  selection is: `ItemTag`s, each with its `path`, as an item's are;
- `fields`, one entry for each field a person sets: the built-in `rating`, `artist`,
  `album`, `source` and `date`, in that order, then the custom fields in the order
  `GET /api/fields` gives: `key`, and `held` as `none` (no item has a value),
  `same` with `value`, or `mixed`.

It names no item and no tag that only some carry, so its size does not grow with the
selection. **Designed, not built** (`summary-some-tags`; [decision
0217](../decisions/0217-the-details-of-a-selection-name-the-tags-only-some-items-carry.md)):
it also names the tags only some carry, each with how many items do, those most carry
first and no more than a limit, and says how many there are in all. The limit and the
cost over 100,000 items are that slice's to settle, within the budget below.
`selection::summarise` reads it in one read transaction: the built-in fields and the count
in one pass over the items, then the custom fields' values, then, of the tags one of the
items carries, those that as many pairs name as there are items. A field is `same` when
every item has a value and the least equals the greatest. Its budget is 1 s over 100,000
items in a library of 1,000,000 (owner's choice, 2026-12-29); measured with the edits, it
takes 0.36 s over `items` and 0.39 s over `all`.

**The IDs of a range.** Every grid and [search](#search) takes `only=ids`: the same
range, by the same `sort`, `until`, `offset` and filter, answered as `hoard_api::GridIds`
with `total`, `offset`, `until` and `ids`, and nothing else: no sort, no items and no
`unseen`. `limit` is then 1 to 10,000, default 1,000 (`items::grid::checked_limit`). The
snapshot, the count, the conditions and the order are the same code as the range's; only
the last query's columns differ, so no item is built. A range of 10,000 IDs of All in
the library measured above, of 980,000 untrashed items, takes 36 ms at its start and
55 ms at its end (medians of five, 2026-12-29, the same test).
This is how a client learns which items a range made by hand
covers when it has not loaded them ([core.md](core.md#a-selection)).

**Deleting a selection for good** is [Trash](#trash)'s `POST /api/trash/delete`, with the
same 2 s budget for the request, which names the items and enqueues the job. The same test
(a library of the same million items, its Trash every tenth of them) measured it on
2026-12-29 on the same desktop, medians of five: 0.22 s by `items`, 100,000 IDs, and
0.11 s by `all`, the whole Trash of 100,000. The job then deleted them in 27 s, run once,
with no files of theirs on disk.

### Pages

Designed by `design-gnome-pages` on 2026-12-28 for
[an item of several pages](interaction.md#an-item-of-several-pages)
([data-model.md](data-model.md#adding-and-reshaping), decisions
[0164](../decisions/0164-an-items-pages-are-a-grid-of-their-own.md) to
[0170](../decisions/0170-a-page-leaves-its-item-by-the-trash.md)). **Built** are a
thumbnail for every page, the most pages an item holds, a new item made of the files
that are fine and adding pages to an item (the four parts below).
**Not built** is everything after them, and where that changes something built it is
said. The slices that build it write the exact schemas here and measure it.

**A thumbnail for every page.** The `thumbnails` job makes both sizes from the
default version of every page of an item, and an item is ready when every page's are
made or found impossible ([Derivatives](#derivatives), [decision
0164](../decisions/0164-an-items-pages-are-a-grid-of-their-own.md)). They are
addressed as any thumbnail is, by the item and the version's blob ([Media](#media)).
Migration `0024-page-thumbnails` enqueues one `thumbnails` job, with no device, for
each ready item of more than one page that the library already holds, in the Trash or
out of it; a processing item's own jobs are still to run. Until that job has run for an
item, its later pages' thumbnails answer 404, and nothing announces them when they are
made. Jobs run oldest first, so a large backfill delays a new item becoming ready
(issue #42). What a page costs is under [Measured thumbnail
cost](#measured-thumbnail-cost).

**How many pages.** An item holds at most `hoard_api::ITEM_PAGES` pages, pending
ones counted: 1,000 (owner's choice, 2027-01-01), which can be raised later and not
lowered. A request that
would take an item past it changes nothing and answers `too_many_pages` (409). A
client knows the constant. [The commit](#the-commit) and adding pages (below) refuse so.

**A new item of several files** ([decision
0169](../decisions/0169-a-new-item-is-made-of-the-files-that-are-fine.md)):

- `POST /api/items` with several uploads answers, beside `outcome` and `item`,
  `pages`: the IDs of the pages made, in the order of the uploads, so that a client
  knows which page each file became. For `existing` and `restored` it names the one page
  that holds the file, the first when several do, and for `hidden` none. `GET
  /api/items/{id}` gives each page's `id`.
- A page's ID is never given to another page (`AUTOINCREMENT`; migration
  `0025-refused-pages` rebuilds `pages` for it).
- The item's `probe` judges every page. A page whose file is neither
  in the set nor convertible, or whose `convert` fails for good, is **refused by
  itself**: it is deleted from the processing item with its blobs, as a refused
  item's are, and the others close up, their positions 0, 1, 2 and so on. The item is
  refused when no page is left, and when its probe fails for good ([From a file to a ready
  item](#from-a-file-to-a-ready-item)).
- The same goes for a page whose file `ffprobe` keeps failing on, at the probe's last
  attempt and when another page is fine (nothing is refused before it, a file that is no
  media included), and for one whose `convert` the runner failed
  by itself after a crash.
- The item's fields and cover come from the first page the probe did not refuse. When
  that page is refused later, its conversion having failed, the item keeps them (owner's
  choice, 2027-01-01, over filling them once every conversion has ended).
- An item whose every file is refused is announced by `item_refused` alone; each page's
  own reason is kept and read from its state.
- A refused page is announced by `page_refused` ([Events](#events)): `item`, `page`,
  `reason` (`not_media` or `not_convertible`) and `device`, to the streams
  `item_refused` reaches. It is kept as a refused item is, for 30 days, in
  `refused_pages` (the item's ID, the page's, the reason and when), where the pages of an
  item refused whole are kept too, each with its own reason or else the item's: `GET
  /api/items/{id}/pages/{page}` (`view`; operation `page_state`) answers
  `{"state": "pending"}` for a page whose item is processing and for one that has not
  joined, `{"state": "joined"}` for one of the item's pages, and 410 with the reason as its
  code for a refused one, by the rules of a refused item's read: whoever may not see the
  item, or could not have seen the refused one, gets 404, as does anyone for a page the
  item never had (the message then says no such page, and not no such item, to who sees
  the item) or whose item was deleted for good. That is how a client that missed the
  notice learns what became of a file.

**Adding pages to an item.** `POST /api/items/{id}/pages` (`edit_items` and
`reshape`; operation `add_pages`) takes `{"uploads": […], "time_zone": …}`, as
[the commit](#the-commit) takes them, and goes through its steps, in the same functions:
look, claim, hash, pin, adopt, one write (`ingest::add_pages`), which enqueues a `probe`
for each page and publishes nothing. The item is looked at before anything is claimed and
again in the write (`ingest::check_room`).

- It makes a **pending** page for each upload (`pages.pending`, with who added it and with
  which device beside it until it joins: migration `0026-pending-pages`), in the order
  given, after the item's last page and any already pending, and answers 201 with
  `{"pages": [id, …]}`. No match is looked for.
- A pending page is not the item's yet: `GET /api/items/{id}` leaves it out of
  `pages` and of the page count, and neither a grid's page count nor the search's `pages`
  key counts it. Its file and
  thumbnails are served as the item's are, to whoever may see the item.
- Each pending page is judged as a new item's page is: a `probe`, a `convert` when
  its format is outside the set, `thumbnails`. A page **joins**, at the item's end,
  when the last of its jobs has ended and no page pending before it is still being
  judged ([Ready](#jobs)), so that pages join in the order they were given whichever is
  ready first. The write that joins it to a ready item sets the item's changed date and
  changed by (the user who added it, or nobody when that user is gone) and publishes
  `items_changed` with the device that added it, one notice for each device when one write
  joins pages of several. An added page's probe fills none of the item's fields, tags or
  cover.
- A refused page is deleted and announced by `page_refused`, as above; the item is
  not touched.
- `converting` carries `page` beside `item`, as it does for an item's own pages, and
  counts that page alone.
- A processing item takes pages the same way: it becomes ready once they are judged too,
  and they are its pages then. Becoming ready is not an edit, so the pages that join by it
  leave its changed date and changed by as they are. When its own files are all refused,
  it is made of the added pages that are fine, with no fields from a file (owner's choice,
  2027-01-01); it is refused when none is. Until it is ready such an item has pending
  pages alone, and `GET /api/items/{id}` answers it with no pages. An item
  that is gone, that the caller may not see, or that is in the Trash and the caller lacks
  `triage`, is `not_found`; to who may see it there, an item in the Trash takes none
  (`invalid_request`), and one that would pass `ITEM_PAGES`, its pending pages counted,
  takes none (`too_many_pages`), in that order: the uploads stay claimed by nothing, as
  after any commit that failed. Pages already pending when their item moves to the Trash
  are judged and join it there. An item purged meanwhile takes its pending pages with it.

**The order of an item's pages.** `PUT /api/items/{id}/pages/order` (`reshape`;
operation `order_pages`) takes `{"pages": [id, …]}`: every page of the item, once
each, in the order wanted, and answers 204. A list that is not exactly the item's
pages answers `pages_changed` (409), a new code, with nothing changed: the client
reads the item again. Pending pages keep their places after the last. It sets the
changed date and publishes `items_changed`; the item's kind and what a grid answers
of its first page ([Grids](#grids)) follow the page now first.

**Splitting pages out.** `POST /api/items/{id}/pages/split` (`reshape`; operation
`split_pages`) takes `{"pages": [id, …], "into": "separate" | "one", "trashed":
bool}`:

- `separate` makes an item for each page named, in their order in the item; `one`
  makes one item of them all, in that order. With `trashed` the items are made in the
  Trash, which is how a page is [moved to the Trash](interaction.md#an-item-of-several-pages).
- Each new item is as [data-model.md](data-model.md#adding-and-reshaping) says: a new
  ID, ready, the pages moved into it with their versions, and the item's tags,
  collections (straight after the item in each), field values, sensitive and Inbox
  state, added date and added by.
- A page that is not the item's answers `pages_changed`; a list that would leave the
  item no page, an empty one, and an item in the Trash are `invalid_request`.
- One write, all or none. It answers 200 with `hoard_api::PagesSplit`: `items`, the
  new items' IDs in order, and `order`, the IDs of the item's pages as they stood
  before.
- `items_changed` names the item and the new ones, with the caller's device.

**Its undo.** `POST /api/items/{id}/pages/rejoin` (`reshape`; operation
`rejoin_pages`) takes `{"items": [id, …], "order": [id, …]}`, what a split answered.
For each item named that a split of this item made and that still holds exactly the
pages it was made with, in the Trash or out of it, it moves those pages back and
deletes the item with everything that was its own. An item that is gone, reshaped
since or no split's is passed over.

- **Where they land.** When `order` names exactly the item's pages and the pages
  that never left still stand in the order `order` gives them, the item takes that
  order: each page is back at the place it had. Otherwise the item's order since is
  kept and the pages that came back go to its end.
- An item in the Trash takes nothing back (`invalid_request`), and one that is gone
  is 404; pages that would take the item past `ITEM_PAGES` are `too_many_pages`. In
  each case nothing is changed.
- One write. It answers `{"pages": n}`, how many came back, sets the item's changed
  date, and publishes `items_changed` naming the item and the items it deleted, with
  the caller's device.
- What records that a split made an item, and with which pages, is the building
  slice's.

**Combining.** `POST /api/items/combine` (`reshape`; operation `combine_items`) takes
`of`, a [selection](#many-items-at-once), and for the `items` form `by`: `{"in": …,
"sort": …}`, the grid the items were selected in, as `all` names one.

- **The order** is the items' order in that grid by that sort; an item of `items`
  that the grid does not hold comes after the others, by ID. The first is the item
  that **stays**.
- **Passed over:** what a change over a selection passes over, and an item in the
  Trash. A processing item named by `items` is passed over too.
- **In one write** the item that stays gains, for each of the others in order, a
  copy of each of its pages with every version, referring to the same blobs; the
  tags the others carry that it does not; and a place at the end of each regular
  collection the others are in and it is not. It becomes sensitive when one of the
  others is. Then the others are moved to the Trash, as `PATCH /api/items` moves
  them. A copied page's subtitles and cover are copied with it; the items' own
  attachments are not ([Attachments and versions](#attachments-and-versions)).
- **With fewer than two items left** nothing is changed, and the answer says so
  with `count` 0. With more pages than `ITEM_PAGES` nothing is changed: `too_many_pages`.
- It answers 200 with `hoard_api::Combined`: `item`, the one that stayed; `count`,
  how many items were combined, that one included; `pages`, `tags` and `collections`,
  the IDs of what it gained; `sensitive`, whether combining made it so; and
  `trashed`, the IDs of the items moved to the Trash.
- The move to the Trash is part of combining and asks no `triage` of the caller.
- `items_changed` names the item and the others, with the places they were in and
  the Trash; more than 500 are announced with `many`.
- **Its undo** is `POST /api/items/{id}/uncombine` (`reshape`; operation
  `uncombine_item`) with `pages`, `tags`, `collections`, `sensitive` and `trashed` as
  answered, in one write:
  - Each item of `trashed` that is still in the Trash is restored, and the pages the
    item gained from it, those of `pages` it still has, are deleted from the item.
    The library records which item each copied page came from; how is the building
    slice's.
  - **A page is taken out only as its source comes back.** The pages gained from an
    item that is no longer in the Trash, restored by someone or deleted for good,
    stay: the first already has its pages again, and for the second the item may be
    the last holder of those files.
  - **The item keeps a page.** When taking the pages out would leave the item none,
    because its own have since been split out or moved to the Trash, the pages of
    the last source restored stay as well, and that source is restored all the same.
  - It takes off those of the tags and places the item still has, and makes it not
    sensitive when `sensitive` is true.
  - It answers `{"count": n}`, the items restored, sets the item's changed date, and
    publishes `items_changed` as combining does.
- **Budget.** The building slice measures combining `ITEM_PAGES` items in a library
  of 1,000,000 and writes the figure here.

### Attachments and versions

Designed by `design-gnome-files` on 2026-12-28 for
[attachments](interaction.md#attachments) and
[a page's versions](interaction.md#a-pages-versions)
([data-model.md](data-model.md#adding-and-reshaping), decisions
[0171](../decisions/0171-attachments-are-managed-in-the-details.md) to
[0178](../decisions/0178-a-version-leaves-its-page-by-the-trash.md)), and **not
built**: nothing in this section exists yet but the `cover` the probe saves and the
attachments `GET /api/items/{id}` lists. The slices that build it write the exact
schemas here.

**What an item's read says of an attachment:** `id`, `kind` (`subtitles`, `cover`,
`lyrics`, `notes`, `other`), `page`, the page it is for or null, `name`, `media_type`,
`size`, `blob`, and for subtitles `playable`, whether the library can read it, and
`language`, a BCP 47 tag or null. Its bytes are served as any of the item's files
are ([Media](#media)). Removed attachments are not listed.

**Attaching.** `POST /api/items/{id}/attachments` (`edit_items`; operation
`attach_files`) takes `{"uploads": [{"upload": id, "kind": …, "page": …}, …]}`, the
kind and the page optional, and goes through [the commit](#the-commit)'s steps for
its uploads: look, claim, pin, adopt, one write. No match is looked for, and no job
judges the file.

- **The kind**, when none is given, is guessed from the upload's name and first
  bytes: SubRip, WebVTT and ASS (with SSA, its older form) given with a `page` that
  is a video or a sound are `subtitles`; a PNG, JPEG or WebP given with a `page` that
  is a sound is `cover`; LRC is `lyrics`; `text/plain` and Markdown are `notes`; the
  rest is `other`. A guess never refuses a file: subtitles or a picture given with no
  such page are `other`.
- **The page.** A kind that is given as `subtitles` or `cover` needs `page`, a page
  of the item, a video or a sound for subtitles and a sound for a cover, else
  `invalid_request`. The other kinds take none, and one given is dropped.
- A processing item takes attachments as a ready one does, and no `items_changed`
  names it.
- **Subtitles are read once**, in the request: a file of at most
  `hoard_api::SUBTITLES_BYTES` (not under 4 MiB) that parses as SubRip, WebVTT, ASS
  or SSA is `playable`. `language` is the tag before the name's ending when it is a
  language's ("film.en.srt", "film.pt-BR.vtt"), else null.
- **A cover** given to a page that has one makes the earlier one `other` with no
  page, in the same write. An attachment says `embedded`, whether the probe saved it
  from the page's own file, and keeps the page it came from beside.
- **A sound's thumbnails follow its cover.** They are made from the page's `cover`
  attachment and addressed by that attachment's blob, so a new cover has new
  addresses and the bytes at an address still never change ([Media](#media)). A
  sound with no cover has none. A page's read says `thumbnail`, the blob its
  thumbnails are addressed by, and a grid's answer follows the first page's.
- **What is in a library already:** the building slice gives each `cover` there is
  the first page that is a sound, marks it `embedded`, and saves the embedded covers
  of the other sound pages.
- It answers 201 with the attachments made, as the item's read gives them, sets the
  item's changed date and changed by, and publishes `items_changed` with the
  caller's device. An item in the Trash takes none (`invalid_request`); more than
  `hoard_api::ITEM_ATTACHMENTS` (not under 100) is `too_many_attachments` (409),
  with nothing changed.

**Changing one.** `PATCH /api/items/{id}/attachments/{attachment}` (`edit_items`;
operation `change_attachment`) takes any of `name`, `kind` and `page`, by the rules
above, and answers the attachment as it now is, with `displaced`, the ID of a cover
it made `other`, or null. A name is 1 to 255 characters with no slash. It sets the
changed date and publishes `items_changed`.

**Removing one.** `DELETE /api/items/{id}/attachments/{attachment}` (`edit_items`;
operation `remove_attachment`) answers 204. The attachment is marked removed with
the time: it is in no read and its bytes are no longer served. When it was a cover,
or when a `PATCH` makes a cover another kind, the page's `embedded` attachment, if
it is still the item's, is its cover again, and the page's thumbnails follow.

- `POST /api/items/{id}/attachments/{attachment}/restore` (`edit_items`; operation
  `restore_attachment`) puts it back as it was and answers it. A cover comes back
  as `other` when the page has a cover since. One whose page is no longer the
  item's, split out or moved to the Trash since, comes back as `other`, the item's.
  One that has been deleted is 404. An item at `ITEM_ATTACHMENTS` answers
  `too_many_attachments`.
- A removed attachment stays with its item whatever becomes of its page: no split
  and no combine moves or copies it.
- The daily `reconcile` job deletes an attachment removed more than
  `hoard_api::ATTACHMENT_KEPT` (30 days) ago, as it deletes a refused item's record,
  and its blob when nothing else refers to it; purging an item deletes its removed
  attachments with it.
- Both set the changed date and publish `items_changed`.
- An item in the Trash takes no change to its attachments: `PATCH`, `DELETE` and
  `restore` are `invalid_request` there, as attaching is.

**A subtitle track.** `GET /api/items/{id}/attachments/{attachment}/track` (`view`;
operation `subtitle_track`) answers a `playable` attachment as WebVTT, `text/vtt`,
converted from what it is: an ASS or SSA file gives its text and times, without its
styles. Whether the conversion is kept or made at each read is the building
slice's, which measures it. Any other attachment is 404.

**With reshaping** ([Pages](#pages)): a split moves a page's attachments with the
page, and `rejoin` moves them back; combining copies a page's attachments with the
page, referring to the same blobs, and `uncombine` deletes those copies with the
pages. The item's own attachments are never moved or copied.

- **An undo deletes nothing that was added since.** `rejoin` and `rejoin_version`
  pass over an item that has gained an attachment or a version since it was made,
  as they pass over one whose pages changed. `uncombine` leaves in the item a copied
  page that has gained a version or an attachment since, with the pages it leaves
  for other reasons.
- `ITEM_ATTACHMENTS` bounds what is attached by hand. A split, a combine and their
  undos are not refused by it, and an item past it takes no more by hand.

**What an item's read says of a version** is what it says today, with `added`, when
the version joined. `hoard_api::PAGE_VERSIONS` (not under 32) is the most a page
holds, the original not counted.

**Adding a version.** `POST /api/items/{id}/pages/{page}/versions` (`edit_items` and
`reshape`; operation `add_version`) takes `{"upload": id, "default": bool}` and goes
through the commit's steps.

- It makes a **pending** version and answers 201 with `{"version": id}`. A pending
  version is in no read of the item.
- It is judged as a new item's file is: a `probe`, a `convert` when its format is
  outside the set, `thumbnails`. A file outside the set joins as its conversion; its
  own bytes are released when the conversion is stored.
- **Its kind must be the page's**: the kind of the page's default version. A file of
  another kind is refused with `wrong_kind` when the probe has read it.
- When its last job has ended it **joins** in one write: as the default when
  `default` was true, with what [setting the default](#attachments-and-versions)
  does, and as an alternate otherwise. The write sets the item's changed date and
  changed by and publishes `items_changed` with the device that added it.
- A refused version is deleted with its blobs and announced by `version_refused`, a
  new event: `item`, `page`, `version`, `reason` (`not_media`, `not_convertible` or
  `wrong_kind`) and `device`, to the streams `item_refused` reaches. `GET
  /api/items/{id}/versions/{version}` (`view`; operation `version_state`) answers
  `{"state": "pending"}`, `{"state": "joined"}`, or 410 with the reason as its code,
  kept for 30 days, as [a page's state](#pages) is.
- `converting` carries `version` beside `item` and `page`.
- An item in the Trash, a processing item, a page that is pending and a page at
  `PAGE_VERSIONS`, pending versions counted, take none: `invalid_request` for the
  first three and `too_many_versions` (409). No match is looked for.
- **A pending version stays with its page.** When the page is split out or moved to
  the Trash before the version is ready, the version joins it there, and the write
  sets that item's changed date; `version_state` then answers `{"state": "joined",
  "item": id, "page": id}`, naming where, as it does for every joined version. A
  combine copies no pending version. An item moved to the Trash meanwhile still
  takes its pending versions when they are ready; one purged takes them with it.
- A page's read says `pending_versions`, how many, so that a client can tell a page
  that is full.

**Setting the default.** `PUT /api/items/{id}/pages/{page}/default` (`reshape`;
operation `set_default_version`) takes `{"version": id}`, a version of the page that
is not its original and not pending, and answers 200 with `{"previous": id}`, the
default it replaced, which is what an undo sends back. When the page is the item's
first, the item's kind, its duration and what a grid answers of it follow, and its
measures are the new default's. It sets the changed date and publishes
`items_changed`. A version that is not the page's is 404; the original, and an item
in the Trash, are `invalid_request`.

**A version to the Trash.** `POST
/api/items/{id}/pages/{page}/versions/{version}/trash` (`reshape`; operation
`trash_version`) moves the version into a new item made in the Trash: one page
holding that version as its default, and otherwise what [a split](#pages) gives a
new item. The page's default, its original, a pending version and an item in the
Trash are `invalid_request`: a default never leaves its page, so every page keeps
one, and a page's only version leaves as [the page](#pages). It
answers 200 with `{"item": id}` and publishes `items_changed` for both items.

- **Its undo** is `POST /api/items/{id}/pages/{page}/versions/rejoin` (`reshape`;
  operation `rejoin_version`) with `{"item": id}`: when that item was made by this
  request's kind from this page and still holds exactly that version, in the Trash
  or out of it, the version moves back as an alternate and the item is deleted.
  Otherwise nothing is changed and it answers `{"versions": 0}`; it answers
  `{"versions": 1}` when it came back. A page at `PAGE_VERSIONS` answers
  `too_many_versions`.

### Editing a picture

Designed by `design-gnome-image-edits` on 2026-12-28 for
[editing a picture](interaction.md#editing-a-picture) (decisions
[0179](../decisions/0179-a-picture-is-edited-in-a-mode-of-the-viewer.md) to
[0185](../decisions/0185-a-saved-edit-is-made-as-a-pending-version.md)), and **not built**. It
stands on [Attachments and versions](#attachments-and-versions).

`POST /api/items/{id}/pages/{page}/versions/edit` (`reshape`; operation
`edit_version`) takes:

```json
{"key": "<id>", "from": "<version>", "flip": false, "turns": 1, "angle": -25,
 "crop": {"x": 1210.0, "y": 905.5, "width": 2140, "height": 1605}}
```

- **`from`** is a version of the page that is a still picture and is not its
  original nor pending. Another kind is `wrong_kind`; one that is not the page's is
  404; a picture of more than `hoard_api::EDIT_PIXELS` (not under 100 million) is
  `too_large` (413).
- **The edit is applied in this order** to the picture as it is shown, its EXIF
  orientation applied: `flip`, a mirror side to side; `turns`, 0 to 3 quarter turns
  clockwise; then the angle and the crop. A flip top to bottom is a flip and two
  turns.
- **`crop`** is a rectangle in the pixels of the picture after the flip and the
  turns: `x` and `y` its centre, each a multiple of 0.5; `width` and `height` its
  size, whole numbers of at least 1. `angle`, a whole number of tenths of a degree
  from -450 to 450, turns the picture clockwise about that centre before the
  rectangle is cut; the result is `width` by `height` pixels.
  - With `angle` 0 the rectangle's edges must lie on whole pixels (`x` is a whole
    number exactly when `width` is even, and `y` with `height`), and the pixels are
    copied, not resampled.
  - Every corner of the rectangle, turned back by the angle, must lie inside the
    picture, within half a pixel.
  - Anything else is `invalid_request`, as is a value out of its range, a number
    that is not whole where it must be, and an edit that changes nothing (no flip,
    no turn, no angle, the whole picture).
- **It makes a pending version** ([decision
  0185](../decisions/0185-a-saved-edit-is-made-as-a-pending-version.md)) and answers
  201 with `{"version": id}`, as [adding a version](#attachments-and-versions) does,
  and what is said there of a pending version holds: it is in no read, it is
  counted by `pending_versions` and towards `PAGE_VERSIONS`, it stays with its page
  through a split and the Trash, and `version_state` answers for it.
- **`key`** is an ID the client makes. A request whose key is that of a version
  this device's earlier request made, pending or joined, makes nothing and answers
  200 with that version: a Save that had no answer is sent again without making the
  edit twice.
- **An `edit` job**, a new kind, makes the file: by [a conversion's](#the-set) rules
  ([decision
  0183](../decisions/0183-an-edited-picture-is-written-as-a-conversion-writes.md)),
  a PNG from a picture stored without loss (a PNG, a lossless WebP, a GIF of one
  frame), with its ICC profile; an AVIF of that quality from any other, its pixels
  converted to sRGB. It is upright and carries no EXIF or XMP: the item's fields
  were read when it was added. An edit of an edit is made from the pixels of that
  edit. `thumbnails` follows it. `converting` reports its progress with `version`.
- **When its last job has ended it joins as the page's default** in one write, with
  `edited_from`, the ID of `from`, `edited_by`, the user, and what
  [setting the default](#attachments-and-versions) does; the write sets the item's
  changed date and changed by and publishes `items_changed` with the device that
  asked. It joins so whatever has become of `from` or of the default meanwhile.
- **An edit whose job fails** is deleted and announced by `version_refused` with the
  reason `edit_failed`, a new one.
- An item in the Trash, a processing item and a page that is pending are
  `invalid_request`; a page at `PAGE_VERSIONS`, pending versions counted, is
  `too_many_versions`.

**Its undo.** `POST /api/items/{id}/pages/{page}/versions/{version}/unedit`
(`reshape`; operation `unedit_version`) takes `{"previous": id}` and answers 204
when all of this holds:

- the version is an edit, is the page's and is its default;
- the caller is the user who made it, and it joined less than
  `hoard_api::EDIT_UNDO` (24 hours) ago;
- no version, pending ones included, is `edited_from` it;
- `previous` is a version of the page that is neither pending nor its original;
- the item is not in the Trash.

Then, in one write, `previous` becomes the page's default, with what
[setting the default](#attachments-and-versions) does, and the version is deleted,
with each of its blobs and thumbnails that nothing else refers to: a blob is one
file a hash, so another version of the same bytes, here or in an item a combine
made, keeps it. The write sets the item's changed date and changed by and publishes
`items_changed` with the caller's device. When anything does not hold, nothing is
changed and it is `invalid_request`: such an edit is a version like any other, and
leaves [by the Trash](#attachments-and-versions).

A version's read gains `edited_from`, the ID or null, which stays when the version
it names has left the page.

### Fields

Built by `fields`. Keys and names are unique among custom fields by `names::fold`; the
rules of keys, types and values are in [data-model.md](data-model.md#fields).

| Operation | Requires | Answers |
|---|---|---|
| `GET /api/fields` | `view` | Every custom field, by lowercase name: `id`, `key`, `name`, `type` (`text`, `number`, `date`, `url`, `choice`, `yes_no`) and `choices` (`id` and `name`, in order; empty unless a choice field), as a JSON array |
| `POST /api/fields` | `define_fields` | 201 with the `Field` made from `key`, `name`, `type` and, for `choice`, `choices` (names, at least one). `invalid_request` for a key the query language cannot write or that holds a control character, a built-in key, a query keyword or a sort word (`random`, `trashed`), one over 64 characters, an empty, over-long or control-character name, `choices` on another type or none on a choice, an unknown type; `name_taken` for a key or name another field has, or two choices the same ignoring case |
| `PATCH /api/fields/{id}` | `define_fields` | Renames (`name`), changes the key (`key`) and the type (`type`), and adds (`add_choices`, names), renames (`rename_choices`, `id` and `name`) and removes (`remove_choices`, IDs) choices, all or none, applied in the order choices removed, renamed, added, then name, key, type; the `Field`. A changed key rewrites the smart collections' saved sorts that name the field, and a changed key or renamed choice their queries ([Collections](#collections)). A type that differs while any item has a value for the field, and removing a choice an item uses, are `in_use`; a choice that is not the field's, choices added to a field that is not a choice after the change, and a change that would leave a choice field with no choice are `invalid_request`; a key or name another field has is `name_taken` |
| `DELETE /api/fields/{id}` | `define_fields` | 204; the field, its choices and every item's value for it are deleted |
| `PATCH /api/items/{id}/fields` | `edit_items` | `clear` (keys) then `set` (`key` and `value`), all or none, answering 204; a key at most once in the request. Keys are matched by `names::fold`, ignoring case and surrounding whitespace (owner's choice, 2026-12-11). A value is checked against the field's type: a string for text (one that is blank once trimmed clears), a number for a number (an integer only up to 2^53 in size; answered as a decimal), an integer of milliseconds for a date, from 0001-01-02 to 9999-12-30 UTC, both days whole, an absolute URL for a URL (at most 2048 characters, with no whitespace or control characters), the name of one of the choices for a choice, a boolean for yes/no. The editable built-in keys are `title`, `description`, `artist`, `album` and `source` (strings; a blank one clears; `source` takes any text, [decision 0077](../decisions/0077-an-items-source-is-any-text.md)), `rating` (an integer 1 to 5) and `date` (an integer of milliseconds in a date's range, the content date). A title, artist or album is at most 1,000 characters, and a description, a source or a text field's value at most 10,000. An unknown key, a built-in key that cannot be edited, a key given twice, a value of the wrong type and a text over its bound are `invalid_request`; an item the caller does not see (a trashed one without `triage`) is `not_found`, also for an empty body |

- **Values.** Each custom value is a row of `item_fields` with one typed column
  ([data-model.md](data-model.md#fields)); `fields::change_item` resolves each key by fold
  (the built-in keys first, then `fields.key_folded`), checks the value against the
  type, and writes only what differs. It answers whether anything changed; only then are
  the item's changed date and changed by set and `items_changed` published, with the
  device, the item's places and `hidden` as its sensitivity.
- **Choices** are rows with IDs of their own, ordered by `position`; a swap of two names
  in one change is written through a parked fold, as the folded names are unique within
  a field.
- `POST /api/fields`, `PATCH /api/fields/{id}` and `DELETE /api/fields/{id}` publish
  `fields_changed` with the device once their write commits; a refused one publishes
  nothing. A `PATCH` that rewrote a smart collection's query publishes
  `collections_changed` after it. Searching and filtering by a field are under [Search](#search), sorting by one
  under [Grids](#grids).

#### Managing fields

Designed by `design-gnome-fields` on 2026-12-30 for
[interaction.md](interaction.md#fields), and **not built**. Everything above this
heading under Fields is built, and changes only where this says so.

| Operation | Requires | Answers |
|---|---|---|
| `GET /api/fields` | `view` | As built, but in the library's order (`position`), not by name |
| `GET /api/fields/{id}` | `define_fields` | The `Field`, with `value_count`: the items that have a value for it, trashed, processing and hidden ones included; and for a choice field each choice's `value_count` |
| `PATCH /api/fields/{id}` | `define_fields` | Gains `before` (a field's ID, or null for the end): moves the field in the order; and `order_choices` (every choice's ID, in the new order), applied after choices are removed, renamed and added. A `before` that is the field itself or no field, and an `order_choices` that is not exactly the field's choices, are `invalid_request` |
| `DELETE /api/fields/{id}` | `define_fields` | Gains `?if_unused=true`: when any item has a value, nothing is deleted and the answer is `in_use` with `items` |
| `GET /api/fields/hidden` | `view` | The keys of the built-in fields that are hidden, as a JSON array |
| `PATCH /api/fields/hidden` | `define_fields` | Body `{"hide": […], "show": […]}`: hides and shows the keys named and leaves the others, so two admins do not undo each other; 200 with the array. A key that is not `rating`, `artist`, `album`, `source` or `date`, and one in both lists, is `invalid_request` |

- **The order** is `fields.position`, integers with gaps as a collection's
  ([Collections](#collections)); the migration gives the fields that exist their
  order by name, and a new field goes last.
- **`in_use` says how many**: from a type's change and a deletion `if_unused`,
  `items`, the field's `value_count`; from a choice's removal, `items` for that
  choice. These counts are of every item, trashed, processing and hidden ones
  included, unlike a tag's: they are what stands in the way, they go only to someone
  who may define fields, and [auth.md](auth.md#sensitive-items) already accepts that
  `in_use` tells of hidden items.
- **A refusal says which part.** `name_taken` from `POST /api/fields` and `PATCH
  /api/fields/{id}` gains `field`: `name`, `key` or `choice`, with the choice's name;
  `invalid_request` from them gains the same `field` where one part is at fault.
- **`order_choices` with `add_choices`** in one request is `invalid_request`: a new
  choice has no ID to name.
- **A type becomes `choice`** by `type` and `add_choices` in one request, as built.
- **Hidden is the clients' to apply.** The library keeps the list (in the `library`
  row) and changes nothing else: a hidden field is still filled by `probe`, still
  answered in an item, still searched, sorted and summarised. A client leaves it out
  of what it shows.
- **Announced.** `PATCH /api/fields/hidden`, a move and a reorder of choices publish
  `fields_changed`, as every change of a field does.
- **Export and import** carry the order and the hidden list ([Export](#export)),
  whichever of them is built second.

### Tags

Built by `tags`. Names and aliases are one namespace across the library, compared by Unicode
case folding, uppercase then lowercase ([data-model.md](data-model.md#tags)); a name is at most 128 characters.

| Operation | Requires | Answers |
|---|---|---|
| `GET /api/tags` | `view` | A range of the top-level tags, or with `?parent={id}` of that tag's children, by `offset` and `limit` (1 to 500, default 100): `total`, `offset`, `until` and the `tags`, each with its aliases, item count and `child_count`. `not_found` for a parent that is no tag. With `?text=`, a range of [the matching tags](#managing-tags) |
| `GET /api/tags/suggestions` | `view` | The tags that complete `?text=`, as an array of `TagSuggestion` (`id`, `name`, `alias` when an alias matched, `parent` as `{id, name}` or null, `item_count`, `matched`: the run's start and end in bytes in the alias or name matched), at most `limit` (1 to 50, default 8). Blank text is an empty list; `invalid_request` for a `limit` outside 1 to 50, no `text` or one over 128 characters |
| `POST /api/tags` | `create_tags_and_collections` | 201 with the `Tag` made at the root, or under `parent`; `name_taken` for a name or alias any tag has; `invalid_request` for an empty, over-long or control-character name, or a parent that is no tag |
| `GET /api/tags/{id}` | `view` | The `Tag`: name, aliases (by lowercase), parent, path from the root (ancestors, nearest last), item count, and [what a tag manager asks](#managing-tags): `own_item_count`, `in_use`, `child_count` |
| `PATCH /api/tags/{id}` | `manage_tags` | Renames (`name`), moves (`parent`: an ID, or null for the root) and adds and removes aliases, all or none, applied in the order aliases removed, name, aliases added, parent; the `Tag`. Smart collections' queries follow a new name and a removed alias ([Collections](#collections)). A parent that is the tag itself, beneath it, or no tag is `invalid_request`; a name or alias another tag has is `name_taken`, which [says who has it](#managing-tags) |
| `DELETE /api/tags/{id}` | `manage_tags` | 204; the tag is removed from every item and its children move to its parent, or the root. Items' changed dates stay |
| `GET /api/tags/{id}/items` | `view` | A grid of the untrashed, ready items carrying that tag itself, not its descendants, as `GridRange` (with `only=ids`, [`GridIds`](#many-items-at-once)), in any field sort or random, `added:desc` by default; the snapshot and the sensitive filter as in [Grids](#grids). `not_found` for no such tag |
| `PATCH /api/items/{id}/tags` | `edit_items` | `add` (tag IDs, or names matched against names and aliases) then `remove` (tag IDs), all or none; the item's tags (`TagRef`, by lowercase name). A name no tag has makes a tag at the root, which also needs `create_tags_and_collections` (403, nothing applied, otherwise). An item the caller does not see is `not_found` |

- **Announced.** `POST /api/tags`, `PATCH /api/tags/{id}` and `DELETE /api/tags/{id}`
  publish `tags_changed` with the device once their write commits; a refused one
  (`name_taken`, `not_found`, `invalid_request`) publishes nothing
  ([Events](#events)). A `PATCH` that rewrote a smart collection's query publishes
  `collections_changed` after `tags_changed`, and a `DELETE` that took the tag off items
  [`items_changed`](#managing-tags) after it.
- **Item counts** (`item_count`, on a tag and on every tile of a list) are the number of
  distinct untrashed, [ready](#items) items the caller sees that carry the tag or any tag beneath it, so
  a count never betrays a sensitive item. The counts of a range of tags are read in one
  query (`tags::item_counts`): the subtrees of all the tags are walked together and the
  distinct items counted per tag asked about. A range of 100 with counts takes 87 ms at
  100k items ([Measured](#measured-at-10k-and-100k-items)).
- **Suggestions** (`tags::suggestions`, owner's choice, 2026-12-09). The text is folded
  as names are (`names::fold`, trimmed), and then, like each name it is compared with,
  loses its accents: in NFD, without its combining marks (`names::base`, as a text sort
  compares; owner's choice, 2026-12-28, issue #215), so "pokemon" suggests "Pokémon" and
  "pokémon" suggests "Pokemon". Text of marks alone suggests nothing. Accents still tell
  two tag names apart. A name or alias matches when its folded form, so stripped, starts
  with the text at its start or at the start of a word: after a character that is not
  part of a word, a part being alphanumeric (`char::is_alphanumeric`) or a combining
  mark (Unicode category M, through `icu_properties`). Words are told on the folded form
  with its marks, which folding "İ" leaves alone as a dot above, so "stanbul" is not a
  later word of "İstanbul", and "mon" is none of "Pokémon" in any spelling (owner's
  choice, 2026-12-11, issue #103). A tag is answered once, by its best match, ranked by
  an exact name (equal to the text, accents aside), then a start of the name or alias
  before a start of a later word, a name before an alias at each, and at each of those a
  match that holds with the accents typed (nor has a mark right after it) before one that
  does not; ties go to the tag
  carrying more items itself, then to the folded name. The order uses each tag's own
  pairs in `item_tags`, counted by key for the candidates of the ranks that fit in
  `limit`, and not filtered for the Trash, readiness or sensitivity, so it may differ
  from the `item_count` shown (read, as the tiles' are, for the tags answered only), and
  a hidden item can nudge it: sensitive is a viewing preference, not a secret
  ([auth.md](auth.md)), and the order leaks no more than a tag's presence.
  Matching reads a final sigma `ς` as `σ` on both sides, so that a typed prefix ending in
  a sigma matches (folding gives `ς` only at the end of a word); the stored folded names are
  unchanged. The text's length (at most 128 characters) is counted after trimming.
  The matched run is found on the name or alias as shown: from the start of the word,
  the shortest run whose fold without accents equals the text's, with the marks that
  follow its last letter, or the rest of the word where folding changes length (`ß` and
  `ss`). The read is every `tag_names` row whose folded name without accents
  (`hoard_base`, a SQL function) contains the text (`instr`), ranked in Rust; its time is
  under [Measured](#measured-at-10k-and-100k-items).
- **Children's snapshot.** `until` is the greatest tag ID among the children when the list
  was first read; a later range sends it back and tags with a greater ID are left out of
  the range and the total. IDs are never given again (`AUTOINCREMENT`), so a deleted
  tag's ID is never given to a newer tag that would then be left out wrongly. A tag
  that is deleted or moved away still shifts the positions after it, as an item leaving
  a place does. A tag moved in under the parent with an ID at or below `until` appears
  in the range and shifts the positions after it, and a rename reorders the list, since
  it is ordered by name.
- **Matching.** A tag implies its ancestors, computed at match time: `tags::carries_sql`
  gives the condition that an item carries a tag or any tag beneath it (a recursive
  query over `tags.parent_id`), which [a search](#search) compiles a tag scope to;
  `tags::subtree` reads the IDs of a tag and every tag beneath it, which a search
  resolves a tag term to; `tags::resolve` finds a tag by a name or alias. A move writes
  one row.
- **A tag's items** are `items::grid::Place::Tag`: the condition is the tag's own pairs
  in `item_tags`, sorted as asked. A tag's pairs are read by the primary key of
  `item_tags` and each item by its ID, so no row of `items` that does not carry the
  tag is read, but ordering them takes a temporary B-tree (accepted with the slice's
  plan), so a very large tag's range costs more than All's. A unit test
  checks the plan.
- **A file's keywords** (slice `file-tags`). `tags::add_named` puts on an item the tags
  its file's keywords name ([data-model.md](data-model.md#tags)): each keyword is
  resolved, and one that names no tag and holds a `|` is resolved again by its part after
  the last one. What is no valid name (empty, over 128 characters, with a control
  character) is not looked up, which does not stop the part after the last `|` from
  being. The pairs are recorded as added by who added the item; the item's row
  is not touched, and no tag is made. The `probe` job calls it in its write, for a
  processing item only, so nothing is announced for it: the item is announced when it is
  ready.
- **Tagging.** `change_item` resolves the choices, makes tags for names that match none
  (when allowed), adds the pairs that are new (recording the caller and the time) and
  removes those named, in one write. It answers whether the item's tags changed,
  compared before and after; only then are the item's changed date and changed by set
  and `items_changed` published, with the device.

#### Managing tags

Designed by `design-gnome-tags` on 2026-12-28 for [interaction.md](interaction.md#tags).
Built by `manage-tags`, and the merge by `merge-tags`.

| Operation | Requires | Answers |
|---|---|---|
| `GET /api/tags?text=` | `view` | A `TagRange` (`total`, `offset`, `until`, `tags`), by `offset`, `limit` and `until` as [the list of children](#tags), of the tags anywhere in the tree with a name or alias that matches the text as [suggestions](#tags) match it, by folded name and then ID. Each is a `TagSummary` (`id`, `name`, `aliases`, `item_count`, `child_count`) with its `path` (`[{"id", "name"}, …]` from the root, left out at the root) and, when an alias matched and the name did not, `alias`, the best of those that matched. `text` with `parent`, and a text over 128 characters after trimming, are `invalid_request`; blank text, and marks alone, is an empty range |
| `PATCH /api/tags` (`move_tags`) | `manage_tags` | Body, a `TagsMove`, `{"tags": [id, …], "parent": id or null}`: moves them under `parent`, or to the root, all or none. A tag named that is beneath another tag named moves with that one and is not moved itself; one named twice is moved once. 200 with `TagsMoved`, `{"was": [{"id": id, "parent": id or null}, …]}`: the tags whose parent changed, each with the one it had. Or body `{"restore": was}`, which puts each back and answers `was` in turn. `not_found`: a tag named, a parent, or a parent in a `restore`, that is no tag (owner, 2026-12-31, as for collections). `invalid_request`: a parent that is one of them or beneath one; a `restore` whose whole outcome has a tag beneath itself; a tag named twice in a `restore`; `tags` with no `parent`; `restore` beside another member; neither form; an unknown field. Its body may be `SELECTION_BODY`, since a `was` can name 100,000 tags |
| `POST /api/tags/merge` (`merge_tags`) | `manage_tags` | Body, a `TagsMerge`, `{"tags": [id, …], "into": id}`, both required: merges each into `into` as [data-model.md](data-model.md#tags) says, in one write, all or none. One named twice is merged once; tags beneath one another, and beneath `into`, may be named together. 200 with the `Tag` merged into, as the caller sees it; with no tag named too, which changes nothing. `not_found`: a tag named, or `into`, that is no tag. `invalid_request`: `into` among `tags`, or beneath one of them; an unknown field |
| `POST /api/tags/delete` (`delete_tags`) | `manage_tags` | Body, a `TagsDelete`, `{"tags": [id, …], "if_unused": bool}` (false when left out): deletes each as `DELETE /api/tags/{id}` deletes one, in one write; the children of a deleted tag move to its nearest ancestor that is not deleted, or the root. 204. An ID that is no tag, and one named twice, are passed over. With `if_unused`, when any of them is carried by an item or holds a tag that is not itself named, nothing is deleted and the answer is 409 `tags_in_use` with `"in_use": {"items": n, "more": bool, "children": n}`: the distinct untrashed, ready items the caller sees that carry one of them itself, whether other items carry one (trashed, processing or hidden), and the tags directly beneath them that are not named |

- **At most `hoard_api::SELECTION_IDS` tags** to a request, named twice or not, and more
  is `invalid_request`.
- **A `Tag` also answers** `own_item_count`, the untrashed, ready items the caller
  sees that carry the tag itself; `in_use`, whether any item at all carries it,
  trashed, processing and hidden ones included; and `child_count`, the tags directly
  beneath it. A tag of a list answers `child_count` too, for a tree's expander. The
  `child_count` of a range is one grouped query. A client reads an older server's answer
  without them as 0 and false.
- **The text range** and suggestions read and match the names by one function
  (`tags::matches`), so that they cannot come to differ. The range sorts every match, then
  reads paths, aliases and counts for its page's tags alone. Its `until` is the greatest
  tag ID among the matches when first read.
- **`name_taken` says who has the name**, from `POST /api/tags` and `PATCH
  /api/tags/{id}` (its name and its added aliases): `taken_by`,
  `{"id": …, "name": …, "alias": …, "path": […]}`, the tag, the alias (null when the name
  is its name) and its path from the root as a `Tag` answers it; and `refused`, the name
  or alias refused, as the request gave it.
- **A merge's pairs.** An item that carries both tags keeps the pair of `into` as it
  is. Any other pair moves to `into` with who added it and when; of several merged tags'
  on one item, the earliest, and of those added at one moment the one of the lowest tag
  ID. The merge is the library's: trashed, processing and hidden items are changed as the
  others are. Every item that carried a merged tag has its changed date and changed by
  set, one that carried `into` already too.
- **A merge's names.** The merged tag's name and aliases become aliases of `into`;
  the one namespace has no clash to refuse, since they were the merged tag's. So a
  smart collection's query that uses one finds what `into` does, and its text stays.
- **Announced.** A move, a restore, a merge and a deletion each publish `tags_changed`
  once when their write commits; one refused, or that changed nothing, publishes nothing. A
  merge that changed items' pairs, and a deletion that took a tag off items, one tag's
  through `DELETE /api/tags/{id}` too, publishes `items_changed` as well, by
  [the rules of a change over a selection](#many-items-at-once) (`selection::Changed`):
  the sensitive items apart, processing ones in none, `many` above 500. The notice
  names no tag (owner's choice, 2026-12-31): `places` holds All, the Inbox and the Trash
  alone, as a [filing's](#arranging-and-filing-many), and a
  client reads any `items_changed` as maybe changing a tag's grid. A deletion leaves the
  items' changed dates as they are.
- **Budget** (owner's choice, 2026-12-31), judged by medians: in a library of 100,000
  items, a top level of 10,000 tags read whole with its counts, which the tag manager
  does ([core.md](core.md#tags)), within 1 s, and a `?text=` range of 100 over 10,000 tags
  within 100 ms; in one of 1,000,000, a merge and a deletion of a tag that 100,000 items
  carry within 5 s each. The two lists are measured at 1,000,000 too, for the record.
- **Measured** (2026-12-31, on the owner's desktop, release build, the scratch library on
  disk, medians of five, `tests/selection_at_scale.rs`), with 10,000 top-level tags, two
  on each item:

  | | 100,000 items | 1,000,000 items | Budget |
  |---|---|---|---|
  | The top level read whole, in 20 ranges of 500 | 229 ms | 5.98 s | 1 s at 100,000 |
  | A `?text=` range of 100, a text all 10,000 tags match | 10 ms | 66 ms | 100 ms at 100,000 |
  | A `?text=` range of 100, a text one tag matches | 4 ms | 5 ms | 100 ms at 100,000 |
  | Deleting a tag that 100,000 items carry | | 1.06 s | 5 s at 1,000,000 |
  | Merging a tag that 100,000 items carry into one that none carries | | 2.58 s | 5 s at 1,000,000 |
  | Merging it into one that 100,000 carry, half of them the same | | 2.55 s | 5 s at 1,000,000 |

  A merge writes the pairs item by item, in the order of the index `item_tags_by_item`;
  written by date alone, the two merges took 4.62 s and 4.16 s.

### Collections

Built by `collections`. A collection's name is unique among its siblings, compared as tag
names are (`names::fold`; at most 128 characters), and holds no `/`, which separates the
levels of a path in a query's `in:`; a smart collection has no children
([data-model.md](data-model.md#collections)).

| Operation | Requires | Answers |
|---|---|---|
| `GET /api/collections` | `view` | A range of the top-level collections, or with `?parent={id}` of that collection's children, in their manual order, by `offset` and `limit` (1 to 500, default 100): `total`, `offset`, `until` and the `collections`, each with its kind and item count. `not_found` for a parent that is no collection; a smart one has no children, so an empty range |
| `POST /api/collections` | `create_tags_and_collections` | 201 with the `Collection` made at the end of those at the top level, or in `parent`; with `smart` (`query`, and `sort`, default when left out) a smart one. `name_taken` for a name a sibling has; `invalid_request` for an empty, over-long or control-character name, a parent that is no collection or is smart, a `sort` that does not parse, names a key no field has, or is `collection` or `trashed`, and a body that does not parse |
| `GET /api/collections/{id}` | `view` | The `Collection`: name, kind, parent, path from the top level (ancestors, nearest last), item count, the number of collections beneath it at every depth (`collection_count`), and a smart one's query and sort |
| `PATCH /api/collections/{id}` | `arrange_collections` | Renames (`name`), moves (`parent`: an ID, or null for the top level), reorders (`before`: a sibling's ID, or null for the end) and changes a smart one's `query` and `sort` (null: the default), all or none; the `Collection`. A moved collection goes to the end of its new siblings unless `before` is given; the same parent, or none given, leaves it where it is. Smart collections' queries follow a new name and a move. A parent that is the collection itself, beneath it, smart or no collection, a `before` that is not a sibling after the move (itself included), a `sort` refused as when made, and a `query` or `sort` for a regular collection are `invalid_request`; a name a sibling has, in the parent it ends up in, is `name_taken` |
| `DELETE /api/collections/{id}` | `arrange_collections` | 204; the collection and every collection beneath it are deleted (explicitly, deepest first, as a cascade would nest past SQLite's trigger depth in a deep tree), with their pairs; the items stay, and so do their changed dates |
| `GET /api/collections/{id}/items` | `view` | A grid as `GridRange` (with `only=ids`, [`GridIds`](#many-items-at-once)): of a regular collection, the untrashed, ready items in it itself, not the collections beneath it, in `collection` (default), any field sort or random; of a smart one, its stored query's matches as [a search](#search) with the scope `all` answers them, in any field sort or random, by default its saved sort, or `added:desc` when it has none or its key no longer names a field, its dates read at the request's `utc_offset` (minutes, default 0, read only for a smart one). A smart one's `GridRange` also says `query`, the stored query its items were read by, read in the same transaction, on the empty answer too; no other range has it, and `GridIds` never does. The snapshot and the sensitive filter as in [Grids](#grids). `not_found` for no such collection; `invalid_query` for a smart one whose query has mistakes now (a tag it names was deleted, say) |
| `PATCH /api/collections/{id}/items` | `edit_items` | 200 with what it did, a `CollectionItemsChanged` ([below](#arranging-and-filing-many)). `remove`, then `add` (at the end, in the order given), then `move` (`items`, in the order given, before the item `before`, or at the end when it is null; or [with `keep`](#arranging-and-filing-many) in the order they have), all or none. Adding an item that is there and removing one that is not change nothing; IDs repeated count once; an item the caller does not see (a trashed one without `triage`), or that is no item, is `invalid_request`, as is an item to move or a `before` that is not in the collection, a `before` that is among the items moved, and a smart collection. `not_found` for no such collection |

- **The order.** Positions are integers with gaps (`collections::GAP`, 1024), kept in
  `collections.position`, among the siblings, and `collection_items.position`, among a
  collection's items, never on `items`: an item has a position in each collection it is
  in. A collection made, moved or filed at the end takes the greatest position plus the
  gap. Rows moved before another take positions evenly between it and the row before it;
  when the space is too small (or the rows moved are more than the gap has room for), the
  rows before the target are renumbered downward from it, the moved rows among them, half
  a gap apart (the nearest gets the target's position less 512, the next 512 less again,
  and so on, below zero if need be), in the same write. Rows a gap apart take up the
  shift, so it ends at the first row that is low enough already: where they are, a move
  changes about twice as many rows as it moves, however long the collection is. No
  position ever rises except
  a moved row's or one that a [`refile`](#arranging-and-filing-many)'s `put` raises, and
  a move never touches rows after its target, so a move takes no item that is not moved
  out of a snapshot, whose bound is a position; a row renumbered downward may come into a
  snapshot's range, as a moved one does. New rows put before another make room for
  themselves the same way (`collections::room`). `collections::place` answers every row
  whose position a move changed, with the position it had. Ties (which a corrupt order
  has, or a `refile` that puts an item where another has come to be) are broken by the ID,
  in the same direction. A move that leaves the order as it is writes nothing and is not
  announced.
- **Item counts** (`item_count`) are the number of distinct untrashed, [ready](#items)
  items the caller sees that are in the collection or any collection beneath it (a
  recursive query over `collections.parent_id`). A smart collection's is how many
  untrashed, ready items the caller sees its query matches, its dates read in UTC (`search::count`), and null while the query
  has mistakes. The regular collections of a range are counted in one query
  (`collections::item_counts`, as for tags); each smart one is a search of its own. A
  range of 100 takes 47 ms at 100k items ([Measured](#measured-at-10k-and-100k-items)).
- **A smart collection's query** is checked against the library when it is made and when
  it changes, as a search's is (`search::check`); one with mistakes is refused as
  `invalid_query` with its mistakes, and one over 4096 bytes as `invalid_request`. The
  library can change under a stored query afterwards: its grid then answers
  `invalid_query` and its count is null. Its sort is checked when it is given
  (`collections::check_sort`: it parses, its key names a field, and it is one a search
  offers) and stored in the library's spelling, the one a grid answers in `sort`.
  Changing a field's key rewrites, in the same write, every saved sort whose key folds
  to the old one (`collections::rename_sort_key`; owner's choice, 2026-12-11, issue
  #91); a sort stored before this rule keeps its text until then. A field it names may
  be deleted afterwards, and the grid then falls back to `added:desc`.
- **A stored query follows what it names** (`search::names`; owner's choice, 2026-12-28,
  issue #212): a tag's rename and an alias's removal, a collection's rename and move (and
  those of one above it), a field's changed key and a choice's rename. In the same write,
  each name in the text that no longer finds what it found is replaced by the thing's
  present name (a tag's name, a field's key, a choice's name, a collection's path from
  the top level), quoted where the printer's rules ask, or where it holds `,` or `..`.
  The rest of the text stays byte for byte, as does a name that still finds the same
  thing (an alias, another case). A list holding a name that needs quotes is written as
  alternatives, `(mood:"very, calm" or mood:happy)`. A name whose thing was deleted
  stays, a mistake. A query that would then pass 4096 bytes, would not find what it
  found, or would gain a syntax error (parentheses nested too deep), is left as it was
  and a warning logged. A user's rename is not followed:
  `added_by:` and `changed_by:` naming them have mistakes (issue #410).
- **Children's snapshot.** `until` is the greatest collection ID among the children when
  the list was first read; a later range sends it back and collections with a greater ID
  are left out of the range and the total. IDs are never given again (`AUTOINCREMENT`).
  A collection deleted or moved away shifts the positions after it, a collection moved
  in under the parent with an ID at or below `until` appears in the range, and a
  reorder moves it, as they do for tags.
- **A collection's items** are `items::grid::Place::Collection`. In its own order the
  queries read the collection's pairs in `collection_items` by `collection_items_in_order`
  (collection, position), joined to `items` by ID, and the sort value and the snapshot
  are the item's position in the collection: items filed (or moved to the end) after the
  first range are left out of the range and the total; one moved before another gets a
  lower position and so appears and shifts the positions after it. In any other sort the
  condition is the tag's: the collection's pairs read by key, sorted as asked, which takes
  a temporary B-tree (accepted with the slice's plan).
  Unit tests check the plans.
- **Filing.** `change_items` checks every item named (it is one the caller sees, a
  trashed one only with `triage`), applies the three parts in one write, and answers which
  items were added, removed and moved. Adding and removing set the item's changed date
  and changed by; moving does not. It publishes `items_changed` for the items added,
  removed, or named to move when the order changed, by the rules of
  [a change over a selection](#many-items-at-once) (`selection::Changed`): the sensitive
  ones apart, `many` above 500, a processing item in none. An item only renumbered kept
  its place among the others and is not announced. A request that changes nothing sets and
  publishes nothing. A collection's own changes (made, renamed,
  moved, reordered, deleted, [several at once](#several-collections-at-once) too) publish
  `collections_changed` with the device, once the
  write commits; a refused one publishes nothing.
- **Matching.** `collections::holds_sql` gives the condition that an item is in a
  collection or any collection beneath it, which [a search](#search) compiles a scope
  to; `collections::subtree` reads the IDs of a collection and every one beneath it,
  which a search resolves an `in:` term to.

#### Arranging, and filing many

Designed by `design-gnome-collections` on 2026-12-28 for
[interaction.md](interaction.md#collections). Filing a selection and one collection's
items are built by `file-items`, and [several collections at once](#several-collections-at-once)
by `arrange-collections`.

**Filing a selection** is three more changes of `PATCH /api/items`
([Many items at once](#many-items-at-once)), one to a request like the others, each
needing `edit_items`:

| Change | Does | Answers, with `count` and `changed` |
|---|---|---|
| `file`, `{"into": id, "out_of": id, "before": item, "order": grid}`, the last three optional (`hoard_api::FileItems`) | Adds every item of the selection that is not in the regular collection `into` to it: at its end, or before its item `before`. They are added in the order a grid has them: for `all` the selection's own, for `items` the grid `order` names (`{"in": …, "sort": …}`, as `all` names one), which is the grid the selection was made in. An item that grid does not hold comes after those it holds, by its ID; a random sort promises no order; `items` with no `order` are added in the order given. With `out_of`, in the same write, takes out of that regular collection every item of the selection that is in it, whether or not it was added | `added`, the IDs it added; with `out_of`, `taken`: `[{"item": …, "position": …}, …]`, the items it took out, each with the position it had there; with `before`, `moved`, in the same form: the items already in `into` that were renumbered to make room, most often none. `changed` is every item added or taken out |
| `unfile`, `{"out_of": id}` (`UnfileItems`) | Takes every item of the selection that is in the regular collection out of it | `taken`, as above |
| `refile`, with no `of`: `{"put": [{"collection": id, "was": […]}, …], "take": {"collection": id, "items": [id, …]}}`, either part or both (`Refile`) | The undo of the two above and of a reorder. `put` gives each item of `was` (`[{"item": …, "position": …}, …]`) the position it names in that collection, filing it there when it is not in it, for each collection listed; `take` takes the items named out of its own, which may be one of those; `take` goes first. One write. Between them the parts name at most `hoard_api::SELECTION_IDS` distinct items, one in the lists of two collections counted once | |

- **The order** is read before anything is written (`selection::edited_in_order`), by the
  statement that makes the grid's range (`items::grid::ids_among`, `search::ids_among`), so
  it cannot come to differ from what the grid showed, also when the grid is of `into` or
  `out_of`. A smart collection's default is its saved sort. `order` has no `until`: it is
  the grid as it stands.
- **A stale `order` does not refuse a filing** of `items` ([decision
  0212](../decisions/0212-items-picked-by-hand-are-filed-though-their-grid-changed.md)): the grid it
  names says only in what order they land. One the library cannot read holds none of
  them, so they are added by their IDs: a tag or a collection that is no more, a smart
  collection whose query is another by now, one of another kind than named, a search that
  is no longer valid, a sort by a field that is no more. Refused all the same: a `sort`
  that is no sort's text, the Trash for a caller without `triage`, `order` with `all`, and
  any database error.
- **A position** is the collection's own (`collection_items.position`), an integer a
  client hands back as it was given and never reads (`hoard_api::ItemPosition`). One further
  than 2^53 from 0 (`hoard_api::POSITIONS`) is refused, so that none made later overflows
  and any client's JSON holds it exactly; no position the library made is refused unless
  it was first given one near the bound. Put back, an item sits where it
  sat among those that have not moved since; two items with one position are ordered
  by their IDs, as the order's rule for ties has it.
- **What a reorder answers** is every item whose position the write changed: the
  items moved, and any the [order's rule](#collections) renumbered to make room for
  them, each with the position it had. Putting each of them back restores the order
  exactly, which the moved items' positions alone would not after a renumbering.
  An item the caller does not see is left out, so that no answer betrays one (owner's
  choice, 2026-12-30): after a renumbering the undo is then exact for what the caller
  sees, and a hidden item may stand elsewhere among its neighbours.
- **What `file` renumbered** (`moved`) is answered by the same rule, hidden items left out
  (owner's choice, 2026-12-30). Those items are not in `count` or `changed`, keep their
  changed date and are not announced.
- **Undo.** Of `file`: `refile` with `take` of `into` and `added`; with `before`, also `put`
  of `into` and `moved`; with `out_of`, also `put` of `out_of` and `taken`, so an item that
  was already in `into` stays there. Of `unfile`: `refile` with `put`. Changes undone in
  turn, the last first, are so undone exactly, in positions and not in order alone, but for
  hidden items and a `moved` that was null ([decision
  0204](../decisions/0204-filing-answers-what-it-renumbered.md)). An item an undo files again is filed by whoever
  undid it, then (`added_by`, `added_at`): only its position is put back.
- **Refused:** `into`, `out_of` or a collection of a `refile` that is no collection is
  `not_found`, with nothing applied, so an Undo after a collection was deleted fails
  whole; one that is smart, `into` and `out_of` the same, a `before` that is not in `into`
  or that the caller does not see (one answer for both), `order` with `all`, a `refile` with
  neither part (an empty `put` is none) or with `of`, an item twice in one `was`, a
  collection twice in `put`, and more items than the limit, are
  `invalid_request`.
  Of an `order`, only a `sort` that is no sort's text and the Trash without `triage` are
  refused (above).
- **Passed over, and no error**, as for every change of the operation: an item
  already there (for `file`) or not there (for `unfile`), an ID that is no item, an
  item the caller does not see. A trashed item is filed only by someone with
  `triage`, as by the single operation.
- **More than the limit on IDs** answers `changed`, `added` and `taken` as null with
  its `count`, and cannot be undone. A reorder that changed more positions than the
  limit answers `moved` as null, likewise. A `file` answers `moved` as null when those
  items and the ones of `changed` are together more than the limit; it is then undone
  without them, which restores the order and not every position.
- **Each item added or taken out** has its changed date and changed by set; one that
  `put` only moves has not. The notice is `items_changed` for the items, `many` above
  500. It names no collection (owner's choice, 2026-12-30): `places` holds All, the Inbox
  and the Trash alone, and a client reads any `items_changed` as maybe changing a
  collection's grid, as it does a tag's.
- **Budget** (owner's choice, 2026-12-30): 5 s for each of `file` with `out_of` and
  `unfile` over 100,000 items in a library of 1,000,000, and `refile` of 100,000
  positions, judged by medians.
  Measured by `tests/selection_at_scale.rs` (`a_filing_of_100_000_of_a_million_items`) on
  the developer's machine on 2026-12-30, release build, library on disk, medians of five.
  The 100,000 items lie all over the library, in a collection of their own, and are filed
  out of it into another that holds 100,000 others, a gap apart: at its end (before its
  first item takes 2.00 to 2.53 s) and before its last, where there is no room and as many
  of the others are renumbered:

  | Change | `items`, `order` All | `items`, `order` the collection | `all`, the collection | `all`, a tag |
  |---|---|---|---|---|
  | `file` with `out_of`, at the end | 2.00 s | 2.06 s | 2.18 s | 2.19 s |
  | `refile` with `put` and `take`, its undo | 2.28 s | 2.38 s | 2.43 s | 2.39 s |
  | `file` with `out_of`, before the last | 2.37 s | 2.43 s | 2.57 s | 2.74 s |
  | `refile` with `put` and `take`, its undo | 2.34 s | 2.43 s | 2.42 s | 2.62 s |
  | `unfile` | 1.47 s | 1.51 s | 1.61 s | 1.59 s |
  | `refile` with `put`, its undo | 1.82 s | 1.88 s | 1.90 s | 1.95 s |

  A reorder of all 100,000 items of the collection takes 0.71 s, and its undo, a `refile`
  that only moves them, 0.92 s. Moving one item into a used-up gap before the last of
  100,000 takes 5 ms, and so does its undo.

**One collection's items.** `PATCH /api/collections/{id}/items`, which files, takes
out and reorders items named one by one, answers 200 with what it did
(`hoard_api::CollectionItemsChanged`): `added`, the IDs added; `removed` and `moved`, each
`[{"item": …, "position": …}, …]` with the position the item had before, `moved` being
[what a reorder answers](#arranging-and-filing-many) less the items this request added,
which had none. An app undoes a reorder with `refile`'s `put` of `moved`, and one item's
removal with `put` of `removed`.

Its `move` takes two more members, for a selection moved by hand:

- `"keep": true`: the items moved keep the order they have in the collection,
  whatever order the request names them in, and end side by side. An item named that
  is not in the collection is passed over, where without `keep` it refuses the
  request; a `before` that is among the items moved means the first item after it
  that is not, or the end.
- `"to"` (`hoard_api::MoveTo`), in place of `before`, with `keep`: `"start"`, `"end"`,
  `"earlier"` (before the item that precedes the first of them in the order) or `"later"`
  (after the item that follows the last of them). A step goes past the items the caller's
  grid does not show, and one that has nowhere to go writes nothing: `earlier` when the grid
  shows none before the first of them, `start` when it shows none before the last of them
  but themselves, and the same at the other end. So a hidden item at the start or the end
  is not betrayed by a move that seems to do nothing. `to` without `keep`, or with a
  `before`, is `invalid_request`.

Its route takes the larger body of a [selection](#many-items-at-once), so that a
selection of any size a request can name is moved by hand; `add`, `remove` and `move`
each name at most `hoard_api::SELECTION_IDS` items.

##### Several collections at once

`collections::arrange` and `delete_many`, on the two operations below; each is one write,
all of it or none, and needs `arrange_collections`.

| Operation | Body | Answers |
|---|---|---|
| `PATCH /api/collections` (`move_collections`) | A `CollectionsMove`, in one of two forms. A move: `{"collections": [id, …], "parent": id or null, "before": id or null, "keep": bool, "to": "start" \| "end" \| "earlier" \| "later"}`, with `parent` required and the last three optional. A restore: `{"restore": [{"id": …, "parent": id or null, "position": …}, …]}`, alone, `parent` present in each. An unknown field, in the body or in a place of a `restore`, is refused | 200 `CollectionsMoved`, `{"was": [{"id": …, "parent": id or null, "position": …}, …]}`: every collection whose parent or position the write changed, those renumbered to make room included, with the parent and position it had; empty when nothing changed |
| `POST /api/collections/delete` (`delete_collections`) | A `CollectionsDelete`, `{"collections": [id, …]}` | 204. Each named is deleted with every collection beneath it, as `DELETE /api/collections/{id}` deletes one; an ID that is no collection is passed over, one beneath another named and one named twice included. The items stay, and so do their changed dates |

- **A move** puts the collections inside `parent`, or at the top level with null, in the
  order given (one named twice is moved once), before the sibling `before` or at the end.
  With `keep` they take the order they have: those of one parent in their order there, the
  parents in the order the request first names one of theirs. With `keep`, a `before`
  among them means the first sibling after it that is not, and it must be in `parent`
  already. `to`, in place of `before`, only with `keep` and only for collections that are
  in `parent` already, steps them among their siblings as it does [one collection's
  items](#arranging-and-filing-many); every collection is seen, so a step goes past none,
  and one with nowhere to go changes nothing.
- **A restore** puts each collection under the parent and at the position named, which is
  `collections.position` handed back as it was given (no more than `hoard_api::POSITIONS`
  from 0). Sent the `was` of a move, it puts the tree back exactly, after a renumbering
  and after a step too, and answers `was` in turn: exactly, unless a position was first put
  near the bound (`POSITIONS`), past which none is taken back. A `was` of more than
  `hoard_api::SELECTION_IDS` collections, those renumbered counted, is refused as any list
  of more is. A `restore` whose collection or parent is gone since is `not_found`.
- **Refused:** a collection named, a `parent`, or a parent in a `restore` that is no
  collection is `not_found`. `invalid_request`: a smart parent; a parent that is one of
  them or beneath one, by the tree as the whole request would leave it; a `before` that is
  not a sibling after the move; a collection named twice in a `restore`; more than
  `hoard_api::SELECTION_IDS` (for either operation); a position out of range; a body that
  is neither form. A name another collection has in the parent both would end up in is
  `name_taken`, with `collection`, the ID of one the request moved there. Two that swap
  parents and share a name are both moved, so it is how the request leaves them that
  counts.
- **The write** takes the names of the collections whose parent changes out of the way
  first (`folded` becomes `/` and the ID, which no name can be), so that the index of one
  name per parent never meets a state between. Positions follow the
  [order's rule](#collections). Smart collections' queries follow a move and a restore.
- Each publishes `collections_changed` once, with the device, when its write commits, and
  nothing when it is refused or changes nothing.
- A `Collection` also answers `collection_count`: how many collections are beneath it,
  at every depth, for the question an app asks before deleting it. A smart one's is 0.
- Renaming one collection, and placing one before a sibling, are `PATCH
  /api/collections/{id}`; stepping one among its siblings is `PATCH /api/collections` with
  `keep` and `to`.

### Slideshows

Designed by `design-gnome-saved-slideshows` on 2026-12-29 for
[a saved slideshow](data-model.md#slideshows), and **not built**: no operation here
exists yet. The slice that builds it writes the exact schemas into this section.
Playing one asks nothing more: its source is read as a grid or a search is
([Grids](#grids)).

| Operation | Requires | Answers |
|---|---|---|
| `GET /api/slideshows` | `view` | Every slideshow, as `Slideshow`s, in order of name (`hoard_sort_key`, ties by ID). The list is whole: a library holds at most `hoard_api::SLIDESHOWS` (500) |
| `POST /api/slideshows` | `manage_slideshows` | 201 with the `Slideshow` made from `name`, `views` and `layout`, and `playing` and `soundtrack` where given (their defaults otherwise) |
| `GET /api/slideshows/{id}` | `view` | The `Slideshow` |
| `PATCH /api/slideshows/{id}` | `manage_slideshows` | Changes `name`, `views` with `layout`, any member of `playing`, and `soundtrack` (an ID, or null for none), all or none; the `Slideshow` |
| `DELETE /api/slideshows/{id}` | `manage_slideshows` | 204; the slideshow alone is deleted |

**A `Slideshow`** is its `id` (an integer, never given again), `name`, `views`,
`layout`, `playing` and `soundtrack`. It has one view until
[layouts](data-model.md#slideshows) are built, and one to
`hoard_api::SLIDESHOW_VIEWS` (8) after:

| Member | Is |
|---|---|
| `views` | The views, tiles and overlays, overlays lying in this order. Each is the members of the next table |
| `layout` | A tree: `{"view": id}`, or `{"split": "row" or "column", "ratio": 0.1 to 0.9, "first": …, "second": …}`. Its leaves are the views with no `over`, each once. For one view, `{"view": id}` |
| `playing` | `repeat` (true); `transition`, `none`, `crossfade` or `slide` (`crossfade`) |
| `soundtrack` | Null, or a collection's `id` with, in an answer, its `name` |

**A view** is:

| Member | Is |
|---|---|
| `id` | An integer of the client's choosing, unique in the slideshow |
| `source` | `{"place": "all"}` or `"inbox"`; `{"tag": id}`; `{"collection": id}`; `{"search": {"q": …, "scope": …}}`, the scope as [Search](#search) takes it but `trash`; or null when the tag or the collection it named is deleted. A search whose scope was deleted keeps its `q`, with `scope` null |
| `source_name` | In an answer only: a tag's or a collection's name and its `path` from the top level, a collection's `kind`; for a search with a tag's or a collection's scope, that scope's name. Null with a null source |
| `source_gone` | In an answer only: null, or what was deleted: `"tag"`, `"collection"`, or `"scope"` for a search's scope. A view with one plays nothing |
| `source_broken` | In an answer only: true when the source is a search, or a smart collection, whose query has mistakes now |
| `order` | `"source"`, `"shuffled"`, or a sort as `hoard_api::Sort` writes it, which may not be `random`, `collection` or `trashed` |
| `interval` | Seconds, 1 to 600 (default 5) |
| `item_sound` | Default true |
| `longest` | Seconds: 0 for no limit, 30, 60 or 300 (default 0) |
| `fit` | `"fit"` (default) or `"fill"` |
| `over`, `opacity` | An overlay's alone, and then both: `over` a tile's `id` or `"all"`; `opacity` 10 to 90 |

- **Names.** Unique among slideshows as `names::fold` compares them, trimmed, not
  empty, at most 128 characters, no control characters; `/` is allowed, since no
  query names a slideshow. A name another slideshow has is `name_taken`.
- **What is checked when it is given.** A tag or a collection that is not there, as
  a source, a scope or a soundtrack, is `not_found`. The
  Trash as a place or a scope, a sort refused as a smart collection's is, a value of
  `playing` out of its range, and a body that does not parse are `invalid_request`.
  A search's query is checked as a smart collection's is: `invalid_query` with its
  mistakes, and over 4096 bytes `invalid_request`. A soundtrack that is no
  collection is `invalid_request`. `POST` in a library that holds
  `hoard_api::SLIDESHOWS` is `too_many_slideshows` (409), a new code.
- **The tables** are `slideshows` (the name and its folded key, unique; the layout's
  tree as text; `repeat` and `transition`; the soundtrack's collection; who saved
  and last changed it and when) and `slideshow_views`, a row for each view, deleted
  with its slideshow: its `id` and place in the order, the source as
  a kind, which stays when what it named goes, with a tag's ID, a collection's ID, a place, and a query with its scope,
  the order, the interval, the item sound, the longest, the fit, and an overlay's
  `over` and opacity. A tag's and a collection's ID are foreign keys
  that go null when their row is deleted (`ON DELETE SET NULL`), the source's, a
  search's scope's and the soundtrack's alike; a source whose key went null answers
  `source: null` and its kind as `source_gone`. A collection is deleted with its subtree row by row
  ([Collections](#collections)), so every slideshow naming one of them loses it.
- **A stored query and a stored sort follow what they name**, by the code and the
  rules that keep a smart collection's ([Collections](#collections),
  `search::names`): a rename, a move and a changed key rewrite the text in the same
  write; what was deleted stays, a mistake.
- **A merged tag is followed.** `POST /api/tags/merge` gives each slideshow that
  names a merged tag, as its source or as a search's scope, the tag merged into, in
  the merge's write (owner, 2026-12-29).
- **A deleted field.** A slideshow sorted by a custom field that is deleted gets
  `order: "source"` in that write, for each view so sorted.
- **`order: "source"`** is read by the client as the source's default: it asks the
  source's range with no `sort`.
- **The notice.** `slideshows_changed`, with `device`, when a slideshow is saved,
  changed, renamed or deleted, and when a write elsewhere changed one
  (a tag or a collection it names deleted or merged, a query or a sort rewritten,
  a field it is sorted by deleted). A rename or a move of what it names sends the
  tag's or the collection's own notice alone: `source_name` is read again at those. It goes to
  every stream. A client reads the list again.
- **The capability** `manage_slideshows` is in the bundles of editors and admins
  ([auth.md](auth.md#users-and-roles)) and in `GET /api/me`'s capabilities.
- **Saving a selection** is three requests of the client's: `POST /api/collections`,
  the filing of [Arranging, and filing many](#arranging-and-filing-many), then
  `POST /api/slideshows`. They are not one write: a failure after the first leaves
  the collection. The client checks the name and the count against its list before
  the first.
- **`views` and `layout` are given whole**, and together: `POST` needs both, and
  `PATCH` takes both or neither. A tree that does not hold every tile once, a leaf
  or an `over` naming no view of the body, two views with one `id`, `over` without
  `opacity` or the reverse, an opacity or a ratio out of range, no tile, and more
  views than the limit are `invalid_request`. Each view's source is checked,
  followed, rewritten and lost as this section says of a source. **A view whose
  `id` and `source` are as stored is not checked again**, so a slideshow with a view
  that is gone or broken can still be changed; a new view needs a source that is
  there. Until layouts are built a body with more than one view is
  `invalid_request`.
- **Export and import** do not carry slideshows until `export` is given them (issue
  #427).

### Library settings

Designed by `design-gnome-library-settings` on 2026-12-30 for
[interaction.md](interaction.md#library-settings), and **not built**: the slices that
build it write the exact schemas here. The operations on users, devices, codes and
sharing that it also uses are built, in [auth.md](auth.md#the-api).

| Operation | Requires | Answers |
|---|---|---|
| `PATCH /api/library` (`change_library`) | `administer` | Body `{"name": "…"}`: renames the library; 200 with `{"name": …}`. The name is trimmed and held to the rules of a user's name ([auth.md](auth.md#users-and-roles)): `invalid_request` otherwise. It is kept in the `library` row and read from there from then on, in place of the host's name, by `server-info`, a code's `library_name` and `use`'s answer |
| `GET /api/invites` | `administer` | Every invite that is waiting: unused, not past its time, and made by someone who may still administer. Whole, not a range: `[{"id", "name", "role", "expires_at", "made_by"}, …]`, soonest to run out first, `made_by` the maker's name. No code and no link: the library keeps only the hash |
| `DELETE /api/invites/{id}` | `administer` | Withdraws a waiting invite, whoever made it; 204. A used one is `code_used`; one that is gone, run out, or an add-a-device code, `not_found` |
| `GET /api/problems` | `administer` | A range, by `offset` and `limit` (1 to 500, default 100), of the jobs that failed for good, by `failed_at` from the latest, then by ID from the highest: `total`, `offset`, `until` (the end of the range, as a grid's) and `problems`, each a `Problem`; and `as_of`, the library's clock at the read |
| `POST /api/problems/{id}/retry` (`retry_problem`) | `administer` | Queues the job again, due now, with its attempts counted from none, and wakes the runner; 204. `not_retryable`, a new code (409), where `can_retry` is false; `not_found` for one that is no failed job any more |
| `DELETE /api/problems/{id}` | `administer` | Dismisses one: deletes the row while it is `failed`; 204, also for one already gone and for one that was tried again and is queued or running, which it leaves alone |
| `POST /api/problems/dismiss` (`dismiss_problems`) | `administer` | Body `{"until": ms}`, an `as_of` the caller read: deletes every failed row whose `failed_at` is at most `until`, so one that failed since stays, whatever its ID; 200 with `{"count"}` |

- **A `Problem`** is `id`, the job's; `kind`, the job's kind as the library spells it,
  which a client that does not know it shows as it is; `failed_at`; `error`, the job's
  last error, English for a developer, shown as it is and never matched on;
  `item`, where the job's payload names one: `{"state": "seen", "id", "title",
  "file_name"}` for an item the caller sees, the Trash's included for someone who may
  triage, `{"state": "hidden"}` for one they do not, `{"state": "gone"}` for one that
  is no item any more; and `can_retry`.
- **`can_retry`** is the kind's own to say (`Job::can_retry`, given the payload and a
  read of the database): `probe` and `thumbnails` when their item still exists;
  `purge` always; `reconcile` unless one is queued or running already, since there is
  never a second ([Jobs](#jobs)); `convert` never, since it does nothing for an item
  that is no longer processing, until a slice gives a ready item a conversion; a
  kind this build does not know, never.
- **Most failures leave nothing to try again.** A `probe` or a `convert` that fails
  for good on a processing item refuses and deletes it
  ([From a file to a ready item](#from-a-file-to-a-ready-item)): its problem's item
  is `gone` and it is only dismissed. What is tried again today is a `thumbnails`
  whose item is ready without one, a `probe` of a ready item, a `purge` and a
  `reconcile`.
- **Retrying is the job's own second life**, not a new job: the same row, `queued`,
  so a job that names its batches by its ID (`purge`) goes on from where it stopped.
  The runner is woken by inserts alone ([Jobs](#jobs)), so the retry wakes it itself.
- **A `thumbnails` that succeeds on a ready item** publishes `items_changed` naming
  the item, with `device: null`, so a client that had found it without a thumbnail
  asks again ([Media](#media)).
- **Forgotten after 30 days.** Failed rows whose `failed_at` is at least 30 days past
  (`jobs::FORGET_FAILED_AFTER_MS`) are deleted when the library opens and on the
  hourly sweep that prunes codes ([auth.md](auth.md#pairing)).
- **`GET /api/me` gains `problem_count`** for someone who may administer, left out for
  anyone else: the number of failed rows, for [the sign](interaction.md#library-settings).
- **Announced.** `problems_changed`, with the new `count`, goes to the streams of those
  who may administer when a job fails for good, is retried, dismissed or forgotten.
  `people_changed`, with `device`, goes to the same streams when a user is made,
  changed or removed, a device of anyone's is added, renamed or removed, and an invite
  is made, used or withdrawn; an invite that runs out is not announced, and a client
  drops it at its `expires_at`. `devices_changed`, with `device`, goes to a user's
  own streams when a device of theirs is added, renamed or removed; `me_changed`
  stays as built, since every grid follows it. `library_changed`, with `device`, goes to
  every stream when the library is renamed, and a client reads `server-info` again.
  Each stream is asked who holds it before any of these is sent, as for `code_used`.
- **An invite used** is still told to its maker alone by `code_used`; the other
  admins learn it from `people_changed`.
- **Sharing from another device is not refused by the library**: `PUT /api/sharing`
  stays as built. That only the computer that holds the library offers the switch is
  the apps' rule.

### Search

Built by `search-execution`. `GET /api/search` (`view`) runs a query
([search-and-viewing.md](search-and-viewing.md#query-language)) within a scope and answers
a `GridRange` of its matches, or with `only=ids` their [`GridIds`](#many-items-at-once):

| Query | |
|---|---|
| `q` | The query, at most 4096 bytes (more is `invalid_request`); empty, the default, matches every item in the scope |
| `scope` | `all` (the default), `inbox`, `tag:{id}` (the items carrying the tag or any tag beneath it) or `collection:{id}` (the items in the regular collection or any collection beneath it). Anything else is `invalid_request`; a tag or collection that is not there is `not_found`, a smart collection `invalid_request` |
| `utc_offset` | The client's offset from UTC in minutes, −1080 to 1080, default 0: dates in the query are read in that time zone |
| `sort` | Any field sort or random, as in [Grids](#grids); `added:desc` when left out. `collection` and `trashed` are `invalid_request` |
| `offset`, `limit`, `until`, `only` | As in [Grids](#grids) |

- **What it holds.** The untrashed, [ready](#items) items in the scope that match, through the sensitive
  filter, which applies to the range, the total and the snapshot alike, `is:sensitive`
  included. The snapshot is the newest added date among the matches at the first read,
  whatever the sort; an order is total as in [Grids](#grids).
- **Mistakes.** A query with mistakes answers 400 `invalid_query`, whose `ApiError`
  carries `mistakes`: each a `QueryMistake` with a byte span of `q` (`start`, `end`), a
  `MistakeReason` and `unfinished`, in order of position, a syntax error before a mistake
  against the library at the same position. The seven syntax reasons and their spans and
  `unfinished` are the parser's
  ([search-and-viewing.md](search-and-viewing.md#errors)). The others are never
  unfinished and span the whole field term, key to value, or the tag's word:
  `unknown_key`, `no_such_tag`, `no_such_collection`, `smart_collection` (an `in:` naming
  one), `no_such_user`, `no_such_choice`, `not_a_value` (the value does not read for the
  key's type, its words included: `kind:`, `is:`, `yes`/`no`; and a `text:` word holding
  a control character, NUL included, which FTS5 would read only up to the NUL, or with
  no letter or digit in it, such as `text:---` or `text:*`; `text:c++` searches the
  prefix `c`),
  `operator_not_allowed` (a
  comparison or a range on a key with no order, or a comparison with a range or list),
  `list_not_allowed` (`text:`) and `empty_not_allowed` (`text:""`, `is:""`, `in:""`, and
  an empty value for a key every item has a value for: `added`, `changed`, `pages`,
  `kind`; it would never be true). An
  empty value with a comparison (`rating:>""`) is `not_a_value`. A key is compared as a
  field's key is (`names::fold`), the built-in keys and keywords first.
- **How each key reads** its value is under
  [Values](search-and-viewing.md#values). In the code: text keys and custom text and URL
  fields contain the value as `names::fold_value` folds both: `names::fold` without the
  trim, so `title:" cat"` finds "the cat" and not "bobcat" (`hoard_fold_value` in SQL;
  owner's choice, 2026-12-11, issue #87); `kind`, `type`, `width`,
  `height`, `duration` and `size` are those of the default version of the item's first
  page (its blob's size); `pages` counts the pages, [pending](#pages) ones left out;
  `added_by` and `changed_by` name a user (`users.name`, ignoring ASCII case); a choice is
  named as the API names it (`names::fold`); yes/no reads `yes` and `no`, ignoring ASCII
  case; `in:` resolves its path level by level from the top by folded name; a list is any
  of its values, and may hold ranges of an ordered key.
- **The module.** `search::check` parses and validates (`search::validate`), answering a
  `Checked` tree whose tags, collections, users, fields and choices are named by ID, or
  the mistakes; `search::compile` turns it into a condition over `items` with every value
  from the query bound as a parameter, never written into the SQL text. Every condition
  is 0 or 1, never NULL (`coalesce`, `IS NULL`, `EXISTS`, `IN` over columns that are NOT NULL), so a negation includes the
  items with no value: `-rating:>3` finds unrated items. A tag term and an `in:` are
  resolved during validation to the IDs of the tag's or collection's subtree
  (`tags::subtree`, `collections::subtree`), bound once per tag or collection as a JSON
  array, and compile to `items.id IN (SELECT item_id FROM item_tags | collection_items WHERE
  tag_id | collection_id IN (SELECT value FROM json_each(?)))`, so that SQLite reads the
  pairs by their key and looks the items up, rather than testing each item for a pair. They are never a recursive query each:
  SQLite counts every recursive query as a level of subquery nesting, against the limit
  of expression depth (1000), and about 250 of them in one statement exceed it, which a
  balanced tree does not help. A tag or collection scope, one per statement, compiles to
  `tags::carries_sql` or `collections::holds_sql`, which have the same form around a
  recursive query of the subtree, a custom field to an `EXISTS` on its
  row of `item_fields` (`NOT EXISTS` for `key:""`). Terms side by side and alternatives
  are joined as a balanced tree, which keeps the expression's own depth to the
  logarithm of the number of terms (SQLite limits it to 1000); a test runs the worst
  queries the 4096 bytes hold, of tags, `in:` and `(a or -a)` groups, through a search
  and through making a smart collection. An empty quoted tag is dropped
  ([decision 0025](../decisions/0025-an-empty-quoted-tag-is-dropped.md)). The statements
  are prepared each time, not cached, as their text varies with the query; a key over
  text, such as `title:`, reads every item's value, with no index. The times are under
  [Measured](#measured-at-10k-and-100k-items).
- **Full text.** `text:` searches the table `item_text` (migration `0011-search`, made
  again by `0014-item-text-key` and `0020-item-album`), an FTS5
  table (`unicode61`, `remove_diacritics 2`, so case and accents are ignored) of each
  item's title, description, artist, album, and custom text values joined by spaces, whose rowid
  is the item's `text_key`. Triggers keep it right: after an insert into, an update of the
  title, description, artist or album of, and a delete from `items`, and after any insert,
  update or delete on `item_fields`, which rebuilds that item's custom text. Each word
  given is an FTS5 phrase with a prefix (`"pand"*`, a `"` inside doubled), side by side so
  that all must match; FTS5 splits a word at punctuation as it splits the text, and a
  word with no letter or digit matches nothing alone and is passed over beside others.
  It is keyed on `items.text_key`, an integer column of the item's own that a `VACUUM`
  keeps, not on the item's rowid, which `VACUUM` may renumber (owner's choice,
  2026-12-11, issue #86; migration `0014-item-text-key`). The column is unique; a new
  item's key is the greatest plus one, set by the insert trigger. SQLite cannot add a
  `NOT NULL` column to a table without a default, so a trigger refuses to set it null.
  `text:` joins on it (`items.text_key IN (SELECT rowid FROM item_text ...)`).
- **Folding.** Every connection has the SQL functions `hoard_fold(text)`, which is
  `names::fold`, and `hoard_fold_value(text)`, which is `names::fold_value` (both null
  for null), registered by `db::add_functions` with rusqlite's `functions` feature. A
  text key's condition is `instr(hoard_fold_value(column), ?) > 0`, the needle folded in
  Rust by `names::fold_value`.
- **A smart collection's** items and count come from the same code with the scope `all`
  ([Collections](#collections)): `search::search` and `search::count`.

#### The Trash's search, and what M3's search asks

Designed by `design-gnome-search-building` on 2026-12-28 for
[interaction.md](interaction.md#search), and **not built**: the slice that builds it
writes the exact schemas here and measures it. Everything above this heading under
Search is built.

- **The Trash is a scope.** `GET /api/search?scope=trash` needs `triage` and answers
  the trashed, ready items the query matches, through the sensitive filter, in any
  field sort, random, or `trashed:asc` and `trashed:desc`, by default `trashed:desc`.
  No other scope answers a trashed item, as today. `forbidden` without `triage`. Its
  snapshot is the Trash's ([Grids](#grids)): the most recent trashing among its
  results at the first read.
- **A selection** names it as any search: `{"search": {"q": …, "scope": "trash",
  "utc_offset": …}}` ([Many items at once](#many-items-at-once)), for Restore over
  the results, and for Delete Permanently as below.
- **A smart collection is never of the Trash**: `POST /api/collections` and `PATCH
  /api/collections/{id}` take a query and no scope, as built.
- **Deleting for good over a search.** `POST /api/trash/delete`
  ([Trash](#trash)) takes `all` with `in` the Trash, as built, and with `in` a
  search whose scope is `trash`; any other `in` stays `invalid_request`.
- **A saved sort is never random by the apps' doing**
  ([decision 0160](../decisions/0160-a-random-order-is-not-saved.md)); the library
  still takes `random:<seed>` as built.
- **Users' names.** `GET /api/users/names` (`view`): the names of the users who have
  added or changed an item the caller sees, by name, for a query's suggestions:
  nothing an item's details do not already show. [auth.md](auth.md) lists it with
  the operations when it is built.
- **Budget.** A search of a Trash of 100,000 items in a library of 1,000,000 answers
  within what a search of the library does; the slice writes the figure here.

### Trash

Built by `trash-purge` and `delete-one-item`, in `api::trash` ([decision
0049](../decisions/0049-the-trash-is-emptied-by-a-job-behind-a-gate.md)). The Trash's grid
is under [Grids](#grids); like every grid it leaves out a [processing](#items) item.
A processing item reaches the Trash only by `PATCH /api/items/{id}`; the `purge` job
deletes it with the others, after the ready ones, names it in its notices (issue #198)
and leaves it out of its progress.

`POST /api/trash/delete` (`empty_trash`; operation `delete_items`; built by
`delete-items`) deletes a [selection](#many-items-at-once) for good. Its body is
`hoard_api::ItemsDeletion`, `of`, a selection, with no other field; `all` is taken only
with `in` the Trash (`{"place": "trash"}`), and anything else is `invalid_request`, as are
the refusals of a selection by `PATCH /api/items`, and nothing is enqueued. The route
takes a selection's larger body. In one write it enqueues a named [`purge`](#jobs) job,
with the time read inside the write as `until` and the asking device, resolves the
selection (`selection::resolve`) and names for the job, in `purge_items`, the items of it
that are in the Trash and that the caller sees. It answers 202 `{"job": <id>}`, as
`POST /api/trash/empty` does, whose answer says nothing of an item that was passed over. A
selection that names none of them still enqueues a job, which ends at once. The job
deletes them as it empties the Trash: in batches, each announced, an item restored before
its batch kept, one restored and trashed again after the request kept too (with an
emptying's exception: one trashed again later in the request's own millisecond, or under a
wall clock stepped back, is deleted), and its progress counting only what every user may
know of. `all` names [ready](#items) items only, as the Trash's grid holds, so a
processing item in the Trash stays, unlike in an emptying; `items` reaches one. Unlike an
emptying it deletes nothing the caller does not see: "everything in the Trash" less some
is the caller's Trash. Its progress therefore has no figures when every item it deletes is
sensitive, and counts only the others when some are. The job is of the kind `purge`, so a
client that follows an emptying follows this the same way, and cannot tell the two apart.

`POST /api/trash/empty` (`empty_trash`, which only an admin has; operation
`empty_trash`) takes no body and, in one write, enqueues a [`purge`](#jobs) job for the
items trashed up to that moment (the request's millisecond: an item trashed later in
that same millisecond, or under a wall clock stepped back, is purged too), with the
asking device, and answers 202 `{"job": <id>}`, `hoard_api::TrashEmptying`. The job's
progress comes as `job` events and each batch it deletes as `items_changed`
([Events](#events)).

`DELETE /api/items/{id}` (`empty_trash`; operation `delete_item`; [decision
0082](../decisions/0082-one-trashed-item-can-be-deleted-for-good.md)) deletes for good
one item that is in the Trash, and answers 204 once it is gone. It is no job: under the
store's `Removal`, one write (`purge::one`) deletes the item as a [`purge`](#jobs) batch
of one, through the code the job's batches use, `purge::delete_for_good` (its pages,
versions, attachments, tags, collection memberships and field values, then each `blobs`
row it referred to that no version, attachment or [upload](#uploads) refers to); those
blobs' files and thumbnails are removed, the guard dropped, and `items_changed` published
with the item, places `trash` and the asking device, `hidden` for a sensitive item. This
runs in a task of its own counted in `AppState::in_flight`, as a commit does, so a
request dropped meanwhile still finishes and a stopping server waits for it within
`DRAIN_DEADLINE`. A processing item in the Trash is deleted and named in the notice, as
`purge` names one. An item that is not in the Trash is `not_trashed`, and nothing is
deleted: deleting for good is always a second step after the Trash. The write decides, so
an item restored while the request waits for the `Removal` is kept. An ID that is no item
(one [refused](#from-a-file-to-a-ready-item) or purged included), or a sensitive item for
a caller who does not see them, is `not_found`. A file that cannot be removed is logged
and left for [`reconcile`](#jobs); the item is gone all the same. The Trash has Restore
and Delete on an item and Empty for all of it ([interaction.md](interaction.md)).

### Errors

Every response whose status is not a success has a JSON body of one shape,
`hoard_api::ApiError` (owner's choice, 2026-12-08, over RFC 9457 problem details, whose
`type`, `title` and `status` would repeat what the code and the status line say):

```json
{"code": "not_found", "message": "nothing is at /api/nope"}
```

- `code` is a `hoard_api::ErrorCode`, written in snake case. A code is never renamed or
  reused. A new one may be added without raising the API version, so a client reads a
  code it does not know as `ErrorCode::Unknown` and falls back on the status. Servers
  never send `unknown`, and the OpenAPI document leaves it out.
- `message` is English for developers and logs. It is not stable and never shown to
  users: clients choose what to show from the code, through the
  [strings catalog](strings.md).
- `invalid_query` also carries `mistakes`; `name_taken` from a move of [several
  collections](#several-collections-at-once) carries `collection`, the ID of one the
  request moved to where the name is taken; `name_taken` for a tag's name or alias
  carries `taken_by` and `refused`, and `tags_in_use` carries `in_use`
  ([Managing tags](#managing-tags)). Each is left out otherwise.
- Each code has exactly one status, set in one place (`ApiFailure::status` in
  `hoard-server`). The codes so far:

| Code | Status | When |
|---|---|---|
| `not_found` | 404 | No route matches the path, or what it names is not there or is not the caller's to see |
| `method_not_allowed` | 405 | The path exists but not with this method; the `Allow` header lists the methods it takes |
| `internal` | 500 | The server failed in a way the request could not have caused. A database error becomes this through `From<db::Error> for ApiFailure`, which logs the cause and keeps it out of the message. An operation that declares no requirement answers this to everyone ([auth.md](auth.md#the-boundary)) |
| `unauthenticated` | 401 | A request that did not come over the local socket carries no device token, one that does not read as a token, or one no device holds. The response has `WWW-Authenticate: Bearer` |
| `forbidden` | 403 | The principal's role lacks the capability the operation, or what it asks of it, requires |
| `invalid_request` | 400 | The body, the path's parameters or the query string do not parse (`api::extract::Body`, `Params` and `Query` turn axum's rejections into this, a body that is not JSON, has no JSON content type or is too large included), or a value is not valid, such as an empty name. A change's body refuses a field it does not know, so that an older server never ignores a change a newer client asked for |
| `name_taken` | 409 | Another user has the name, ignoring ASCII case, or another tag has the name or alias, or another collection in the same parent has the name, or another field has the key or name, or a field has another choice of the name, by Unicode case folding (uppercase, then lowercase) |
| `invalid_query` | 400 | The query of a search or of a smart collection has mistakes, which the error's `mistakes` list in order of position, each with its byte span, reason and whether it is unfinished ([Search](#search)) |
| `in_use` | 409 | A field's type cannot change, or a choice cannot be removed, while items have values for the field or use the choice |
| `tags_in_use` | 409 | Tags asked to be deleted only if unused are carried by items or hold tags not named ([Managing tags](#managing-tags)) |
| `busy`, `not_empty` (designed, not built: [Export and import from the app](#export-and-import-from-the-app)) | 409 | An export or an import is running; the library is not empty enough to take an import |
| `no_space` (designed) | 507 | The work would not fit on the disk; the error carries `needed` and `free`, in bytes |
| `not_an_export`, `incomplete`, `update_server` (designed) | 422 | The folder is no export, is one that was not finished, or was made by a newer Hoard |
| `importing` (designed) | 503 | The library is taking an import and answers nothing else |
| `permanent` | 409 | The change would remove or demote the library's owner, or revoke the local device |
| `stopping` | 503 | The network listener was asked to open while the server is stopping. Logged at info level, not as a failure (owner's choice, 2026-12-13, with `server-connections`) |
| `port_in_use` | 409 | The network listener cannot open because another program has its port. Any other refusal to open it but the server stopping (`stopping`) is `internal`, and logged with the port |
| `not_sharing` | 409 | A pairing code was asked for while the network listener is closed, or open but with no address to report (no network route), so its link would have no address; the message says which |
| `code_used` | 410 | The pairing code was used already; a used code cannot be withdrawn either |
| `code_expired` | 410 | The pairing code is past its time |
| `offset_mismatch` | 409 | A PATCH's `Upload-Offset` is not where the upload is; the message says where it is |
| `upload_expired` | 410 | The upload is past its time and is being deleted |
| `not_media` | 410 | `GET /api/items/{id}` of an item, or `GET /api/items/{id}/pages/{page}` of a page, refused in the last 30 days because its file is not media Hoard takes ([Refusing](#from-a-file-to-a-ready-item)) |
| `not_convertible` | 410 | `GET /api/items/{id}` of an item, or `GET /api/items/{id}/pages/{page}` of a page, refused in the last 30 days because the library could not read or convert its file |
| `not_trashed` | 409 | `DELETE /api/items/{id}` of an item that is not in the Trash ([Trash](#trash)) |
| `result_changed` | 409 | A selection names everything in a smart collection by a query that is not the collection's any more; nothing is changed ([Many items at once](#many-items-at-once)) |
| `too_many_pages` | 409 | A commit names more than `hoard_api::ITEM_PAGES` uploads, the most pages an item holds, or pages added would take their item past it, its pending pages counted; nothing is consumed ([Pages](#pages)) |
| `upload_incomplete` | 409 | A commit names an upload whose offset is short of its length |
| `upload_too_large` | 413 | The upload's length exceeds the maximum (`i64::MAX`) or the free space on the library's disk |
| `unsupported_media_type` | 415 | A PATCH's `Content-Type` is not `application/offset+octet-stream` |
| `unsupported_version` | 412 | A request to the upload routes does not carry `Tus-Resumable: 1.0.0`; the response has `Tus-Version` |
| `range_not_satisfiable` | 416 | A file's `Range` starts at or past its end, is a suffix of 0, or asks a range of an empty file that is not a suffix, for `GET`; the response has `Content-Range: bytes */size` ([Media](#media)). `ApiFailure::with_header` attaches it |

Requests no route takes get this shape too. What does not, yet:

- A request that is not valid HTTP: hyper answers 400 with an empty body before any
  route sees it.
- A request head not sent in full within 30 seconds: the connection closes with no
  response ([Listening](#listening)).
- A handler that panics: the connection closes with no response. The first handler
  that can panic inside the server adds a layer that turns a panic into `internal`
  (tower-http's, when a slice adds tower-http).

### OpenAPI document

The document is `crates/hoard-api/openapi.json`, printed by `hoard-server openapi` and
written by `cargo xtask openapi`; the check's `openapi` step fails when the file differs
from what the code generates ([tooling.md](tooling.md#the-check-command)). It is built
from the same route list the server serves, so a route cannot be served without being
documented. It is not served over HTTP.

### Authorization

Each request is authenticated once at the boundary into a principal (user, device,
role). Every operation declares the capability it requires in one uniform place, its
`#[utoipa::path]` annotation, as its OpenAPI security requirement, which the document
shows. Media bytes, thumbnails and metadata all pass through the same check, including
the sensitive filter. Details in [auth.md](auth.md#the-boundary).

### Media

Built by `media-serving`. Files and derivatives are served with range requests. A
conversion and an original are each a version's blob and are served as any other.
Clients' image and video libraries fetch them directly with the device token; these
bytes do not pass through the core, which only builds the requests
(`ApiClient::file_request`, `thumbnail_request`; [core.md](core.md)).

- A file is addressed by its item and its blob: `GET /api/items/{id}/files/{blob}`
  (`item_file`) for a blob that backs a version of one of the item's pages or one of its
  attachments, and `GET /api/items/{id}/files/{blob}/thumbnails/{size}`
  (`item_thumbnail`) for a thumbnail made from it, `size` 256 or 512 (another is
  `invalid_request`). Both are checked as `GET /api/items/{id}` is: `view`, the sensitive
  filter, and a trashed item only for `triage`. An item that does not exist, one the
  caller may not have, and a blob the item does not refer to (one another item refers
  to included) are all 404 `not_found`; a blob ID that does not parse is
  `invalid_request`. The bytes at an address never change, so clients may cache them for
  good (owner's choice, 2026-12-09, over addressing by the item alone, whose bytes change
  when a page's default version does, and by the blob alone, which needs a check across
  every item that refers to it;
  [decision 0048](../decisions/0048-media-is-addressed-by-item-and-blob.md)). `items::file` does the lookup in one query.
- A file answers its bytes with `Content-Type` the media type of the first version that
  names the blob, else of the first attachment that does, or `application/octet-stream`;
  a thumbnail answers `image/avif`. Both carry `Content-Length`, `Accept-Ranges: bytes`,
  `ETag: "<blob>"` (`"<blob>-<size>"` for a thumbnail), `Cache-Control: private,
  max-age=31536000, immutable`, `X-Content-Type-Options: nosniff` and
  `Content-Security-Policy: sandbox`, so that a browser that opens a file does not run
  it. `HEAD` answers a `GET` without `Range`'s status and headers with no body: axum answers it from the
  `get` route, and the boundary applies the `GET` operation's requirement.
- **Ranges** (`api::media::byte_range`, RFC 9110). One range answers 206 with exactly
  those bytes and `Content-Range: bytes a-b/size`: `bytes=a-b`, `bytes=a-` and
  `bytes=-n`, with whitespace tolerated around the unit, `=`, `-` and the numbers. An
  end past the last byte is clamped to it, and a suffix longer than the file is the whole
  file as 206. A start at or past the end, a suffix of 0, and any range of an empty file
  that is not a suffix are 416 `range_not_satisfiable` with `Content-Range: bytes */size`. A `Range` that
  does not parse (an end before the start, a number that overflows `u64`), names another
  unit or holds several ranges is ignored and answered 200 with the whole file. A suffix of
  more than 0 on an empty file is 200 with an empty body: RFC 9110 counts it satisfiable
  and a 206 cannot express it. `HEAD` ignores `Range`, which RFC 9110 defines for `GET`
  only, so it is never 206 or 416 (owner, 2026-12-09, after review). Several
  ranges are not served as `multipart/byteranges`, which RFC 9110 allows.
- The body streams the file in chunks of 64 KiB (`futures_util::stream::unfold` into
  `Body::from_stream`), never holding the file in memory. When the store cannot read a
  blob the item referred to, the request takes the store's `Pin` and checks the
  reference again: under a pin no removal runs, so a [purge](#jobs) or the
  [delete of one item](#trash) that deleted the item in between has finished both its
  write and its removals. A reference that is gone is
  `not_found` (issue #120); a blob still referred to that the store cannot read is
  `internal`, logged. A thumbnail whose file has gone since the check is `not_found`.
- `If-None-Match`, `If-Range` and `If-Modified-Since` are not read: the URLs are
  content-addressed, so a cached copy is never stale. Nor is a download name sent
  (`Content-Disposition`): the client knows the file name from the item.
- A grid item names the blob its thumbnail is made from, as `file` ([Grids](#grids)).
- A grid holds only [ready](#items) items, whose thumbnails are made or never will be,
  so a thumbnail that answers 404 `not_found` (an audio file without cover art, a file
  no thumbnail could be made from) has none, and a client does not ask for it again
  until an `items_changed` names the item (designed, not built: a `thumbnails` job
  [tried again](#library-settings)); the
  grid does not say whether one exists ([decision
  0057](../decisions/0057-an-item-appears-once-its-thumbnails-are-made.md)). A processing
  item's thumbnail, asked for by its address, is 404 until it is made.

### Events

Each client holds one server-sent event stream, `GET /api/events` (`view`). It carries job
progress and "this changed" notices; the client refetches what it is showing. A notice is
enough to tell whether a given grid may have changed, to update one item in place, and to
tell a change the receiving device made from another's
([interaction.md](interaction.md#a-library-that-changes)). The stream resumes from the
last event seen after a reconnect. Built by `event-stream`; the core reads it in
`hoard_core::events` ([core.md](core.md#listeners)).

- **Wire format.** The answer is `200` with `content-type: text/event-stream`. Each event
  is an `id:` line and a `data:` line, with no `event:` field; the data is one
  `hoard_api::ServerEvent` as JSON, tagged by `type`:

  | `type` | Carries |
  |---|---|
  | `items_changed` | `items`, the IDs; `many`, left out when false: true, with `items` empty, when a change over a selection, or of a collection's items, or a merge or a deletion of tags, is of more than 500 (`events::MOST_NAMED`; [Many items at once](#many-items-at-once)), and a client then takes every grid of the places named as maybe changed and reads again any item it shows; `places`, the places (`all`, `inbox`, `trash`) they were in before the change or are in after it; `device`, the ID of the device that made it, or null for the server's own work (an item becoming ready names the device of the job that ended last, which is the one that committed it, or the one that added a page when that page's job did; a page joining a ready item names the one that added it) |
  | `item_refused` | `item`, the ID; `reason`, `not_media` or `not_convertible`; `device`, that of the job that ended last, the device that committed the item or added a page to it: a processing item was [refused](#from-a-file-to-a-ready-item) and deleted, and will never be ready |
  | `page_refused` | `item`, `page`, the IDs; `reason`, `not_media` or `not_convertible`; `device`, the device that added the file: one page of an item was [refused by itself](#pages), and the item goes on without it |
  | `converting` | `item`, `page`, the IDs; `done`, the milliseconds converted; `total`, the item's whole length in milliseconds, or a [pending page](#pages)'s own: a processing item's or a pending page's video or sound is being [converted](#from-a-file-to-a-ready-item), published at most once a second while it converts, live only (below) |
  | `version_refused` (designed, not built) | The same as `page_refused` for a version added to a page, with `version` and the reason `wrong_kind` beside ([Attachments and versions](#attachments-and-versions)) |
  | `job` | `job`, its ID; `kind`; `happened`, tagged by `state`: `started` (`attempt`), `progress` (`done`, `total`), `succeeded`, `retrying` (`at`, `error`), `failed` (`error`), `requeued` ([jobs](#jobs)) |
  | `code_used` | `code`, the ID of a pairing code; `used_by`, the new device's name: a device used the code ([auth.md](auth.md#pairing)) |
  | `tags_changed` | `device`: the tag tree changed (a tag made, renamed, moved, aliased, merged or deleted, several at once too; the items that carried a merged or deleted tag are told of by [`items_changed`](#managing-tags) after it); a client reads again what it shows of tags |
  | `collections_changed` | `device`: collections themselves changed (made, renamed, moved, reordered, a smart one's query or sort changed, a query rewritten after a rename among them, or deleted with their subtrees) |
  | `slideshows_changed` (designed, not built: [Slideshows](#slideshows)) | `device`: a saved slideshow was saved, changed, renamed or deleted, or lost or had rewritten what it names |
  | `problems_changed`, `people_changed`, `devices_changed`, `library_changed` (designed, not built: [Library settings](#library-settings)) | `count`, the library's failed jobs, to the streams of those who may administer; `device`: users, devices or invites changed, to the same streams; `device`: a device of the receiving user was added, renamed or removed; `device`: the library was renamed, to every stream |
  | `fetches_changed` (designed, not built: [Fetching from an address](#fetching-from-an-address)) | `fetch`: the ID of a fetch of the receiving user's that started, ended or changed state; progress is live only |
  | `export_changed`, `import_changed` (designed, not built: [Export and import from the app](#export-and-import-from-the-app)) | The state, as `GET /api/export` and `GET /api/import` give it; progress is live only |
  | `fields_changed` | `device`: field definitions changed (designed, not built: also moved in the order, choices reordered, a built-in field hidden or shown) (defined, renamed, given another key, type or choices, or deleted with every item's value) |
  | `me_changed` | `device`: the receiving user's own account changed: their role, name or sensitive access, or one of their devices' `shows_sensitive`; the client reads `GET /api/me` again |
  | `sharing_changed` | `device`: the network listener was opened or closed (`PUT /api/sharing`); a client showing it reads `GET /api/sharing` again. It goes to every stream, since it says only that the switch changed (owner's choice, 2026-12-15, with `core-streams`) |
  | `reset` | Nothing: events were missed, so what is shown is fetched again |

  A client reads a `type`, a `state`, a place or a reason it does not know as `unknown`,
  which no server sends, so a server may add them without raising the API version.
- **IDs and resuming** (owner's choice, 2026-12-09). An event's ID is
  `<instance>-<sequence>`: the instance is 16 hex digits chosen at random at each start,
  the sequence counts every event of that start from 1. The server keeps its last 1024
  events (`events::BUFFER`) in memory, all but `converting`, which is sent to the
  streams open when it is published and kept nowhere, so a stream that resumes is not
  sent it again and a long conversion does not turn the ring over (from the review of
  `convert-video-and-sound`, 2026-12-17). An ID is still taken for it, and
  resuming from one misses nothing kept after it. A reconnect sends the last ID it saw as
  `Last-Event-ID` and gets the events after it that it may see, then live ones, none
  missing or doubled. One from another start (a restart included), one older than the
  1024, one ahead of the server or one that does not parse gets `reset` first, then live
  events. A stream with no `Last-Event-ID` opens with an event that has an `id:` line and no
  data, the latest event's ID (`<instance>-0` before any), then live events, so a client
  that drops before any event resumes from it (owner's choice, 2026-12-13, with
  `server-connections`).
- **Falling behind.** A stream more than 1024 events behind (a client that does not read)
  gets `reset` and goes on with the events after it. So does every stream when the hub
  falls behind on the jobs' events ([the hub](#events), below).
- **A reset's ID** is the latest event's when it was sent, so it is also that event's ID,
  which the stream may have carried already: a client does not drop an event for an ID
  it has seen. The events up to it are what the client's refetch covers, so a stream
  resumed from it misses nothing after. The exception is the reset the hub publishes
  when it falls behind on the jobs' events: that one is an event of its own, with the
  next ID of the sequence, kept in the ring and replayed as any other.
- **Order.** A notice is published after its write commits, so two changes committed one
  after the other may be announced in the other order. A client does not take the order
  of notices for the order of commits; what it fetches after a notice is as of then.
- **Who gets what** (owner's choice, 2026-12-09). Every stream gets every event, except
  that a notice about items sensitive both before and after the change goes only to
  streams whose principal sees sensitive items, and so do an `item_refused`, a
  `page_refused` and a `converting` for a sensitive item, as its ready notice would have. A notice about an item marked or
  un-marked sensitive goes to every stream, so a grid that loses or gains it hears of it.
  Job events go to every stream. As designed, a `fetches_changed` goes only to the
  streams of the user who asked, and `export_changed` and `import_changed` only to
  the owner's streams whose principal may administer. A `code_used` goes only to the streams of the user who
  made the code (an admin's included, no one else's): the hub keeps its audience
  (`Published::for_user`) with the event in the ring, so a stream that resumes is
  filtered the same way
  ([decision 0038](../decisions/0038-a-used-code-is-announced-on-the-event-stream.md)). A
  `me_changed` goes only to the streams of the user it is about, the same way; the tag,
  collection and field notices go to every stream (owner's choices, 2026-12-15, with
  `change-notices`: one coarse notice per kind, carrying only the device, over notices
  listing IDs; and one notice for the user's whole account, over the role alone), and
  so does `sharing_changed`. An event for one user (`code_used`, `me_changed`) is sent
  to a stream of that user only after the stream reads who holds it again, as a notice
  for sensitive items is, and a stream whose device is gone ends without it: the revoke
  may have committed before the hub is told.
- **Who holds a stream** is read again at its start and whenever a user or device changes
  (`Events::accounts_changed`, published by the account and user endpoints once their
  write commits), before the next event is sent: a revoked device's stream, or a removed
  user's, ends, and the sensitive switches apply to the next notice
  ([auth.md](auth.md#devices-and-tokens)). A stream that sees sensitive items also reads
  it again before each notice for sensitive items, which it sends only if it still sees
  them and ends if its device is gone: the switch turned off, or the device revoked, may
  have committed before the hub is told.
- **Keep-alive.** A stream with nothing to send for 15 seconds (`events::KEEP_ALIVE`)
  carries an SSE comment line, so the client can tell a quiet stream from a dead one
  ([core.md](core.md#the-contract)).
- **What ends a stream:** its device revoked or its user removed, the database failing
  when the stream reads who holds it, the listener it came through closing, and the
  server stopping. A listener that closes or stops ends the connection of every stream
  it carries at once, rather than wait for it ([Listening](#listening)), so a stream does
  not hold the [drain](#command-line), even one whose client has stopped reading and
  whose connection is full; a stream opened through a listener already stopping ends at
  once, having sent nothing, not even the opening ID. Streams served in process end the
  moment the server is told to stop, and one opened after that ends at once.
- **Publishing a change.** A handler that changes items writes with
  `state.write_and_publish(write, publish)`, which runs the write and then, once it has
  committed, `publish` with what the write returned, both in a task of their own, so a
  request dropped meanwhile (its client gone, or the drain's deadline passed) still has
  its change announced. Its `publish` calls
  `events.items_changed(ItemsChange { items, many, places, device, hidden })`, only when
  something changed. The account and user endpoints publish `accounts_changed` the same
  way, and `POST /api/codes/use` publishes `events.code_used(maker, code, used_by)`.
  `places` is the union of
  `items::State::places` before and after, which says All when not trashed, the Inbox when
  not trashed and in it, the Trash when trashed; `hidden` is whether the items were
  sensitive both before and after. No `items_changed` names a [processing](#items) item
  but those of the `purge` job and of `DELETE /api/items/{id}`: each other publisher
  below leaves one out. `PATCH /api/items/{id}` does so now, and so does
  `POST /api/items` ([Ingest](#ingest)) for an item it found; the `probe` job does so
  with `device: None`, the item's places and its sensitivity as `hidden`, when it
  changed something of a ready item; whichever of an item's `probe` and `thumbnails`
  jobs makes it ready does so with the device its payload names, which committed the item
  or added a page to it ([Jobs](#jobs)), so that device reloads at once and others read
  "may have changed". The `purge` job publishes once per batch with the device that asked
  for the emptying or the deletion and places `trash`, its sensitive items in a notice of
  their own, its processing items named beside the ready ones ([Jobs](#jobs)). `DELETE
  /api/items/{id}` ([Trash](#trash)) publishes one the same way, naming its item, ready or
  processing, once its files are removed. A refused item is announced with
  `events.item_refused(Refusal { item, reason, device, hidden })`, by the `probe` that
  refuses it once its files are removed, or by the runner after the write that ends a
  `probe` failed for good, `hidden` its sensitivity; a page refused by itself is announced
  the same way, with `events.page_refused(PageRefusal { item, page, reason, device, hidden
  })`, by the `probe` or the runner after a `convert`'s ending write;
  the ready sweep's refusals are announced to no one. A video's or a sound's `convert`
  publishes its progress with `events.converting(Conversion { item, page, done, total,
  hidden })`, `hidden` the item's sensitivity. `PATCH /api/items/{id}/tags` does so too, when it
  changes the item's tags, and `PATCH /api/items/{id}/fields` when it changes the item's fields, a built-in field's included. The tag tree's own changes (a tag made, renamed, moved,
  aliased, merged or deleted) publish `tags_changed` with the device, in `POST /api/tags`,
  `PATCH /api/tags/{id}`, `DELETE /api/tags/{id}`, `PATCH /api/tags`,
  `POST /api/tags/merge` and `POST /api/tags/delete` (the last three when they changed
  something), and so does a tag made for a name
  through `PATCH /api/items/{id}/tags` or a commit, whether or not the item is still
  processing; and a client showing a tag's items
  reads every `items_changed` as maybe changing them, since the notice names the item's
  places and not its tags. `PATCH /api/collections/{id}/items` does
  so for the items it files, unfiles or moves ([Collections](#collections)), by the rules
  of `PATCH /api/items` below; a client showing a collection's items reads every
  `items_changed` as maybe changing them too; a
  collection's own changes publish `collections_changed` (`POST`, `PATCH` and `DELETE
  /api/collections/{id}`, `PATCH /api/collections` and `POST /api/collections/delete`
  when they changed something), as does a `PATCH` of a tag or field that rewrote a smart
  collection's query, after its own notice, and a field definition's `fields_changed`, each with the
  device and each only once its write commits (a refused write publishes nothing, a
  `PATCH` that changes nothing may). `PATCH /api/items` publishes at most two, made by
  `items::selection::Changed::notices`: one of the items sensitive both before and after,
  `hidden`, and one of the others, each `many` by its own number of items; its processing
  items are in neither. `DELETE /api/tags/{id}` and `POST /api/tags/delete` publish the
  same notices, after `tags_changed`, for the items they took a tag off, and
  `POST /api/tags/merge` for those that carried a merged tag. Only these three,
  `PATCH /api/items` and `PATCH /api/collections/{id}/items` send `many`.
  `PATCH /api/users/{id}` publishes `me_changed` for
  the changed user, and `PATCH /api/me/device` for the device's user, beside
  `accounts_changed`: `events.me_changed(user, device)` publishes with the user as the
  event's audience, so the ring and a stream that resumes filter it as a `code_used`. The
  hub's `tags_changed`, `collections_changed` and `fields_changed` take the device alone
  and go to every stream. `PUT /api/sharing` publishes `events.sharing_changed(device)`,
  to every stream, with the device that asked, after the listener has opened or closed,
  and only when the switch changed: asking for the state it is in, or a refused open,
  publishes nothing. `Sharing::change` decides that under the listener's lock and
  publishes under it, in a task of its own, so of changes at once each real one is told
  once and in order, and a request dropped meanwhile still has its change told. Notices about other users' accounts or devices come with the
  slice whose screen needs them.
- **The hub**, `hoard_server::events::Events`, numbers each event under the lock that
  appends it to the ring and sends it on a tokio broadcast channel of 1024, so the ring,
  the order streams see and the IDs agree; a stream subscribes and copies the ring's
  events after its last under the same lock. `Server::run` forwards the jobs' events to
  it, subscribed before the jobs start so that it misses none of the first. Job events
  the forwarder falls behind on are dropped and logged, and in their place every stream
  is sent a `reset`, numbered as any event.

### Uploads

Uploads use the tus resumable upload protocol. The server side is implemented in this
codebase against the specification. A finished upload is then committed into the
library together with its instructions: tags, collections, and whether several uploads
form one item.

- The server speaks tus 1.0.0 with the **creation**, **termination** and
  **expiration** extensions; not creation-with-upload, checksum or concatenation
  (owner's choice, 2026-12-09). Several uploads become one item at the commit, not by
  concatenation.
- An unfinished upload is deleted 24 hours after its last bytes arrived (owner's
  choice, 2026-12-09).
- An upload states its length when it is made; deferred length is not offered. There
  is no fixed cap: one longer than the free space on the library's disk at that moment
  is refused with 413 (owner's choice, 2026-12-09; free space read with rustix's
  `statvfs`, on Windows with `GetDiskFreeSpaceExW`).

As built (`tus-uploads`), in `hoard_server::uploads` (the store) and `api::uploads`
(the protocol), in [auth.md](auth.md#the-api)'s rows:

- An upload is a row in `uploads` (a 32-character lowercase hex ID, its user, its
  length, the `Upload-Metadata` header exactly as received, its times, and a nullable
  `blob_id` added by migration `0015-uploads-blob` once a commit has adopted its file) and
  a file of the same name in `uploads/` until adoption. It belongs to the user who made
  it; another user's is `not_found`, as is an ID that is not 32 lowercase hex characters.
  Every operation but `OPTIONS` needs `edit_items`; `OPTIONS /api/uploads` needs no
  credential.
- **The offset is the file's length** (or `length` once `blob_id` is set and the file has
  moved into the blob store), written and synced (`sync_data`) at the end of each PATCH,
  so a crash cannot make the row and the file disagree. It is not a column. Creating a
  new upload fsyncs `uploads/`.
- **A PATCH** is read as a stream and written chunk by chunk on tokio's blocking
  threads, with no size limit on the route. A body that stops part-way, as when the
  connection drops, keeps what arrived. A body past `Upload-Length` keeps what fits and
  is answered 400 `invalid_request`. The request's work runs in a task of its own, so a
  dropped connection cannot cut the write, the sync or the expiry update short.
- **One PATCH at a time per upload.** Claims queue in arrival order per upload. A newer
  PATCH tells every earlier active or waiting PATCH to stop, waits for them to finish in
  order, reads the row and offset afresh and compares it with its `Upload-Offset`: 409
  `offset_mismatch` if they differ, otherwise it appends. An older waiting PATCH can never
  stop a newer one. The stopped PATCH answers 204 with the offset it reached. DELETE takes
  the same claim, stopping earlier PATCHes first; a PATCH stopped by a DELETE answers 404,
  not 204, for an upload that is gone.
- **Expiry.** A new upload expires 24 hours on; each PATCH that brings bytes moves it
  to 24 hours after them. `Upload-Expires` is in the HTTP date format. HEAD and PATCH
  on an expired upload answer 410, unless a PATCH is writing it: an upload with a
  running PATCH is live, and the sweep skips it. The sweep deletes the rows past their time, their
  files, any unreferenced `blobs` row held only by a deleted adopted upload, and any file
  in `uploads/` that no row names (an upload whose row was never written, or whose user
  was removed). It runs as one database write, so an upload being made is never taken for
  one without a row. `Server::open` runs it once and `Server::run` every hour until it
  stops, pruning old [pairing codes](auth.md#pairing) alongside it.
- **Creation** checks that `Upload-Length` fits in `i64` (refusing larger with 413 naming
  the maximum length), then reads the free space with `platform::free_space` on `uploads/`
  (on Unix `f_bavail * f_frsize`) and refuses a larger length with 413 naming the free space. It refuses a missing
  or non-numeric `Upload-Length`, `Upload-Defer-Length`, and an `Upload-Metadata` that
  is not comma-separated `key base64value` pairs with unique, non-empty, visible-ASCII
  keys (a key may have no value, or an empty one after its space) with 400. The response is 201 with `Location:
  /api/uploads/<id>` and `Upload-Expires`.
- **`Tus-Resumable`.** A layer outside the boundary and the fallbacks puts
  `Tus-Resumable: 1.0.0` on every response under `/api/uploads`, errors and the
  boundary's refusals included, except OPTIONS's, which sets its own, and refuses a
  request without it, OPTIONS excepted, with 412 before it reaches the boundary.
- A finished upload's bytes are at `Uploads::path`, for the commit's
  `BlobStore::hash` and `place` ([Ingest](#ingest)).
- The protocol's small parts (header numbers, the metadata check, base64 for that
  check, the date) are in `api::tus`, with no dependency.

## Ingest

- Files arrive by upload from a client.
- **Add by URL**, built in M3: the server fetches a direct file URL itself and records it
  as the item's source ([Fetching from an address](#fetching-from-an-address),
  designed). Page-scraping extractors are out of scope.
- On commit the server hashes the bytes, resolves [duplicates](data-model.md#duplicates),
  creates the item in the Inbox, processing, and enqueues probing and metadata
  extraction, which lead to a conversion when the file's format is outside the set and
  then to derivatives ([Formats](#from-a-file-to-a-ready-item)). The item appears once
  those jobs have ended ([Items](#items)); a file that is not media, or cannot be
  converted, is refused then, and its item removed.

### Fetching from an address

Designed by `design-gnome-moving-in` on 2026-12-30, and **not built**. The library
fetches one file from a web address and adds it as an upload is added. It reads no
page for the files in it.

| Operation | Capability | Does |
|---|---|---|
| `POST /api/fetches` | `edit_items` | Body `{"url", "tags", "collections", "time_zone"}`, the last three as [the commit](#the-commit) takes them. Answers 202 with the fetch |
| `GET /api/fetches` | `edit_items` | The caller's fetches that are not forgotten, oldest first |
| `DELETE /api/fetches/{id}` | `edit_items` | Stops a fetch of the caller's that is `waiting` or `fetching` and removes what it had received; forgets one that has ended; leaves one that is `processing` to end and forgets it then. 204 each time. Another person's is `not_found` |

A fetch is `{"id", "url", "name", "state", "received", "size", "outcome", "item",
"reason", "detail"}`: `state` is `waiting`, `fetching`, `processing`, `done` or
`failed`; `size` is null until the address has said it, and stays null when it never
does; `item` is there from `processing` on and `outcome` once `done`, both the
commit's; `reason` is why it failed. A fetch is its asker's on every device of
theirs: on the library's computer the owner sees the fetches the owner asked for
anywhere.

- **What is refused at once**, before anything is fetched: text that is not an
  address, a scheme other than `http` and `https`, an address with a user name or a
  password in it, and one longer than 2,048 characters, each `invalid_request` with
  `field` `url`; tags and collections as the commit refuses them. Any port is taken.
- **Which addresses are fetched for whom** (owner, 2026-12-30,
  [decision 0211](../decisions/0211-the-library-fetches-private-addresses-only-for-an-admin.md)).
  The host's name is resolved, every address it resolves to is judged, and the
  connection is made to an address that was judged, never by resolving again and
  never through a proxy, whatever the environment names. The server lists its
  interfaces for this. The first row that fits decides:

  | An address that is | Is fetched for |
  |---|---|
  | One the server's own interfaces hold, loopback (`127.0.0.0/8`, `::1`), `0.0.0.0/8`, `::`, link-local (`169.254.0.0/16`, `fe80::/10`), multicast, broadcast, or reserved (`192.0.0.0/24`, `198.18.0.0/15`, `240.0.0.0/4`, `fec0::/10`, the documentation ranges) | Nobody |
  | Private (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`), shared (`100.64.0.0/10`, where a tailnet's addresses are), unique local (`fc00::/7`), or inside a network one of the server's interfaces is on, whatever its range (a home network's global IPv6 prefix) | Someone who may `administer` |
  | Any other | Anyone who may add |

  An IPv6 address that carries an IPv4 one (IPv4-mapped and IPv4-compatible, NAT64
  `64:ff9b::/96` and `64:ff9b:1::/48`, 6to4 `2002::/16`, Teredo `2001::/32`) is
  judged as both, by the stricter. A name that resolves to addresses of more than
  one row is judged by the strictest. The role is read when the fetch is asked for
  and again as it starts: someone who may no longer add, or was removed, has their
  waiting fetches ended as `not_allowed`, and one no longer an admin has theirs
  judged as anyone's.
- **Redirects** are followed, five at most. Each `Location` is refused as an address
  is at once (scheme, user name, length), and judged anew by the same rules. A
  redirect never leads to a stricter row than the address that was asked for (owner,
  2026-12-31): a public address that redirects to a private one ends as `admin_only`
  for anyone, an admin included.
- **What is sent**: a `GET` with `User-Agent: Hoard/<version>` and `Accept: */*`. No
  cookie, no sign-in, nothing of the library or the person.
- **What is taken**: the body of a `200`, whatever its length. An answer whose
  `Content-Type` is `text/html` or `application/xhtml+xml` is a page and is not taken.
  Every other file is judged as an added file is, by its bytes
  ([Formats](#formats)). The file's name is the answer's `Content-Disposition` file
  name, else the last part of the address's path, percent-decoded, else "download".
  From either, only what follows the last `/` or `\` is kept, control characters are
  dropped and it is cut to 255 bytes; a name left empty, `.` or `..` is "download".
  Its media type is the answer's.
- **Where the bytes go**: into an upload of the asker's, with a row as a client's
  upload has, so the sweep of `uploads/` leaves it alone.
- **What ends a fetch** (owner, 2026-12-30: no fixed limit of size, as an upload has
  none): a name that does not resolve; no connection within 30 seconds; a
  certificate that does not hold; nothing received for 60 seconds; less than 1 GiB
  left free on the library's disk, checked before the fetch when the address says
  its size and as the bytes arrive; more than five redirects; the person's `DELETE`;
  the server stopping. What was received is removed, and nothing is fetched again by
  itself.
- **Then it is committed** as one upload of that person's is: the same duplicates, the
  same outcomes, the same jobs, and the fetch is `processing` until the item is ready
  or refused, as an upload's row is in the app. A new item's `source` is the address
  as it was asked for **without its query and fragment** (owner, 2026-12-31): every
  viewer of the item reads the field, and a link's key is in its query. An item that
  already held the bytes keeps its own.
- **Failures** are the fetch's `reason`, with `detail` where there is something to
  say (the host, the status), never the path or the query: `not_allowed` (an address
  fetched for nobody, or an asker who may no longer add), `admin_only`, `no_answer`
  (no name, no connection, no certificate), `status`, `page` (not a file),
  `stalled`, `no_space`, `redirects`, `refused` (the library does not take the file,
  with the reason an upload's has), `stopped` (the server stopped) and `failed`. A
  failed fetch is told to the person who asked and is no
  [problem](#library-settings) of the library's.
- **How it runs**: as a job of kind `fetch`, two at a time. The job never fails and
  is never retried: whatever ends the fetch is written on the fetch and the job
  succeeds, with no address in anything the job reports. A `fetch` job that is run
  again after the server stopped or crashed fetches nothing: it removes what was
  received and ends its fetch as `stopped`.
- **Announced**: `fetches_changed`, with the fetch's ID, to its asker's devices when
  a fetch starts, ends or changes state. While bytes arrive it is sent at most once
  a second and **live only**, outside the ring, as `converting` is
  ([Events](#events)).
- **Forgotten**: a fetch that has ended is forgotten by its `DELETE`, and after 24
  hours.
- **The log** names the host of an address and never its path or query, which may
  hold a key.
- **The client that fetches** is the first thing in the server to speak HTTPS: which
  TLS library, which certificate roots (the Flatpak's included) and a resolver whose
  answer can be pinned are dependencies `fetch-address` puts to the owner
  ([dependencies.md](dependencies.md), issue #31).

### The commit

As built (`ingest-commit`), in `hoard_server::ingest` (the write) and `POST /api/items`
in `api::items` (the request), in [auth.md](auth.md#the-api)'s rows.

`POST /api/items` (`edit_items`) takes `{"uploads": [...], "tags": [...], "collections":
[...], "time_zone": "..."}`: the IDs of finished uploads of the caller's, at least one
and none twice; tags, each an ID (a number) or a name or alias (a string, ignoring
case); regular collections by ID; the IANA name of the client's time zone, which the
probe reads a photo's zoneless date in (a name `jiff` does not know is `invalid_request`,
refused in step 1 before anything is claimed). `tags`, `collections` and `time_zone` may
be left out; an unknown field is `invalid_request`.
One commit makes or finds one item; separate items are separate commits. It answers
`{"outcome", "item", "pages"}`, `pages` the IDs of the pages made, in the order of the
uploads, or the one page that holds the bytes:

| Outcome | Status | When |
|---|---|---|
| `added` | 201 | A new item was made in the Inbox, processing, its pages the uploads in the order given, with the tags and collections (at the end of each) |
| `existing` | 200 | One upload whose bytes already back a page's version of an item the caller sees: no item is made, and the tags and collections are applied to that one |
| `restored` | 200 | The same, and the item was in the Trash: it is out of it |
| `hidden` | 200 | Only an item the caller does not see holds the bytes: `item` is null, `pages` empty and nothing is applied |

Several uploads are always the pages of a new item, never a match. Only a page's
version counts, not an attachment. Of several holders a visible item not in the Trash
comes first, then a trashed one, then the lowest (oldest) ID; a hidden one only when no
other holds the bytes. Every upload named is consumed in every outcome. A new item's
`kind` is a guess until it is probed, from `ingest::kind_of`: the top level of the
upload's `filetype` metadata (`image/`, `video/`, `audio/`, ignoring case), else the
extension of its `filename` from a fixed table, else `image`. Nothing reads the guess: a processing
item is in no list, and the probe sets the kind or refuses the file
([Formats](#formats)). File name and media type are the
`filename` and `filetype` values of the upload's metadata (base64 of UTF-8; one that is
not is ignored).

The steps, in this order:

1. Parse the IDs (one that does not parse is `not_found`); refuse an empty list, more
   than `hoard_api::ITEM_PAGES` of them (`too_many_pages`) or a repeat, and a
   `time_zone` that is not a zone name.
2. **Look before claiming.** Read each upload's row and offset: none, or another user's,
   is `not_found`; past its time `upload_expired`; an offset short of its length
   `upload_incomplete`. Then **check** the tags and collections in one read
   (`ingest::check`): every tag ID exists, a name no tag has needs
   `create_tags_and_collections` (`forbidden`), every collection exists and is regular
   (`invalid_request`). A refusal in steps 1 and 2 takes no claim, so it leaves every
   upload as it was, one being written by a PATCH included.
3. From here the work runs in a tracked task of its own, so that a request dropped
   meanwhile still finishes, and `Server::run` waits for in-flight commits within
   `DRAIN_DEADLINE` before closing the database (owner's choice, 2026-12-14, issue #218).
   **Claim** every upload (`Uploads::claim`), in the order of their IDs, so that two
   commits naming the same uploads cannot each wait for the other, and hold the claims to
   the end. Read the rows and offsets again, now that nothing is writing them, and refuse
   as in step 2.
   Then **hash** the file of every upload whose row carries no `blob_id`, in order
   (`BlobStore::hash`), before the pin, so that a large file holds up no other commit or
   delete.
4. **Pin** the blob store (`BlobStore::pin`), so that no blob is removed until the write
   in step 5 has returned, then for each upload in order: if its row already carries
   `blob_id` from an earlier failed commit, reuse that stored blob (checking its file is
   still in the store); otherwise **place** its hashed file in the blob store
   (`BlobStore::place`) and immediately record `blob_id` on the upload row (`rows::set_blob`)
   while the pin is held (owner's choice, 2026-12-14, issue #96). If hashing or placing
   fails before `blob_id` is recorded (or `set_blob` fails), delete only that upload's row when its
   file is no longer in `uploads/` (`forget`); uploads whose `blob_id` was already
   recorded stay recoverable, and `internal` is answered.
5. **One write** (`ingest::commit`, through `write_and_publish`): look for a match when
   there is one page; `hidden` ends it; a match is restored if trashed and given the tags
   and collections; otherwise `items::create`, the tags and collections, and
   `ingest::enqueue_jobs`. In every outcome the uploads' rows are deleted in the same
   transaction. The match is looked for inside the write, and writes are one at a time,
   so two commits of the same bytes at once make one item: the second finds the first's.
   The pin is dropped when the write has returned, with the claims.
6. If the write fails, the upload rows stay intact with their recorded `blob_id` and the
   write's error is answered, so the client can retry `POST /api/items` without
   re-uploading the bytes (owner's choice, 2026-12-14, issue #96). `reconcile`,
   `purge` and the [delete of one item](#trash) keep blobs named by live
   `uploads.blob_id` rows until those uploads are committed, deleted, or swept as
   expired. The file is stored before the row that names it commits ([above](#what-the-code-around-the-store-must-hold-to)).

`added` makes the item [processing](#items): it is in no list until its `probe` and
`thumbnails` jobs have ended, and `thumbnails`, which the probe's end enqueues,
announces it ([Jobs](#jobs)); a page whose file is refused is removed and announced as
`page_refused`, and an item left none as `item_refused` ([Pages](#pages)). `existing` and `restored` change no item's state, a processing match
included, which stays processing; the answer names it all the same, and an uploader
waits for it to be ready as for its own ([core.md](core.md)), and its page may be refused
by itself before.

`items_changed` is published once per change, with the caller's device: `added`
publishes nothing, as its item is processing; `existing` and `restored` only when
something changed (the item left the Trash, or gained a tag or collection) and the item
is ready, with the item's places before and after; `hidden` publishes nothing.

[Adding pages to an item](#pages) goes through the same steps, by the functions
`api::items` shares between the two (`named`, `in_order`, `tracked`, `place`): it checks
the item in step 2 in place of the tags and collections, looks for no match, and its write
is `ingest::add_pages`.

`ingest::enqueue_jobs(tx, item, time_zone, device)` is called in the write that makes an item,
and only there: an `existing`, `restored` or `hidden` commit enqueues nothing. It
enqueues `Probe { item, time_zone, device }` alone, with the caller's device; the write
that ends the probe enqueues what follows ([Jobs](#jobs)). Every
other way of making an item (the wtag import, a fetch by URL, an import of an export)
makes it processing and calls it the same way, with no device.

## Listening

- A local socket is always available to a desktop app on the same machine. It is a
  Unix socket, `server.sock` in the library directory unless `--socket <path>` puts it
  elsewhere (owner's choice, 2026-12-08). It is created readable and writable by the
  server's user only (mode 0600) before it accepts a connection, which is what lets the
  server trust whoever connects as the library's owner ([auth.md](auth.md)). A socket
  file left by a server that was killed is replaced at the next start; a socket something
  still answers on, or a file that is not a socket, is left alone and is an error. That
  replacement is safe because the library's lock is held; a `--socket` path outside the
  library has no lock of its own, so two servers must never be given the same one. A
  Unix socket path is at most 107 bytes; a longer one fails and names `--socket`.
- The local socket sits behind a seam: `hoard-server`'s `local_endpoint` module is the
  only code that knows it is a Unix socket, or on Windows a named pipe
  ([below](#on-windows)); the `invite` command connects through it.
- A **network listener** serves the same API, with the same router, over plain HTTP.
  `hoard-server serve` opens it at start, after the socket; with `--local-only` it
  starts closed, which is how a desktop app starts its bundled server. Either way an
  admin opens and closes it while the server runs, with `PUT /api/sharing`, which is
  what the app's Share on the Network switch does; `GET /api/sharing` says whether it
  is open and where it can be reached. A change is announced on every event stream as
  `sharing_changed`, once the listener has opened or closed ([Events](#events)), so
  another admin's app follows it. The server keeps no record of it: the app
  remembers its switch (owner's choice, 2026-12-09, over a setting kept in the library
  and over guessing from a terminal;
  [decision 0035](../decisions/0035-a-standalone-server-listens-by-default.md)). The
  desktop app always starts its server `--local-only` and, when it remembers the
  switch on, opens the listener through the API once the library answers, so that a
  port in use leaves the library running locally instead of stopping it from starting
  (owner's choice, 2026-12-10, with `gnome-share-dialog`).
- The network listener sits behind a seam too: `hoard_server::network` is the only code
  that knows it is TCP. Its `Sharing`, held in `AppState`, opens and closes it, one at
  a time; asking for the state it is in changes nothing. Closing returns once the
  listening socket is closed, so the port is free and a new connection is refused; the
  event streams it carried end at once, and its other connections finish in the
  background under the drain deadline, idle ones closed at once, which is what lets a
  request that closes the listener get its answer over it. Closing runs in a task of
  its own, so it completes even when the request that asked for it is dropped. Opening
  it again binds the same port; port 0 binds any free port, and once bound that port is
  the one reported and bound again (the tests use it).
- **Both listeners serve their connections the same way**, through
  `hoard_server::connections::serve`, in place of `axum::serve`, whose connections can
  be given no timer and not be ended from outside. Each connection is hyper's HTTP/1
  connection, kept alive, in a task of a `JoinSet` the listener owns; each request on it
  carries the listener's `Peer` and a `ConnectionHandle`. A listener that stops (closed,
  or the server stopping) drops its listening socket, asks each connection to finish
  (hyper's graceful shutdown: an idle one closes at once, one mid-request after its
  response), ends at once each connection whose handle says it carries an event stream,
  and at the deadline aborts the tasks of those still open, which drops their sockets.
  A Unix socket's connections end as a TCP one's do. The event stream's handler marks
  its connection, and is told when the listener is stopping already: it then answers a
  stream that ends at once. The handler stores its mark then reads the listener's
  stopping flag; the stop stores the flag then reads each mark, so one side always sees
  the other. The mark is the stream's, cleared when the stream ends, so a request the
  connection carries after a stream that ended (its device revoked, say) is let finish
  as any other. A stream asked for through a listener already stopping sends nothing,
  not even its opening ID. When the server stops, both listeners stop accepting and the
  requests in progress on either get the one deadline; the database is closed only
  after both are done or dropped.
- It binds every IPv4 interface, `0.0.0.0`, on port 4673 (owner's choice, 2026-12-09,
  issue #7, over the Tailscale address only and over the user's choice;
  [decision 0034](../decisions/0034-the-listener-binds-every-interface.md)). Choosing
  interfaces is left to a settings option later (issue #51). Every connection to it is a network
  peer, from whatever address, loopback included: it proves who it is with a device's
  token.
- The addresses it reports, all of which a pairing code carries
  ([decision 0080](../decisions/0080-a-pairing-code-carries-every-address.md)), are
  found without listing interfaces: the local address the operating system would use to reach Tailscale's
  `100.100.100.100`, when that is a Tailscale address (100.64.0.0/10), then the one it
  would use to reach the internet (`192.0.2.1`), unless that is loopback, unspecified or
  the Tailscale one again. No packet is sent: a UDP socket is connected and its local
  address read (`network::addresses`). A route that does not exist leaves its address
  out, so an open listener can report none. Each is a base URL,
  `http://100.101.102.103:4673`, with the port bound. Tailscale comes first, and a
  client prefers the addresses in the order given, so a device that can reach the
  Tailscale address sends its token over the encrypted overlay (owner's choice,
  2026-12-09). A device that reaches only a local-network address sends its token in
  the clear on that network, which is accepted, and only after the library has
  [proved itself](auth.md#proving-the-library) there. Another tunnel's address, or an
  `https://` name in front, is not found this way (issue #51).
- **Slow clients and the cap** (owner's choices, 2026-12-13, with `server-connections`).
  Both listeners close a connection that takes more than 30 seconds to send a request
  head (`connections::HEADER_READ_TIMEOUT`), which also closes a keep-alive connection
  idle for 30 seconds; an event stream is a response in progress and is not held to it.
  Each listener has at most 256 connections open (`connections::MAX_CONNECTIONS`); at
  the cap it stops accepting until one ends, and the kernel queues the rest (over
  accepting and closing at once, and over a cap per peer address). A body sent slowly
  is bounded only by the cap: a body is read only after its token is checked, so only
  a paired device gets that far. Failed tokens are not rate-limited, since a token is
  256 random bits, and a device may hold more than one event stream; the cap bounds
  both. A listener closed and opened again is a new listener with a cap of its own: the
  closed one's connections still finishing do not count against it, for at most the
  drain deadline.
- HTTPS, when wanted, is provided by something in front (Tailscale's serve feature, a
  reverse proxy).
- Run standalone, the binary also offers a command to create an invite; those to export
  and import are M3's ([Export](#export)).

## On Windows

The server builds and runs on Windows, where the Windows app will bundle it
([windows.md](windows.md#the-server-on-windows),
[decision 0084](../decisions/0084-hoard-gets-a-windows-client.md)). CI's `windows` job runs
its tests there ([tooling.md](tooling.md#windows)). What it asks of the operating system
beyond the standard library is in `platform`, one function for each need with one file per
system; `local_endpoint` is split the same way. What differs there:

- **The local endpoint** is a named pipe, `hoard_pipe`'s, which only the server's own user
  can open ([windows.md](windows.md#the-local-pipe)). Its name comes from the library's path,
  and `--socket` takes another pipe's name, beginning `\\.\pipe\` and holding no `\` or `/`
  after that. A name that is taken is waited for, up to 5 seconds, and is then an error: a
  pipe's name lives until the last of its server's handles is closed, so a server started
  again at once can meet the one before it on its way out. A killed server leaves nothing
  behind, and a client still reading keeps no name. `invite` therefore says that no server is
  running once one has stopped. A pipe that is there but takes nobody, as one of a server at
  its cap of connections, it tries for 5 seconds and then reports as busy.
- **Stopping.** Ctrl-C and Ctrl-Break stop the server as SIGINT and SIGTERM do elsewhere. A
  child with no window gets neither, so the app closes its standard input
  ([Command line](#command-line)).
- **File modes.** The server sets none: a library has its folder's own permissions
  ([decision 0128](../decisions/0128-a-library-on-windows-has-its-folders-permissions.md)). In the user's profile that keeps other
  users out; elsewhere, on `D:\` say, the PC's other users may be able to read it. A blob is
  not marked read-only, since a read-only file cannot be renamed over or deleted as on Unix.
- **A rename is not forced to disk.** Windows has no way to sync a directory, so a power cut
  just after a blob, an upload or a copy of the database was put in its place can undo that.
  The files' own contents are synced as everywhere. What such a cut leaves is what
  reconcile and the uploads' sweep tidy, or a row whose file is missing, which reconcile logs.
- **Files in use.** A file that another program holds open without sharing its deletion
  cannot be renamed, renamed over or deleted, and `ffmpeg` opens a blob so. A purge that
  meets one logs it and goes on, leaving a file no row names; reconcile counts it, fails to
  be tried again, and holds it once it is let go. The server's own readers share deletion and
  block nothing. A virus scanner holding a new file for a moment has the same effect on the
  rename that stores it, which is not tried again.
- **Whether a folder can be written** is tried, by opening the database's files to write and
  making a file in the folder, since an access list cannot be asked simply.
- **`ffmpeg` and `ffprobe`** are found beside `hoard-server.exe` before the `PATH`
  ([windows.md](windows.md#ffmpeg)). A crash there is an exit code, from 0xC0000000 up, and
  is taken as a signal is on Unix: tried again, and no judgement of the file. One ended by
  another program, as by Task Manager, exits with 1 and looks like a failure of its own.
- **File names.** A name a Linux library accepts (`a:b?.jpg`, `CON`, a trailing dot)
  cannot be written on Windows, by an export or by a client saving a file.

## Export

Built in M3; the binary has no `export` or `import` command yet. An export is a
directory, optionally archived:

- every version's file under its own name, a converted page's
  [original](data-model.md#items-and-their-files) and its conversion both, so an import
  converts nothing again;
- documented JSON describing items, their pages, versions and attachments, tags and
  aliases, collections, fields with their order and the built-in ones hidden
  ([Managing fields](#managing-fields), designed) and state, at full fidelity;
- optionally, users and device enrolments, so paired devices keep working against the
  new server and only need its address.

Any Hoard server can import an export. A person can also read it without Hoard. An
export writes every item, processing or ready; an import makes each item it makes
[processing](#items) and enqueues its `probe`, as a commit does
([From a file to a ready item](#from-a-file-to-a-ready-item)), so it appears as its
jobs end.
Export and import are the supported way to back up and to move a library.

### Export and import from the app

Designed by `design-gnome-moving-in` on 2026-12-30, and **not built**. The command
line's `export` and `import` and these operations do the same work. The operations
are answered **over the local socket alone** (owner, 2026-12-30: on the library's
computer), to someone who may `administer`; over the network each is `forbidden`.
The boundary learns this as a second thing an operation may declare beside its
capability, "local only", checked against the peer the connection came from
([auth.md](auth.md#the-boundary)).

| Operation | Does |
|---|---|
| `GET /api/export/estimate` | `{"items", "bytes"}`: what an export would hold now |
| `POST /api/export` | Body `{"folder", "people"}`: starts an export into a new folder inside `folder`; 202. `busy` while an export or an import runs; `invalid_request` with `field` `folder` for a folder that is not there, cannot be written, or is inside the library's own directory; `no_space`, with `needed` and `free`, when it would not fit |
| `GET /api/export` | The last export since the server started: `{"state", "folder", "done", "total", "ended_at", "reason"}`, `state` being `none`, `running`, `done`, `cancelled` or `failed` |
| `DELETE /api/export` | Cancels the one running and removes what it wrote; 204 |
| `POST /api/import/look` | Body `{"folder"}`: reads an export's description and uses nothing: `{"library", "exported_at", "version", "items", "bytes", "people", "devices"}`, the last two null when it holds none. Refusals below |
| `POST /api/import` | Body `{"folder", "people"}`: starts the import; 202. Refusals below |
| `GET /api/import` | As `GET /api/export` |
| `DELETE /api/import` | Cancels the one running; 204 |

`reason`, of an export or an import that failed: `no_space` (the disk filled while
it ran), `folder` (the folder could no longer be read or written, as when a disk is
taken away), `stopped` (the server stopped or crashed) and `failed`.

- **An export is of the library as it was when it began.** The library stays in use;
  what is added or changed meanwhile is not in it. It holds every item, sensitive
  ones and the Trash included, and nothing in it is encrypted. The export reads the
  database in one read transaction and holds the blob store's gate against removal
  ([Blob store](#blob-store)) until it ends, so a purge or a reconcile meanwhile
  removes no file it has yet to copy.
- **Its folder** is "Hoard export of <library> <date>", the library's name with
  every character a folder's name cannot hold replaced by `_`, and " (2)", " (3)"
  after it while a folder of that name, whole or `.incomplete`, is there.
- **It is written as `<name>.incomplete`** and renamed when it is whole. A cancelled
  one is removed; one that failed, or that the server's stopping cut short, is left
  under that name. The state of the last export is kept in the database, so after a
  stop or a crash the next start answers `failed` with `stopped`; an `export` job
  that is run again copies nothing.
- **`people`** adds the people and their devices' enrolments
  ([Export](#export)). Whoever holds such an export can act as any of them. How a
  device is given a moved library's new address is not designed (issue #445).
- **An import is taken only by an empty library** (owner, 2026-12-30): no item,
  processing or in the Trash either; no upload or fetch unfinished; nobody but the
  owner; no device paired; no invite or pairing code outstanding. Otherwise
  `not_empty`; merging into a library that has items is issue #444. Tags,
  collections, fields, saved searches and slideshows the owner made in it do not
  stand in the way: they are replaced. Its other refusals: `busy` (an export or an
  import runs); `not_an_export`; `incomplete` (a folder still named `.incomplete`,
  or one whose description does not match its files); `update_server` (an export
  made by a newer Hoard); `no_space`.
- **The import replaces** the library's name, fields, tags, collections and settings
  with the export's, and with `people` its people and devices, the owner becoming
  the export's owner. Without `people`, everything a person did is the owner's.
  Whether the library is shared on the network is this computer's and stays.
- **All or nothing.** An import that is cancelled, fails, or is cut short by the
  server stopping or crashing leaves the library as it was before it began: its
  name, its fields, tags, collections and settings, its owner, and no item, person
  or device of the export's. An `import` job that is run again after a stop only
  finishes that undoing. The library can then take an import again.
- **While it runs the library answers nothing else**: every other operation is
  `importing`, and `server-info` says `"importing": true`. Answered as ever:
  `server-info`, `GET /api/me`, `GET /api/events`, and `GET` and `DELETE
  /api/import`. The export's devices are accepted only once the import has ended.
  The files are copied, so the export stays as it was.
- **Announced**: `export_changed` and `import_changed`, with the state as `GET`
  gives it, to the owner's devices that may administer; an app that is not on the
  local socket has no use for them. Changes of state are in the ring; progress is
  sent at most once a second and live only, as `converting` is.
- Both run as jobs, one at a time. The job never fails and is never retried: what
  ended the work is in the export's or the import's state.


## wtag import

Built in M3. A separate tool pulls a library from a running wtag server through its API.

- wtag's sensitive marker becomes the sensitive flag.
- Its "untagged" marker is dropped; those items stay in the Inbox. All other imported
  items are marked triaged.
- Its "autotagged" marker is kept as an ordinary tag.
- Other tags arrive flat, to be arranged into a tree afterwards.
- Files are imported as wtag stored them; wtag kept no file as it was added. A file
  outside the [set](#formats) is converted as an added one is, and one Hoard does not
  take is left out and reported.
- Each item is made [processing](#items) with its `probe` job, as a commit's is, and
  appears as its jobs end.

**Running it** (designed by `design-gnome-moving-in`, 2026-12-30: a command, with no
screen in any app, owner's choice):

- `hoard-import-wtag --from <the wtag server's address> [--socket <path>]
  [--dry-run] [--report <file>]`. It signs in to wtag with a name and a password it
  asks for on the terminal, never taken as arguments, and adds to a running Hoard
  library over its local socket, as the owner. With the Flatpak it is run while the
  app is open: `flatpak run --command=hoard-import-wtag dev.beaw.Hoard --from …`
  (that a second run of the Flatpak reaches the first one's socket is not confirmed).
- It adds through the same operations an app uses, so the library need not be
  empty, and an item whose bytes the library already holds is found and not added
  again: a run that was stopped is run again.
- It prints a line of progress every hundred items and, at the end, how many were
  imported, how many the library already held, and each file left out with its
  reason; `--report` writes the same to a file. `--dry-run` reads wtag and reports
  what would be done, adding nothing.
- The items appear in the app as any added items do.

## Building on the server

The patterns the `server-skeleton` slice set, for every later server slice to follow.

### Where code goes

| Crate or module | Holds |
|---|---|
| `hoard-api` | Every request and response type, deriving `Serialize`, `Deserialize` and `ToSchema`; `API_VERSION`; `PROOF_LABEL`; `ApiError` and `ErrorCode`; `serve::ServeFailure`, the exit statuses of `serve`. Nothing server-only, since the core compiles it too |
| `hoard-server`, `main.rs` | The command line only: parse, set up logging and signals, call the library |
| `hoard_server::Server` (`lib.rs`) | Opening a library, its database (recovering its jobs and enqueuing `reconcile`), its blob store, its thumbnails, its socket and, unless `local_only`, its network listener (`Server::open`, async), then serving and working jobs until a shutdown future completes (`Server::run`) |
| `hoard_server::library` | The library directory and its lock; the `library` row; the library's name (`library::name`) |
| `hoard_server::blobs` | The [blob store](#blob-store) and its [seam](#the-seam): `BlobId`, `BlobStore`, `BlobWriter`, `BlobReader`, and the gate's guards `Pin` and `Removal` |
| `hoard_server::db` | The [database](#database-access): `Database` with its writer and readers, `db::Error`, `db::add_functions` (the SQL functions every connection has: `hoard_fold`, `hoard_fold_value`, `hoard_sort_key`, `hoard_base`, `hoard_shuffle`, `hoard_name`, `hoard_key`, `hoard_blank`), `db::migrations` with the runner and the list, and `db::copies`, the [copy made before migrating](#migrations) |
| `crates/hoard-server/migrations/` | The numbered migrations |
| `hoard_server::thumbnails` | The [thumbnails](#derivatives): `Thumbnails` (the files in `derivatives/`: `open`, `path`, `write`, `remove`, `list`; `AppState` and the jobs' `Context` hold one), `Size`, and the `MakeThumbnails` job with its pipeline in `thumbnails::make` and its sources in `thumbnails::decode` |
| `hoard_server::jobs` | The [jobs](#jobs): the `Job` trait, `enqueue`, `enqueue_unless_pending`, `kinds()` (every kind the server works) and the runner, `Jobs` |
| `hoard_server::purge` | Deleting items in the Trash for good: the `Purge` job that empties it and `batch`, one batch's write, of the whole Trash or of the items named for it ([Jobs](#jobs)); `one`, the write that deletes [one item](#trash); `delete_for_good`, the order of gate, write, files and notices both keep. `api::trash` has `POST /api/trash/empty`, `POST /api/trash/delete` and `DELETE /api/items/{id}` |
| `hoard_server::reconcile` | The `Reconcile` job, which holds stored files and deletes thumbnails no row names, puts back held files a row names, folder by folder, and deletes files held for 30 days ([Jobs](#jobs)) |
| `hoard_server::formats` | Which files the library takes, and how each is judged ([Formats](#formats)) |
| `hoard_server::probe`, `hoard_server::convert` | The `probe` and `convert` jobs ([Jobs](#jobs)) |
| `hoard_server::embedded` | What a file says of itself ([Derivatives](#derivatives)), each called by the `probe` job: `of_file` (a picture, an animation or a video), `quarter_turned` (a HEIF's or AVIF's turn) and `vorbis::description` (a FLAC's or an Ogg's), with its parts `container` (finding the packets and the turn), `xmp`, `iptc` and `vorbis` |
| `hoard_server::events` | The [event hub](#events), `Events`: publishing, the ring, subscriptions, the keep-alive interval. `api::events` serves it as `GET /api/events` |
| `hoard_server::local_endpoint` | The local socket, or on Windows the pipe, the [seam](#listening) |
| `hoard_server::platform` | What is asked of the operating system, one file per system ([On Windows](#on-windows)) |
| `hoard_server::network` | The network listener, its [seam](#listening): `Sharing`, which opens and closes it, `OpenError`, `DEFAULT_PORT`, and the addresses it reports |
| `hoard_server::connections` | How both listeners serve their connections ([Listening](#listening)): `serve`, the head timeout, the cap (`Limits`), and `ConnectionHandle`, which the event stream marks its connection with |
| `hoard_server::api` | The routes: one module per resource, each handler beside its OpenAPI annotation, all registered in `api::routes()`; `AppState`, what handlers share, holding the database, the blob store, the thumbnails, the uploads, the network listener's `Sharing`, the library's name and ID, the `StrangerKeys` and the event hub, with `write_and_publish` for a write whose change is announced; `ApiFailure`, the error a handler returns |
| `hoard_server::api::media` | `GET /api/items/{id}/files/{blob}` and `.../thumbnails/{size}`: the range rules (`byte_range`) and the one response builder for 200 and 206 ([Media](#media)) |
| `hoard_server::api::sharing` | `GET` and `PUT /api/sharing` |
| `hoard_server::uploads` | The [upload](#uploads) store: `Uploads` (the files in `uploads/`, `claim`, `append`, `sweep`; `AppState` holds one), `UploadId`, and `uploads::rows`, the queries on the `uploads` table |
| `hoard_server::api::uploads`, `api::tus` | The upload endpoints and the layer that puts `Tus-Resumable` on their responses; the protocol's header parsing, base64 and date |
| `hoard_server::ingest` | The [commit](#the-commit)'s write: `commit` (the one write, in a transaction), `check` (tags and collections, before anything moves), `add_pages` (the write of [pages added to an item](#pages)) and `check_room` (whether the item takes them), `matching` (the item that holds some bytes), `kind_of`, `file_of` (an upload's metadata), `enqueue_jobs`, and their `ingest::Error`. The requests' side, `POST /api/items` and `POST /api/items/{id}/pages`, is in `api::items` |
| `hoard_server::api::boundary` | The middleware every operation passes (not the 404 and 405 fallbacks): makes the principal, checks the operation's declared capability ([auth.md](auth.md#the-boundary)) |
| `hoard_server::api::extract` | `Body`, `Params` and `Query`, which a handler takes in place of axum's `Json`, `Path` and `Query` so that what does not parse is `invalid_request` |
| `hoard_server::auth` | Roles and their capabilities, `Peer`, `Principal`, `Token`, `Code`; and what [proves the library](auth.md#proving-the-library): `Challenge`, `proof`, and `StrangerKeys`, the keys that answer for devices the library does not know |
| `hoard_server::items` | Items in the database: `create`, `find` and `state` (through the sensitive filter, taking an `Actor`), the state operations `set_inbox`, `set_sensitive`, `trash` and `restore`, `State::places` (which places an item is in), `file` (whether an item refers to a blob, for serving it; `ItemFile`), and their `items::Error`. `items::grid` has the [grids](#grids): `Place`, `GridRequest` and `grid`. `items::selection` has a [change over many items](#many-items-at-once): `resolve` (a selection to a condition over `items`), `change_state`, `Edited` (the items an edit writes by), `edited_in_order` (those in a grid's order), `summarise`, and `Changed`, what a change did and its notices. `api::items` has the handlers of both |
| `hoard_server::names` | How a tag's or collection's name is checked (`valid_name`) and compared (`fold`), and `names::Invalid` |
| `hoard_server::tags` | Tags in the database: `create`, `find`, `children`, `text_range`, `change`, `arrange`, `merge`, `delete` and `delete_many` of the tree, `change_item` and `of_item` for an item's tags, `add_over` and `remove_over` for a selection's, `suggestions` for completing a typed word, `resolve` for names, `subtree` and `carries_sql` for matching, and their `tags::Error`. `api::tags` has the handlers; `PATCH /api/items/{id}/tags` is in `api::items` |
| `hoard_server::fields` | Custom fields in the database: `define`, `find`, `list`, `by_key`, `change` and `delete` of the definitions, `change_item` (the one edit of an item's fields, built-in ones included), `set_over` and `restore_over` (the edits of a selection's) and `of_item` for an item's custom values, `valid_key`, and their `fields::Error`. `api::fields` has the handlers; `PATCH /api/items/{id}/fields` is in `api::items` |
| `hoard_server::search` | [Search](#search): `check`, `search` and `count`, with `search::values` (reading dates, sizes, durations, numbers, ranges and lists), `search::validate` (a parsed query against the library) and `search::compile` (a checked query to SQL). `api::search` has the handler |
| `hoard_server::collections` | Collections in the database: `create`, `find`, `children`, `change` and `delete` of the tree, `change_items` and `of_item` for a collection's items and an item's collections, `file_over`, `unfile_over` and `refile` for a selection's filing, `subtree` and `holds_sql` for matching, the order's helpers, and their `collections::Error`. `api::collections` has the handlers |
| `hoard_server::accounts` | Users, devices and pairing codes in the database: `accounts::users`, `accounts::devices` (`principal` reads a device and its user by the device's ID, `token_hash` the hash a proof is keyed with), `accounts::codes`, and their `accounts::Error` |
| `hoard_server::api::codes` | The pairing endpoints; the link and its percent-encoding |
| `hoard_server::api::prove` | `POST /api/prove`, one path for devices the library knows and those it does not ([auth.md](auth.md#proving-the-library)) |
| `hoard_server::invite` | The command-line invite's client: one request over the local socket with hyper |

### Adding an endpoint

1. Put its request and response types in `hoard-api`, with doc comments: they become the
   document's descriptions.
2. Write the handler in a module of `hoard_server::api`, annotated with
   `#[utoipa::path(...)]`. Its path is written without `/api`. Its responses list every
   success it returns and `(status = "default", body = ApiError)`; a test fails for any
   operation without that default. It declares what it requires, as
   `security(("device" = ["edit_items"]))` with the one capability it needs, several of
   those as alternatives when what is asked decides which (the handler then checks it), or
   `security(())` if anyone may call it with no credential. An operation without one is
   refused for everyone, and a test fails naming it ([auth.md](auth.md#the-boundary)).
3. Have it return `Result<Json<T>, ApiFailure>` when it can fail, and build the failure
   with `ApiFailure::new(code, message)`. A new code goes into `ErrorCode` and gets its
   status in `ApiFailure::status`, and into the table [above](#errors). A handler that
   needs the database takes `State<AppState>`; `?` on a `db::Error` answers `internal`.
   One that needs to know who asks takes `auth::Principal`; whatever serves items
   applies `Principal::sees_sensitive`. A body is taken as `extract::Body<T>` and path
   parameters as `extract::Params<T>`, never axum's own.
4. Register it in `api::routes()` with `routes!(...)`. Run `cargo xtask openapi` and
   commit the document with the change.
5. Test it test-first in `crates/hoard-server/tests/`, over the real socket:

```rust
mod support;
use support::TestServer;

#[tokio::test]
async fn server_info_reports_the_api_version() {
    let server = TestServer::start().await;
    let reply = server.get("/api/server-info").await;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json()["api_version"], hoard_api::API_VERSION);
}
```

A test that nothing came on an event stream does not wait for a quiet time. It calls
`stream.quiet(&server)` (`quiet_apart_from_jobs` where job events are no concern), which
publishes a sentinel, an `items_changed` for an item that does not exist, in every place
and for every role (`TestServer::publish_sentinel`), and reads the stream up to it,
panicking on anything else: the hub delivers in publish order and a handler publishes
before it replies, so what the test rules out would have come first. `next()` skips
sentinels that earlier calls left unread. Where the effect ruled out comes from a job, the
test first waits for the job's ending event. A test that must see a commit's detached task ended
takes the claims on its uploads (`state().uploads.claim`), which the task holds until it ends.
Unit tests of the hub and the purge do the same with a sentinel of their own; the database's
wake tests read the wake at once, since a write wakes before it returns. A test that must know
the server has accepted a connection it made on the socket waits on `Server::accepted()`, a
`watch` of the count (for tests).

A test of uploads (`tests/uploads.rs`) builds its requests with hyper's client, whose
body can be sent in pieces and cut off; `backdate_upload(id, expires_at)` moves an
upload's expiry, `sweep()` runs the sweep and `upload_file(id)` is where its bytes are.

`TestServer::start` opens a fresh scratch library (its database migrated), serves it inside the test's runtime
on its socket only and returns once the socket accepts connections and the `reconcile`
job its start enqueued has finished, so that its job events are behind the test (a
stream's event IDs do not start at 1); `state()` is the server's `AppState`; `TestServer::sharing`
does the same with the network listener open on a free port, and `start_with(local_only,
port)` as `serve` would with those options. `get` and `request` send one request
with an empty body over the socket with hyper's client, and `send` one with a JSON body.
Over the socket a request is the owner's. `pair(name, role)` adds a user with a device
and returns its token. `tcp(token)` is a client that sends each request over a new TCP
connection from `127.0.0.1` to the network listener, as a paired device would, with
that token or none; `port()` is the port the listener binds. `device(&paired)` or
`network(token)` is a client that hands requests to the server's router in process as
a network peer, which needs no listener open and lets a test say what the listener
vouched for. `TestServer::sharing` fixes the listener's reported address to
`http://127.0.0.1:<port>` (`Sharing::fix_addresses`, for tests), so a test can follow a
pairing link's address to the listener whatever routes the machine has; `Sharing::fix_loopback`
does the same for a listener opened on port 0, naming the port it got, which the core's
test harness uses so that no two tests need the same free port; `backdate_code(id,
expires_at)` moves a code's expiry, as `backdate_seen` does a device's last seen. A test of an operation covers its refusals: no
token, and a role without the capability. Dropping a `TestServer` aborts its server without waiting; a test
that needs the server's files closed calls `stop()`. Tests of the binary itself
(`tests/binary.rs`) start `hoard-server serve`, wait until its socket accepts a connection, as the app will, and
stop it with SIGTERM, on Windows by closing its input; those not about the network pass `--local-only`, so the default
port is never in their way. Unit tests that need a directory use the `Scratch` type in
`src/scratch.rs`, which keeps paths short enough for a socket.

### Adding to the schema

1. Add the next migration: `crates/hoard-server/migrations/NNNN-slug.sql`, one number
   past the last, and its line in `db::migrations::MIGRATIONS`. Follow the
   [conventions](#schema-conventions). A test fails when a file is missing from the
   list, a number is skipped or taken twice, or a table is not `STRICT`. Two tracks that
   add a migration in parallel both take the same number; the second to merge renumbers
   its own after taking `main` in. To change a table's constraints, rebuild it: create
   the new table, copy the rows, drop the old one and rename the new one, as SQLite's
   documentation for `ALTER TABLE` describes; the runner keeps the rows that refer to
   it. A rebuild of `items` copies `text_key` too and remakes the seven triggers that
   read it (`item_text_on_insert`, `_update`, `_delete`, `_field_insert`, `_field_update`,
   `_field_delete` and `items_text_key_on_update`, of migrations 0014 and 0020); a test checks that
   they exist after `migrate`.
2. Write the queries as functions in the module of their area, taking
   `&rusqlite::Connection` to read and `&rusqlite::Transaction` to write, as
   `library::identity` does. Something that has to change with a write, such as a job
   it enqueues, takes the same `&Transaction`, so both commit or neither does.
3. Call them inside `Database::read` or `Database::write`:

```rust
let identity = state.database.read(library::identity).await?;
state.database.write(move |tx| tags::delete(tx, id)).await?;
```

4. Test them test-first against a database migrated to the latest version, as
   `library.rs`'s tests do: `rusqlite::Connection::open_in_memory()` and
   `db::migrations::migrate(&mut connection, MIGRATIONS)` for the queries alone, or a
   `TestServer` through the API. Tests of `Database` itself use `Database::open_with`
   with a migration list of their own.

### Adding a job kind

1. Make the job a type that derives `Serialize` and `Deserialize`, holding what the job
   needs to find its work (an item's ID, not the item), and implement `jobs::Job` for
   it: `KIND`, a name never changed once released, and `run`. Override `CONCURRENCY`,
   `MAX_ATTEMPTS` or `FIRST_RETRY` when the defaults (1, 5, 10 s) do not suit it, and
   `ended` when the job's end must write something in the same transaction, as `probe`
   and `thumbnails` make their item ready ([Finishing](#jobs)).
2. In `run`, use the context's `database()`, report `progress(done, total)` when the job
   is long, and return `Failure::retry` for what may pass, `Failure::permanent` for what
   will not, and `Failure::stopped` when it gives up because `is_stopping()`. A
   `db::Error` converts into a retryable failure. Make running it twice the same as
   running it once. Work that must not be left half-done when the job is dropped at the
   stop deadline, such as a write with the files it removes or the notice it publishes,
   goes in `context.step(...)`, never in a `tokio::spawn` of its own, which the stop
   would not wait for ([Stopping](#jobs)). Keep a step well under its three seconds.
3. Register it in `jobs::kinds()`, one line: a kind that is not there is never run.
4. Enqueue it in the transaction of the change that needs it:

```rust
state.database.write(move |tx| {
    let item = items::create(tx, &new_item, user)?;
    jobs::enqueue(tx, &Probe { item, time_zone: None, device: None })?;
    Ok(item)
}).await?;
```

5. Test the kind's `run` directly, and its enqueuing through the change that does it.
   The runner's own behaviour is tested in `jobs::tests`, with scripted kinds. To be
   tested without its programs (`Server::with_programs`), a kind has to take their names
   from `Context::programs()`, which only `probe` does so far.
