# Server

`hoard-server` is one Rust binary. It needs no external services. Library choices and
their reasons are in [dependencies.md](dependencies.md).

## Library directory

Everything a library consists of lives under one directory.

- The database: SQLite in WAL mode, with full-text search.
- The blob store: originals, byte-exact, addressed by `b3:<hash>` (BLAKE3, with the
  algorithm in the ID so another can be added).
- Derivatives: thumbnails and previews. Disposable; can be deleted and regenerated.
- Partial uploads and temporary files.

Blob storage sits behind a seam so another backend is possible later. Local disk is the
only one built.

Moving a library to another machine goes through [export](#export), not by copying this
directory.

## Database access

One dedicated writer and a pool of readers, matching SQLite's single-writer model.
Schema changes are numbered migrations. Uniqueness that the design relies on (one blob
per hash, one name per tag) is a database constraint.

## Jobs

Background work is a row in a jobs table in the same database, worked by async tasks.
A job is enqueued in the same transaction as the change that needs it, so the two cannot
disagree. Jobs have retries and report progress.

Job kinds: probe a file, extract embedded metadata, make derivatives, fetch a URL, apply
an image edit, import, export, purge the Trash, reconcile the blob store.

No whole-library work ever runs inside an HTTP request. New kinds of analysis are added
as new job kinds.

## Derivatives

- Thumbnails are AVIF, in a small ladder of sizes.
- Still images are decoded by Rust image crates; HEIC is an optional build feature.
- Video and audio are probed, and poster frames extracted, by spawning `ffprobe` and
  `ffmpeg`.
- Embedded metadata (EXIF, XMP, audio tags) is read in-process and mapped onto built-in
  fields.

**Open:** the size ladder, and the format of short video previews.

## HTTP API

- Plain HTTP with JSON bodies, resource-style.
- Request and response types live in the `hoard-api` crate, used by both server and core.
  An OpenAPI document is generated from them and checked into the repository; the check
  command fails if it is stale.
- Input is validated at the boundary. Errors use one shape with a stable machine-readable
  code; status codes mean what they say.
- Lists use cursor pagination.
- Edits are operations (add this tag, remove that one), never whole-object replacement.
- A server-info endpoint reports the API version so a mismatched client can say "update
  needed".
- Unversioned until a consumer needs a second version.

### Authorization

Each request is authenticated once at the boundary into a principal (user, device,
role). Every operation declares the capability it requires in one uniform place. Media
bytes, thumbnails and metadata all pass through the same check, including the sensitive
filter. Details in [auth.md](auth.md).

### Media

Originals and derivatives are served with range requests. Clients' image and video
libraries fetch them directly with the device token; these bytes do not pass through the
core.

### Events

Each client holds one server-sent event stream. It carries job progress and "this
changed" notices; the client refetches what it is showing. The stream resumes from the
last event seen after a reconnect.

### Uploads

Uploads use the tus resumable upload protocol. The server side is implemented in this
codebase against the specification. A finished upload is then committed into the
library together with its instructions: tags, collections, and whether several uploads
form one item.

## Ingest

- Files arrive by upload from a client, or by URL.
- **Add by URL**: the server fetches a direct file URL itself and records it as the
  item's source. Page-scraping extractors are out of scope.
- On commit the server hashes the bytes, resolves [duplicates](data-model.md#duplicates),
  creates the item in the Inbox, and enqueues probing, metadata extraction and
  derivatives.

**Open:** limits for URL fetches (maximum size, whether private addresses are allowed).

## Listening

- A local socket is always available to the desktop app on the same machine.
- A TCP listener is off until sharing is enabled, then serves plain HTTP. HTTPS, when
  wanted, is provided by something in front (Tailscale's serve feature, a reverse proxy).
- Run standalone, the binary also offers commands to create an invite, export and import.

## Export

An export is a directory, optionally archived:

- original files under their own names;
- documented JSON describing items, their pages, versions and attachments, tags and
  aliases, collections, fields and state, at full fidelity;
- optionally, users and device enrolments, so paired devices keep working against the
  new server and only need its address.

Any Hoard server can import an export. A person can also read it without Hoard.
Export and import are the supported way to back up and to move a library.

## wtag import

A separate tool pulls a library from a running wtag server through its API.

- wtag's sensitive marker becomes the sensitive flag.
- Its "untagged" marker is dropped; those items stay in the Inbox. All other imported
  items are marked triaged.
- Its "autotagged" marker is kept as an ordinary tag.
- Other tags arrive flat, to be arranged into a tree afterwards.
- Files are imported as wtag stored them; wtag did not keep originals.
