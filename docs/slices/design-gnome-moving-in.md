# Slice: design-gnome-moving-in

- Track: design-gnome-library, milestone M3
- Design areas: [interaction.md](../design/interaction.md),
  [gnome-screens.md](../design/gnome-screens.md#adding),
  [server.md](../design/server.md#ingest) (also "Export" and "wtag import"),
  [auth.md](../design/auth.md), [core.md](../design/core.md),
  [mockups](../design/mockups/README.md), [README.md](../design/README.md) (its open
  question on the limits of a fetch by URL)
- Issues taken: none. Issue #427 (saved slideshows in an export) and issue #42 (jobs'
  priorities) stay with the slices that build export and the wtag import.
- Model: extra large, a design slice: no implementer. The orchestrator writes the
  documents with the owner; the review is on the extra-large model.

## Goal

The design files say, with mockups the owner has approved, how someone adds an item
from an address in the GNOME app and what the library will and will not fetch, how an
admin exports the library and imports an export into an empty one, and how the wtag
import is run, and the roadmap holds the slices that build it.

## Acceptance checks

- [ ] `server.md` "Ingest" has the fetch by URL in full, marked designed and not
  built: the request, who may ask, which addresses are fetched for whom, redirects,
  what ends a fetch, how it shows while it runs and how it is cancelled, each
  refusal, and what the item keeps of the address; its "Open" line is gone and
  `README.md`'s open question is closed.
- [ ] `interaction.md` has the shared rules for adding from an address and for
  export and import, and its table of areas agrees.
- [ ] `gnome-screens.md` has Add From an Address (the dialog, progress, every failure
  with its copy) and, in Library Settings on the library's computer, Export (the
  folder, the switch for people and devices with its warning, progress, the end and
  failures) and Import (only into an empty library, what the export holds shown
  first, progress, the end and failures), the narrow window and the starting copy.
- [ ] `server.md` "Export" and "wtag import" say what the app's screens ask of the
  server and how the wtag tool is run and what it reports; `core.md` names the state
  and commands as signatures.
- [ ] Mockups exist as `docs/design/mockups/gnome/moving-*.html` with their `.png`,
  every part the text cites has a callout, and `index.html` is regenerated.
- [ ] Each answer of the owner's that the rules for records call for is a record
  from 0209 on, indexed.
- [ ] `docs/ROADMAP.md` holds the slices that build the design, fitted to the
  existing `server-export` track, and the owner has approved the design (date in
  `docs/design/README.md`).
- [ ] `docs/design/mockups/options/` is absent at close.

## Out of scope

- Page-scraping extractors: only a direct file address.
- Merging an export into a library that has items (an issue is filed).
- Exporting from a paired device, and an export as a download.
- A screen for the wtag import.
- Scheduled or incremental backups.
- Whether a library outlives its app (issue #322).
- Add by address on Android and Windows: M4's design, from the shared rules.
- Any code.

## Plan

No implementer: the orchestrator does this with the owner.

1. Put the questions to the owner. (Done 2026-12-30: six answers, below.)
2. Write the fetch by URL in `server.md`, the shared rules in `interaction.md` and
   the screens in `gnome-screens.md`.
3. Write export and import: what the screens ask of the server, the core's
   signatures, the screens.
4. Write how the wtag tool is run.
5. Put to the owner each choice the writing turns up that is theirs.
6. Draw the mockups: `moving-address` (Add From an Address and its failures),
   `moving-export`, `moving-import`, `moving-narrow`.
7. Cut the build slices into `docs/ROADMAP.md`; file the issue for merging.
8. Put the gallery on the owner's review page, show the documents and mockups,
   record the approval.
9. `finish-slice`, with the review on the extra-large model.

## Decisions made here

Owner, 2026-12-30, each the recommended option:

- **Private addresses are fetched only for an admin.** Anyone who may add fetches
  public addresses; home-network and tailnet addresses only an admin; the server's
  own loopback never (over never, and over for everyone who may add).
- **A fetch has no fixed size limit, as an upload has none.** It ends when the
  address sends nothing for a minute or the disk is nearly full, shows in the adding
  list and can be cancelled there (over a fixed limit, and over an admin's setting).
- **Export and import are done on the library's computer**, in Library Settings, by
  an admin (over any admin's device with a download).
- **An export is imported only into an empty library** (over merging).
- **The wtag import has no screen**: it is a command (over a dialog).
- **Export writes a folder, with a switch for people and devices**, off to start,
  with a warning; import shows what an export holds before it starts (over always
  everything, and over never from the app).

## State

Plan approved by the owner, 2026-12-30. Steps 1 to 8 done: the design and its
mockups were approved by the owner on 2026-12-30 (settled in the writing and approved
with it: a page is refused as not a file; a fetch stops under 1 GiB free; the window
shows only an import while it runs, and stopping it empties the library; Import a
Library… on an empty library's page; how the wtag tool is run). Issues #444 and #445
filed. finish-slice: the review ran on the extra-large model (one pass, 14 findings). Two
were the owner's to settle, 2026-12-31, each the recommended option: an item's source
is the address without its query, and a redirect never leads to a stricter kind of
address. All were fixed in this slice's files, not reviewed again.

## Next step

Step 9.
