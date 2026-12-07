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

- Thumbnails are AVIF in two sizes, 256 and 512 pixels on the long edge, never
  upscaled. 256 serves dense grids, lists and phone grids; 512 serves HiDPI desktop
  tiles. The full-screen viewer shows originals, so there is no screen-size preview; one
  can be added later as its own derivative if viewing huge originals remotely is slow.
- Thumbnails are encoded with ravif (through `image`) at speed 8, quality 60, one
  thread per encode: SSIMULACRA2 about 70, about 35 KiB per item for both sizes
  ([measurements](#measured-thumbnail-cost),
  [decision 0011](../decisions/0011-avif-kept-after-measurement.md)). Building rav1e's
  assembly needs `nasm`; without it encoding is 2.5× slower.
- Still images are decoded by Rust image crates; HEIC is an optional build feature.
- Video and audio are probed, and poster frames extracted, by spawning `ffprobe` and
  `ffmpeg`.
- Embedded metadata (EXIF, XMP, audio tags) is read in-process and mapped onto built-in
  fields.

**Open:** the format of short video previews.

### Measured thumbnail cost

Measured on 2026-12-06 by the throwaway `spike-avif-throughput` benchmark, on the
owner's desktop: AMD Ryzen 5 5600X (6 cores, 12 threads), 32 GB, Bazzite, in the Ubuntu
26.10 dev container, Rust 1.100.1, default release profile for the default x86-64
target (no `target-cpu=native`). Stack: image 0.25.10, whose AVIF encoder is ravif
0.13.0 over rav1e 0.8.1 with its assembly built (the `nasm` feature); fast_image_resize
6.2.0, Lanczos3; lossy WebP from libwebp through libwebp-sys 0.14.5 at method 4.
Quality is scored with SSIMULACRA2 (ssimulacra2 0.5.1) against the resized source,
alpha composited over mid grey; about 90 is visually lossless, 70 high, 50 medium.

Sources were eight CC0 files from Wikimedia Commons, read into memory first so disk is
not counted: a 1280×960 JPEG, JPEGs of 12, 24 and 45 MP, a 31 MP PNG photo with
transparency, a 1.4 MP PNG with transparency, a 2438×1254 PNG screenshot and a 4020×1601
PNG logo with transparency. Each timing is the median of up to five runs, one thread per
encode. For images with transparency ravif encodes the colour and alpha planes at the
same time, so those encodes can use two threads. The desktop was in use during the runs
(load average 2 to 10), so single timings carry perhaps 10 to 20 % noise.

**Decode and resize, per source (ms).** Resize is to one long edge from the full decode;
it varies little with the target size.

| Source | Decode | Resize |
|---|---|---|
| 1280×960 JPEG | 6 | 1–3 |
| 12 MP JPEG | 80 | 9–14 |
| 24 MP JPEG | 159 | 21–28 |
| 45 MP JPEG | 598 | 29–118 |
| 31 MP PNG, transparency | 188 | 118–137 |
| 1.4 MP PNG, transparency | 6 | 2–3 |
| Screenshot PNG | 9 | 4–16 |
| Logo PNG, transparency | 25 | 11–17 |

**Encode time (ms) and size (KiB), mean over the sources, by long edge.** AVIF speed is
rav1e's 0 to 10 (10 fastest); quality is ravif's 1 to 100. Score is the mean
SSIMULACRA2.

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
time were interpolated to the AVIF thumbnail's SSIMULACRA2 score.

| AVIF setting | AVIF bytes ÷ WebP bytes (256 / 512 / 1600) | AVIF time ÷ WebP time |
|---|---|---|
| s4 q60 | 0.76 / 0.75 / 0.71 | 15–21× |
| s6 q60 | 0.79 / 0.79 / 0.74 | 12–16× |
| s6 q70 | 0.81 / 0.82 / 0.77 | 12–14× |
| s8 q60 | 0.79 / 0.80 / 0.76 | 10–13× |
| s10 q60 | 1.00 / 1.01 / 0.96 | 3–5× |

The saving depends on content. At s8 q60, 512 px: opaque photos (the 12, 24 and 45 MP
JPEGs) 0.90 to 0.92; images with transparency 0.51 to 0.63; the already-compressed
1280 px JPEG 0.84; the screenshot 1.13. ravif always encodes 4:4:4 chroma at 10 bits and
the `image` wrapper exposes neither, which is part of why photos gain little.

**Throughput, whole items.** Each item is decoded from memory, resized to each size of
the ladder and encoded; workers are threads, each taking the next item. Peak memory is
the process's resident peak, including about 88 MB of sources held in memory.

| Ladder, setting | 1 worker | 2 | 4 | 6 | 8 | 12 |
|---|---|---|---|---|---|---|
| 256+512, AVIF s6 q60, all eight sources | 2.6 items/s, 416 MB | 4.5, 523 | 7.1, 757 | 7.8, 984 | 10.1, 1185 | 10.9, 1621 |
| 256+512, AVIF s8 q60, all eight | 2.8, 421 | 5.1, 531 | 8.5, 782 | 10.8, 977 | 11.4, 1213 | 13.0, 1586 |
| 256+512, WebP q50, all eight | 5.0, 381 | 9.3, 589 | 17.4, 826 | 23.5, 1089 | 25.9, 1482 | 27.9, 1975 |
| 256+512+1600, AVIF s6 q60, all eight | 0.62, 690 | 0.96, 854 | 1.5, 1175 | 1.6, 1414 | 1.8, 1640 | 2.0, 1862 |
| 256+512, AVIF s6 q60, 12 MP JPEG only | 3.0, 111 | 5.4, 168 | 9.8, 258 | 12.5, 351 | 13.5, 454 | 15.2, 619 |

- Twelve workers give about 5× one worker for typical photos and about 4× over the
  mixed set, where the 31 and 45 MP sources are bound by memory more than by the
  encoder. Six workers already give most of it (4.2× for the 12 MP photo).
- Memory per worker is roughly the decoded original: about 45 MB for a 12 MP JPEG and up
  to about 130 MB for the 31 and 45 MP sources. The encoder's own memory is small.
- Without rav1e's assembly (a build without `nasm`) AVIF encodes are 2.5× slower and a
  256+512 item about 2× slower (12 MP photo, s6 q60: 334 ms against 686 ms per item).

**First-time generation, estimated.** Single-thread cost per item, weighted for a
library of 60 % 12 MP photos, 10 % 24 MP, 5 % 45 MP, 15 % small JPEGs, 5 % screenshots
and 5 % images with transparency, divided by the speed-up measured with all 12 threads
busy (4.2 to 5.1×; for the ladder with 1600, 3.3 to 5.1×; for WebP, 4.2 to 5.6×):

| Ladder, setting | ms per item, one thread | KiB per item | 100k items | 1M items |
|---|---|---|---|---|
| 256+512, AVIF s8 q60 | 319 | 35.5 | 1.7–2.1 h | 17–21 h |
| 256+512, AVIF s6 q60 | 362 | 35.1 | 2.0–2.4 h | 20–24 h |
| 256+512, AVIF s6 q70 | 386 | 43.3 | 2.1–2.6 h | 21–26 h |
| 384+768, AVIF s8 q60 | 594 | 76.8 | 3.2–3.9 h | 32–39 h |
| 256+512+1600, AVIF s6 q60 | 1859 | 269 | 10–16 h | 4–6.5 days |
| 256+512, WebP q50 | 139 | 42.4 | 0.7–0.9 h | 7–9 h |

Video items, ffmpeg poster frames, HEIC, JPEG XL and AVIF originals, reading originals
from disk and any other machine were not measured; a low-power always-on server would be
several times slower.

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
