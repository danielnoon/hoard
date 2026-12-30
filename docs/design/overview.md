# Overview

Hoard is a self-hosted **collection manager**: a place to gather media you have
collected (art, reference, memes, clips, downloads), organize it with your own tags and
collections, and browse, search and view it comfortably from a desktop and a phone.

It is the successor to wtag. Lessons carried over are in
[`../wtag-learnings.md`](../wtag-learnings.md); no wtag code or structure is reused.

## Shape

- **Server** (`hoard-server`): one Rust binary with an embedded database and a
  content-addressed file store on local disk. It runs bundled inside a desktop app, or
  on its own on an always-on machine.
- **Core** (`hoard-core`): a Rust library shared by every native client. It holds the API
  client, query editing and the view-model state. The API types and the query language
  are crates of their own, shared with the server ([core.md](core.md#workspace)).
- **GNOME app** (`hoard-gnome`): Rust, GTK4 and libadwaita, shipped as one Flatpak that
  also contains the server.
- **Android app**: Kotlin and Jetpack Compose over generated bindings to the core.
- **Windows app**: C# and WinUI 3 over generated bindings to the core, shipped as one
  package that also contains the server ([windows.md](windows.md)). Designed, not built.
- **Web client**: later. Passkey sign-in arrives with it.

Everything lives in one monorepo under MIT/Apache-2.0. Application ID: `dev.beaw.Hoard`.

## Who it is for

Built for the owner's setup first (Bazzite with GNOME, Android, Tailscale) and published
as open source as-is. The Windows app is for friends the owner gives Hoard to, who host
a library of their own or connect to the owner's
([decision 0084](../decisions/0084-hoard-gets-a-windows-client.md)); a friend's Windows
11 PC is a design constraint. Other people's deployment environments are not.
A handful of trusted users share one library. Sized for 100k to 1M items on one node.

Each client is a native interface over the one Rust core. Nothing in the design may
rule out a client for another platform; macOS and iOS are the ones named, and neither
is planned.

## In v1

- Images, animated images, video and audio, and nothing else: Hoard is a media tool, not
  a file manager. A file that is none of them is refused as an item, and may still be
  attached to one.
- A fixed set of formats that the server and every client show or play. A file the
  server can read but that is outside the set is converted into it when it is added, and
  the original is kept beside the conversion ([server.md](server.md#formats),
  [decision 0071](../decisions/0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)).
  Thumbnails are generated ahead of time too.
- Adding media graphically: desktop file picker, drag and drop, paste; Android share
  target and picker; add by direct URL.
- Tags in a tree, nestable ordered collections, smart collections, typed fields.
- A query language with AND, OR, NOT and grouping, typed as text with suggestions.
- Selection and bulk operations.
- Full-screen viewing and slideshows with optional soundtrack.
- Turning, flipping, straightening and cropping a picture, saved as a new default
  version.
- Invite-only users with three roles; devices paired by QR or one-time link.
- Export to a readable folder; import of a wtag library.

## Later, by design

Each of these has a seam but no implementation in v1.

- Web client with passkey sign-in.
- macOS and iOS clients.
- Public share links (needs the web client).
- Casting to a TV.
- Media analysis: near-duplicate detection, suggested tags, search by description. These
  become extra job types.
- Read-only offline pinning on the phone.
- A public-domain deployment with HTTPS in front.
- Packaging of the standalone server for an always-on machine. The binary runs on its
  own in v1; nothing installs it.

## Out of scope

- Metadata scraping from external databases.
- Automatic phone backup, timelines, faces, places.
- Live transcoding. A file is converted once, when it is added, never while it plays.
- Documents: PDF, comic archives, e-books. A later decision may turn them into the pages
  of an item.
- Watched folders. The server owns its store; files enter through the app.
- Offline editing with later sync.

## Build order

1. Server and core. Alongside them, the design of both apps: the interaction model
   they share, then each app's screens and flows
   ([decision 0016](../decisions/0016-app-design-before-app-code.md)).
2. Basic GNOME and Android apps, built to those designs: connect, browse and view.
3. GNOME app complete and polished. Alongside it, the Windows app's design and a basic
   Windows app, with the server running on Windows.
4. Android and Windows apps brought to full parity and polished.

Milestones and their slices are in [`../ROADMAP.md`](../ROADMAP.md).

## Glossary

Use these words, with these meanings, in code, API, UI and documents.

| Word | Meaning |
|---|---|
| **Library** | Everything one server holds: database, stored files, users and devices. |
| **Item** | The unit you browse, tag and search. One tile in a grid. Holds one or more files. |
| **Page** | One step in an item's ordered content. Most items have exactly one. |
| **Pending** | The state of a page added to an item that is ready, until its file is read, converted and thumbnailed: it is not among the item's pages yet. |
| **Reshape** | To change which pages an item has, or their order: ordering, adding pages, combining items into one, splitting pages out. |
| **Version** | One rendition of a page. A page has one default version and may have alternates, and an original. |
| **Format** | What a file is encoded as: its container and what is inside it (codec, profile, bit depth). |
| **Set** | The formats the server and every client show or play ([server.md](server.md#formats)). A format is **in the set**, **convertible** (the server reads it and converts it into the set), or neither (refused as an item). |
| **Conversion** | The file the server makes, in a format of the set, from a file outside it. It becomes the page's default version. |
| **Original** | A file as it was added, kept as a version of its own once the server has converted it. The viewer never shows it; the item's menu hands it to another app, and an export writes it. |
| **Attachment** | A supporting file on an item: subtitles, cover art, lyrics, notes, or any other file. |
| **Blob** | Stored bytes, identified by their hash. Versions and attachments point at blobs. |
| **Kind** | What an item fundamentally is: image, animation, video or audio. The apps' text calls audio a sound; the API and the query language say `audio`. |
| **Tag** | A named label in a tree. A tag implies all of its ancestors. |
| **Alias** | An alternate name that resolves to a tag. The apps' text calls it another name of the tag ("Other Names"). |
| **Collection** | A named, nestable group of items. A **regular** collection is hand-curated and ordered; a **smart** collection is a saved query. |
| **Slideshow** | Items played one after another by themselves. An unsaved one plays a place, a search or a selection at once; a **saved slideshow** is kept on purpose, in a flat list of its own, with its sources, layout, order, transition and soundtrack. It is the library's. |
| **Source** | What a slideshow, or one view of it, plays: All, the Inbox, a tag, a collection or a search, and for an unsaved slideshow a selection too. A saved slideshow keeps it as a reference, never as a list of items. |
| **Layout** | How a slideshow fills the screen: one view, or tiled views and overlay layers at half opacity, each view playing a source of its own. |
| **Layout** | How a slideshow's area is divided among its views: tiled views made by splitting a view in two, and overlays drawn over a view or over the whole at an opacity of their own. |
| **View** (of a slideshow) | One part of a layout, a tile or an overlay, playing a source of its own in its own order and time. A slideshow has one to eight. |
| **Slide** | What a slideshow shows at one time in a view: one page of an item. An item of several pages is as many slides. |
| **Soundtrack** | The sounds of one collection, regular or smart, played behind a slideshow in that collection's order. It ducks under a slide's own sound. |
| **Field** | A typed piece of metadata on an item, built in or user-defined. |
| **Inbox** | The state of an item nobody has triaged yet. |
| **Processing** | The state of a newly made item whose metadata, conversion and thumbnails the server has not finished with: it is in no place, search or count. |
| **Ready** | The state of every item that is not processing: it is in every place it belongs to. |
| **Place** | Somewhere in a library that has a grid of its own: All, the Inbox, the Trash, a collection, a tag, and the top level of collections. From M3 a saved slideshow's page is a place too, the one with no grid. |
| **Scope** | Where a search looks: one place and everything beneath it, or the whole library. |
| **Grid** | The items of one place or one search, as tiles, in one order. |
| **Viewer** | One item filling the window or screen, reached from a grid and stepping through that grid's items. |
| **Details** | What is known about an item, shown beside or over the viewer: title, description, tags, collections, fields, files. |
| **Trash** | Where deleted items wait until an admin deletes them for good, one at a time or by emptying it. |
| **Sensitive** | A flag on an item that hides it unless the user is allowed and has opted in on that device. |
| **User** | A person, with a role. |
| **Role** | Viewer, editor or admin: a bundle of capabilities. |
| **Capability** | Something an operation requires of whoever asks, such as `view` or `administer`. Operations check capabilities, never roles. |
| **Owner** | The user the server's own computer is trusted as, over the local socket. Always an admin; cannot be removed. |
| **Device** | One client installation belonging to a user. A paired device holds its own token; the **local device**, the owner's on the server's own computer, holds none. |
| **Principal** | Who a request is from: a user on one of their devices, decided once per request. |
| **Pairing code** | A single-use code, shown as a QR code or a link, that pairs a device. An **invite** is one kind; the other pairs another device to the user who made the code. |
| **Invite** | A pairing code that creates a user and pairs their first device. |
| **Sharing** | The switch that opens the server's network listener, so paired devices can reach the library. Not the public share links, which come later. |
| **Derivative** | A file made from a blob that can be deleted and made again: a thumbnail. A conversion is not one: it is a version, stored as a blob. |
| **Job** | A unit of background work on the server. |
| **Slice** | A unit of development work: one plan, one implementation, one review. See [`../../AGENTS.md`](../../AGENTS.md). |
| **Track** | Up to four slices worked in order by one session on one branch, landing as one pull request. |
