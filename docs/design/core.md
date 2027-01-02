# Shared core

`hoard-core` is the Rust library every native client is built on. The GNOME app links it
directly; the Android app calls it through generated Kotlin bindings.

## Workspace

| Crate | Role |
|---|---|
| `hoard-api` | Request and response types shared by server and core, the error shape, the API version, and the OpenAPI document generated from them ([server.md](server.md#http-api)) |
| `hoard-query` | Query language: lexer, parser, syntax tree |
| `hoard-core` | Client core: API client, view-models, bindings surface |
| `hoard-server` | The server |
| `hoard-pipe` | The local endpoint on Windows, for the server and the core: a named pipe's name, listening, opening and checks ([windows.md](windows.md#the-local-pipe)). Empty on other systems |
| `hoard-gnome` | The GNOME app |
| `hoard-import-wtag` | The wtag importer |
| `hoard-uniffi-bindgen` | UniFFI's binding generator, built from the same UniFFI version as `hoard-core`; the Android build runs it |
| `hoard-dev` | The developer command-line client: drives the core's API client against a server, over the local socket or as a paired device. Never shipped |
| `xtask` | Repository tasks: the check command, the Android build, string generation |

The Hoard crates live under `crates/` and `xtask` at the repository root. The Android
Gradle project sits beside the Cargo workspace in `android/`. Layout, the check command
and CI are described in [tooling.md](tooling.md).

## What lives in the core

The core is of medium thickness: it owns state that would otherwise be rewritten per
platform, and leaves rendering and navigation to each toolkit.

- The API client, speaking `hoard-api` types (`hoard_core::api`), and pairing from a
  link (`hoard_core::pairing`). They are Rust API: the GNOME app and the developer
  client call them directly, and Kotlin reaches the server only through view-models.
  `hoard-api` types do not cross the bindings: each view-model defines its own records
  for what its screen needs, converted in Rust (owner's choice, 2026-12-09, with
  `vm-libraries`). One method per operation of the
  OpenAPI document, the tus uploads included; the event stream
  is `ApiClient::events`, read by `hoard_core::events`; a test fails when the document
  disagrees with `api::OPERATIONS` and `api::NOT_HERE` (empty now; kept for an operation
  a later slice owns).
  Every request has a 30-second limit, or 3 seconds when it is part of
  [choosing an address](#addresses), and the `ApiClient` retries none (the `Uploader`
  retries as the tus client's bullet says), but for the one more send to a library whose
  address was [chosen again](#addresses). A client has one address, with a token or none,
  or is a paired library's, whose address and token are put on each request only as it is
  sent (`route::Route`). A success is decoded as the
  operation's type; any other status is `ClientError::Refused` with the body's
  `ErrorCode` and message, or `unknown` and no message, the status kept, when the body
  is not an `ApiError`; for `invalid_query` it also carries the body's `mistakes`, for
  `name_taken` of a move of collections the `collection` it was refused for, and for
  `name_taken` of a tag and `tags_in_use` a `TagRefusal`.
  `prove` (`POST /api/prove`) asks the server at the client's address for
  [the proof](auth.md#proving-the-library) of a device's library, and never sends a
  token, even from a client that holds one; `hoard-dev prove <device> <challenge>` prints
  the answer.
  `commit` (`POST /api/items`) takes a `CommitRequest` and answers what the server did
  with the uploads ([server.md](server.md#the-commit)); `hoard-dev commit <upload-id>...
  [--tag <id>]... [--tag-name <name>]... [--collection <id>]... [--time-zone <name>]`
  prints it (a tag by ID, or by name, made when missing: owner's choice, 2026-12-18,
  with `dev-client-hardening`); the
  request's optional `time_zone` is the client's IANA zone, in which the server reads a
  photo's zoneless date. `hoard-dev add <file>... [--tag <id>]... [--tag-name <name>]... [--collection <id>]...
  [--time-zone <name>]` uploads each file and commits it as an item of its own, and
  `hoard-dev fill <n> [--start <s>]` does the same with `n` generated pictures, each
  different (a 512 × 384 BMP written by hand, its colours and the number drawn on it
  from its index, which runs from `s`, 0 by default), printing `i/n` to stderr every
  100, to fill a library for measuring a grid and grow it in steps;
  `upload <file> [--resume <id>]`, `upload-options`, `upload-state <id>` and
  `upload-cancel <id>` are the tus calls and the uploader. `hoard-dev seed [--reset]`
  fills a development copy's library with generated media, tags and collections through
  these calls, and only over `--socket` inside a `hoard-devel` folder
  ([gnome.md](gnome.md#development-copy)).
  `processing_items` (`GET /api/items/processing`) answers how many items are still
  processing, hidden or not, and `hoard-dev processing` prints it. `hoard-dev item <id>`
  prints an item's record as the server sends it, so a converted file's original shows as
  the version with `original: true`, and a refused item's read as `ClientError`'s words:
  `refused with 410 (NotMedia): ...` or `(NotConvertible)`.
  `empty_trash` (`POST /api/trash/empty`) answers the `purge` job's ID, and `hoard-dev
  empty-trash` prints it. `delete_item` (`DELETE /api/items/{id}`) deletes for good one
  item that is in the Trash, one that is not being refused `not_trashed`, and `hoard-dev
  item-delete <id>` calls it. `delete_items` (`POST /api/trash/delete`) takes an
  `ItemsDeletion` and answers the job's ID as `empty_trash` does, and `hoard-dev
  trash-delete BODY` sends it. `change_items` (`PATCH /api/items`) takes a
  `SelectionChange`, a change of state, an edit or a filing, and `hoard-dev items-change BODY` sends
  it; `summarise_items` (`POST /api/items/summary`) takes a `SummaryRequest` and answers a
  `SelectionSummary`, and `hoard-dev items-summary BODY` prints it. The two media operations are not calls: `file_request` and
  `thumbnail_request` (`ThumbnailSize::Small` or `Large`, 256 or 512 pixels) build the
  `GET` request, with the `Authorization` header when the client holds a token, and send
  nothing, because the platform's image and video loaders fetch the bytes
  ([What stays out](#what-stays-out)). `hoard-dev file <item> <blob> [--thumbnail 256|512]
  [--range <a-b | a- | -n>] --output <path>` sends one itself, to look at what a server
  serves, and streams the body into the file, within a 30-second head limit and a
  45-second idle limit. `hoard-dev add` and `fill` stop at the first failure.
  `add_pages` (`POST /api/items/{id}/pages`) takes an `AddPages` and answers the pages' IDs
  in the order of the uploads, and `page_state` (`GET /api/items/{id}/pages/{page}`) says
  whether a page is pending or joined, a refused one being `ClientError::Refused` with its
  reason ([server.md](server.md#pages)). `hoard-dev add-pages <item> <file>... [--time-zone
  <name>]` uploads each file and adds them all in one request, and `hoard-dev page-state
  <item> <page>` prints the state.
  The calls of the organising endpoints (tags, collections, fields, an item's tags and
  fields, search) follow the same pattern: a tag's items and a collection's items are
  `tag_items` and `collection_items`, not places of `grid`, since a collection's items
  take `utc_offset` too. Those, `grid` and `search` take `sort` as the text
  `hoard_api::Sort` writes, and the developer client's `--sort` reads it with `Sort`'s
  parse before it is sent. `change_collection_items` answers the `CollectionItemsChanged`
  that `refile` of `change_items` undoes. The developer client has a command for each call; a change with many
  optional parts (`tag-change`, `collection-change`, `collections-move`,
  `tags-move`, `collection-items-change`, `items-change`, `items-summary`, `trash-delete`, `field-change`, `item-fields`) takes its body as JSON, and any command that fails with
  mistakes prints them. `item-tags` adds tags by ID with `--add <id>` and by name or
  alias with `--add-name <name>` (made when missing), so a tag named `1984` can be
  added; `commit` and `add` split `--tag` and `--tag-name` the same way. An answer
  holding a value this build does not know (an `Unknown` role, order or code) fails the
  command with "the answer holds a value this build does not know", exit 1, never a
  panic.
- Query editing: parsing, validation, autocomplete suggestions.
- View-models, with state owned outside the widgets. What each one holds is set by
  the interaction model every app shares
  ([interaction.md](interaction.md#what-each-screen-needs-from-the-core)):
  - the shell (the library's name, the user's capabilities, the Inbox's count, the
    top-level collections, the connection) and a grid (place, search and scope, order,
    ranges loaded, whether it may have changed; built for places and searches, `grid()`,
    `hoard_core::grid`);
  - the viewer and details (the current item of a grid, its files, tags and fields);
  - the upload list (built, `uploads()`);
  - the paired libraries and the active one, pairing, and sharing the bundled library.

  Edits to the item the viewer shows (its tags, title, description and field values) are
  built (`vm-item-editing`), as [Editing an item](#editing-an-item) designs them
  ([decision 0066](../decisions/0066-gnome-details-are-edited-in-m2.md)). Changing an
  item's state (the Inbox, the Trash) is built (`vm-item-states`, `vm-viewer-run`): [An
  item's state](#an-items-state)
  ([decision 0081](../decisions/0081-gnome-acts-on-the-inbox-and-the-trash-in-m2.md)). [A
  selection](#a-selection)'s set of items and
  its commands are built (`vm-selection`, `vm-selection-commands`);
  its edits, and [a slideshow](#a-slideshow)'s sequence and timing, designed and not built,
  are added in M3. Each comes after its design slice
  ([decision 0016](../decisions/0016-app-design-before-app-code.md)).
- The tus client the upload queue drives (`hoard_core::uploads`): bounded chunks,
  resuming. The five calls are `ApiClient::upload_options`, `create_upload` (answers the
  `UploadId` from `Location`), `upload_state` (HEAD: offset and length), `upload_bytes`
  (PATCH, `application/offset+octet-stream`, answers the new offset) and
  `terminate_upload`; each sends `Tus-Resumable: 1.0.0`, and a success that lacks a
  header it needs is `ClientError::Protocol`. `Upload-Metadata` is `filename` and
  `filetype`, each base64 of its UTF-8, left out when unknown; the developer client
  sends no `filetype`, since the server falls back on the file name's extension. The
  `Uploader` takes an `UploadSource` (`length`, `read(offset, max)`; `FileSource` is a
  file, whose length and modification time are noted when it is opened and checked on
  the open file before each chunk, so a file rewritten during its upload, at the same
  length or not, fails the read: owner's choice, 2026-12-18, with `uploads-hardening`,
  over holding one open handle) and has `create` and `send`; `send` starts by asking the server's offset, so it
  starts and resumes alike, reports `Progress` and ends with `UploadError`: `Source`
  (unreadable, or not the length the upload was made for), `Gone` (404 or 410 from
  `send`; `create` ends on them as `Ended`),
  `GaveUp` (the last failure that may pass) or `Ended` (any other). Dropping the
  future stops it and leaves the upload on the server, which deletes it 24 hours after
  its last bytes; `terminate_upload` is for the caller to use. Each PATCH carries
  at most 4 MiB, under the core's usual 30-second limit (owner's choice, 2026-12-09,
  with `core-uploads`). A failure that may pass (no connection, a time limit, a lost
  connection, a cancelled one, a 5xx, a 408 or 429 (owner's choice, 2026-12-18, with
  `uploads-hardening`), `offset_mismatch`) is followed by a wait of 1 second doubling to
  30, each within ±20 %, then by asking the server's offset and sending on from it
  (`hoard-dev upload` and `add` print the upload's ID to stderr when it is made, so
  `--resume` has it after a failure; `add` prints each commit as it is made); five such failures in a row give up, and a try that moved the server's offset resets
  the count. An upload that gave up resumes from the server's offset when it is sent
  again (owner's choice, 2026-12-09, with `core-uploads`). The count of failures
  starts at zero and resets whenever the server's offset is larger than at the last
  reset, an accepted PATCH or a HEAD after a fault that shows bytes arrived; the wait
  starts over with it. The offset query is itself a try. `create` retries the same way.
  `UploadSettings` are clamped as the event stream's are: a chunk of at least one byte,
  at least one try, a first wait of at least 10 ms, the longest at least the first and
  neither more than one hour. `Upload-Offset` and `Upload-Length` are digits only, as
  the server reads them; anything else is `ClientError::Protocol`. `hoard-dev upload`
  and `add` print a file's progress at most once a second, and its last line (owner's
  choice, 2026-12-18, with `uploads-hardening`).
  The wait's jitter is `crate::backoff`, shared with the event stream.
- Consumption of the server's event stream (`hoard_core::events`), turned into
  view-model updates by the view-models.

### Editing an item

Designed for both apps by `design-gnome-editing`
([interaction.md](interaction.md#editing-in-the-details),
[decision 0076](../decisions/0076-the-gnome-details-pane-while-it-is-edited.md)) and
built by `vm-item-editing`; what was built is described beside the viewer under
[Bindings](#bindings), and this section keeps the rules. GNOME's details pane is its first user
([gnome-screens.md](gnome-screens.md#editing-the-details)). Android's details, designed
in M4, are to need nothing more of the core. The server is used as it is,
`PATCH /api/items/{id}/tags`, `PATCH /api/items/{id}/fields`, `PATCH
/api/collections/{id}/items` ([Collections](#collections))
([server.md](server.md#fields)), which takes the source as any text.

**The commands** are the `ItemViewer`'s, async and answering a typed error as the
shell's `make_collection` does. Each names the item it edits by its id, the string
`ViewerItem::id` gives (an item's id is a UUID; text that is no id answers `Gone`), and
answers once the library has.

```rust
#[uniffi::export]
impl ItemViewer {
    /// Adds a tag: one there is, or by a name, which is the tag of that name or alias
    /// and is made when there is none.
    pub async fn add_tag(&self, item: String, tag: TagToAdd) -> Result<(), EditError>;
    pub async fn remove_tag(&self, item: String, tag: i64) -> Result<(), EditError>;
    /// Sets a field by its key: `title`, `description`, a built-in field a person sets
    /// (`rating`, `artist`, `album`, `source`, `date`) or a custom field.
    pub async fn set_field(&self, item: String, key: String, value: DetailsValue)
        -> Result<(), EditError>;
    pub async fn clear_field(&self, item: String, key: String) -> Result<(), EditError>;
    /// Files the item in a regular collection, or takes it out ([Collections](#collections)).
    pub async fn file(&self, item: String, collection: i64) -> Result<(), EditError>;
    pub async fn unfile(&self, item: String, collection: i64) -> Result<(), EditError>;
}

#[derive(uniffi::Error)]
pub enum EditError {
    /// The core has no library to ask, as for `make_collection`.
    NoLibrary,
    /// The core's own check refused the value; nothing was sent.
    NotValid { problem: ValueProblem },
    /// A 403: the role may not edit items, or may not make the tag named.
    NotAllowed,
    /// A 404: the item is no more, or is not seen.
    Gone,
    /// A 400 though the check passed: a tag, a field or a choice that is no more.
    Refused { detail: String },
    /// May pass: no connection, a time limit, a lost connection, a 5xx.
    NoAnswer { detail: String },
    /// Of an edit over a selection alone, as `StateError` has them.
    TooMany,
    ResultChanged,
    /// Anything else: an answer that cannot be read, a status not named above.
    Failed { detail: String },
}

#[derive(uniffi::Enum)]
pub enum ValueProblem {
    /// A tag's name that is blank.
    Empty,
    /// A web address over 2048 characters. A tag's name too long is the library's to
    /// refuse: `Refused`.
    TooLong,
    /// In a tag's name.
    ControlCharacter,
    NotAWebAddress,
    /// Not finite.
    NotANumber,
    /// A rating outside 1 to 5.
    OutOfRange,
    /// Not a value of the field's type, a choice the field does not have, or a key
    /// that is no field that can be edited.
    WrongType,
}
```

- `TagToAdd` is the upload list's: `Existing { id }`, or `New { name }`.
- A value is the `DetailsValue` of the field's type: `Text`, `Url`, `Number`, `Rating`,
  `Date`, `YesNo` or `Choice`. Text and a web address are sent without the space
  before and after them, and one that is blank then clears the field, as `clear_field`
  does.
- **A web address with its scheme left off** is one all the same. Text that has no
  whitespace and no `://`, and whose start, up to the first `/`, `:`, `?` or `#`, is a
  host's name (letters, digits, hyphens and dots, with a dot in it and two letters or
  more after its last dot), is that address with `https://` before it. A `Url` set so
  is sent with the scheme added; any other `Url` must be absolute by the server's rule
  ([data-model.md](data-model.md#fields)) or is `NotAWebAddress`.
- **The source is text** ([decision 0077](../decisions/0077-an-items-source-is-any-text.md)): its
  kind is `Text`, and `set_field` takes any text for it.
- An app offers Try Again for `NoAnswer` and `Failed`, and for no other.

**What the state gives for it.**

- `ShellState::abilities` has `edit` (change an item's tags and fields:
  `edit_items`) and `make_tags` (`create_tags_and_collections`). They follow a
  `me_changed` as the others do. Each is the capability of an ability there already
  is, `add` and `make_collection`; they are named apart because a screen asks what it
  means to do, and the capabilities may part later.
- `Details::fields` lists every field, not only those the item has a value for:

  ```rust
  pub struct DetailsField {
      pub key: String,
      /// A custom field's name; `None` for a built-in key, which the app names.
      pub name: Option<String>,
      pub kind: FieldKind,
      /// `None` when the item has no value for the field.
      pub value: Option<DetailsValue>,
      /// Whether `set_field` and `clear_field` take it.
      pub editable: bool,
      /// A choice field's choices by name, in the field's order; empty otherwise.
      pub choices: Vec<String>,
      /// The address the value opens, when it is a web address: for `source` and for
      /// a field of kind `Url`.
      pub link: Option<String>,
  }

  pub enum FieldKind { Text, Url, Number, Rating, Date, YesNo, Choice, Moment }
  ```

  `link` is the value itself when it is an `http` or `https` address, and the value
  with `https://` before it when it is an address with its scheme left off, by the rule
  above; any other value has none. Both apps open a field by its `link` and by nothing
  else, so a source such as "Scanned artwork" is plain text in both.

  The order is `rating`, `artist`, `album`, `source`, `date`, then the custom fields as
  `GET /api/fields` orders them (by name), then `added` and `changed`. `editable` is
  true for the first five and for a custom field whose definition the viewer has read;
  it is false for `added` and `changed`, and for a custom value typed from its JSON
  because the fields could not be read (which is listed only where the item has it).
  A field of a type this build does not know is left out, as its value is today. It
  does not say what the user's role allows: the abilities do.
- GNOME's editing form has a row for every field, set or not. Its read-only form and
  Android's details leave out a field whose `value` is `None`.
- The title and the description stay `Details::title` and `description`, edited by the
  keys `title` and `description`. `ViewerItem::title` follows the title.
- The custom fields are read once per viewer, again at a `fields_changed` and a
  `reset`, again when an item has a value for a key they lack, and, while the last
  read of them failed, with each read of an item.

**The rules.**

1. **Named by its item.** A command names the item it edits by id, and an app gives
   the id of `ViewerState::item`. It cannot be "the item shown": a UniFFI future runs
   when it is first polled, which may be after a step the app made in the same
   handler, and the edit would land on the next item. While the state has no item (a
   step whose tile is not read yet) an app has no id and offers no edit. The viewer
   does not check that it has shown the item named.
2. **Taken at its first poll, and the core's from then.** An edit is taken, and has
   its place in the order, when its command's future is first polled. From then it is
   a task of the core's own: dropping the future (a coroutine scope cancelled, a
   window closed) stops waiting for the answer and does not stop the edit. In this the
   commands differ from `make_collection`, whose work ends with its future.
   Should the task that sends an item's edits panic, those not yet answered answer
   `Failed`, as failures (rule 8), and a later one is sent as usual. So does an edit
   that waited for a command over a selection whose task panicked, and it is not sent.
3. **Checked first.** A value the server would refuse for its form is refused here as
   `NotValid`, by the server's own rules ([data-model.md](data-model.md#fields)), and
   nothing is sent. The type and the choices are those of the custom fields the viewer
   has read. The length of a tag's name is left to the server, which counts it in NFC:
   a name too long is sent and answers `Refused`.
4. **Shown at once.** A field set or cleared and a tag removed change `Details` when
   the edit is taken, where the state shows its item, before anything is sent. A tag
   added does not: it shows with the first read that has it, which may land once the
   library has made the change, and at the latest with the read that follows its
   answer, when it is known which tag a name was.
5. **In order.** Edits to one item are sent one at a time, in the order they were
   taken, each as one request with one change. Edits to different items do not wait
   for each other, nor for a change of an item's state. Each has its place in the
   library's order of commands ([An item's state](#an-items-state), rule 3), so it
   waits for the commands over a selection taken before it, and they for it.
6. **Read again.** When an edit is answered and the state shows its item, the item is
   read again, whatever the answer, and after a `Refused` the custom fields too. The
   answer to a read begun before an edit was answered is dropped, as an earlier read's
   already is.
7. **An edit not yet answered holds its part.** A part is the title, the description,
   one field or one tag. The viewer keeps the edits not yet answered by item, and no
   read changes the part of one: not the read after another edit's answer, not a read
   for another device's change, and not the read made when the viewer steps back to
   the item.
8. **A failure puts back** what the last read gave for the part, and the command
   answers why. Nothing is tried again by the core.
9. **Carried through.** A step to another item, and dropping the viewer, cancel no
   edit: it is sent, or goes on being sent, and its command answers. Its answer then
   changes nothing in a state that shows another item.
10. **Nothing is kept.** An edit lives in memory until it is answered. There is no
    queue for a library that cannot be reached.

**The grid under the viewer.** A notice of this device's own change reloads a grid at
once, which would move the tiles under an open viewer, and setting `may_have_changed`
instead would show the pill after every tag. So with a viewer open, a notice from this
device is met as another device's is. The pages of
the loaded items it names are read again in place, an item found gone keeps its place
([A grid under an open viewer](#an-items-state)), and `may_have_changed` is set only when
an item moved or one named is not loaded. A `tags_changed` of this device's own, which a tag made by typing sends and
which names no item, is left alone while a viewer is open: a new tag at the root
changes no item but the one whose own notice says so.

**In the developer client** (owner's choice, 2026-12-18, with `vm-item-editing`):
`hoard-dev details <item>` prints every field as the viewer lists it, with its kind,
whether it can be edited, its choices and its link; `hoard-dev edit <item> add-tag
<id or name> | remove-tag <id> | set <key> <value> | clear <key>` runs the core's own
check of the value and sends the one-change request the viewer sends, printing the
`EditError` when it fails. The listing, the check and the request are functions of
`hoard_core::viewer` that the viewer and the developer client share; the developer
client opens no viewer.

**What stays in the app:** the text being typed; text that was not saved, with its
mark; the mark for a value that changed elsewhere, which the app finds by comparing the
value a row began from with the state's; the messages; how long a save may take before
a spinner shows; and the count of its commands not yet answered, which is what quitting
waits for.

### An item's state

Designed for both apps by `design-gnome-trash-inbox`
([interaction.md](interaction.md#acting-on-an-items-state),
[decision 0083](../decisions/0083-how-the-gnome-app-acts-on-one-items-state.md)), and
built by `vm-item-states` and, for the grids, `vm-viewer-run`: all of it is as the code
has it. GNOME is its first user
([gnome-screens.md](gnome-screens.md#an-items-state)). Android's screens, designed in
M4, are to need nothing changed here, only added. M3's [selection](#a-selection) made the
queue of commands the library's (rule 3) and added sensitive items. The server is used
as it is: `PATCH /api/items/{id}`, `DELETE /api/items/{id}`, `POST /api/trash/empty` and
the `purge` job's events ([server.md](server.md#trash)).

**The commands** are the `ShellModel`'s (their error and their queue in
`hoard_core`'s `states`, shared by every view-model), since they are true of the library and not of
a screen: a tile's menu has no viewer, and a selection will have neither. They are
async and answer a typed error, as the viewer's edits do. Each names its item by id, the
string `ViewerItem::id` and a tile give (text that is no id answers `Gone`), acts in the
active library, and answers once the library has.

```rust
#[uniffi::export]
impl ShellModel {
    pub async fn move_to_trash(&self, item: String) -> Result<(), StateError>;
    /// Out of the Trash, back to where it was.
    pub async fn restore(&self, item: String) -> Result<(), StateError>;
    /// Out of the Inbox.
    pub async fn mark_triaged(&self, item: String) -> Result<(), StateError>;
    /// Back into the Inbox: the undo of `mark_triaged`, which an app offers nowhere else
    /// in M2.
    pub async fn return_to_inbox(&self, item: String) -> Result<(), StateError>;
    /// Deletes for good an item that is in the Trash, with the files nothing else uses.
    pub async fn delete_for_good(&self, item: String) -> Result<(), StateError>;
    /// Asks the library to empty the Trash. Answers when the library has taken the
    /// request, not when the Trash is empty: `ShellState::emptying` follows the work.
    pub async fn empty_trash(&self) -> Result<(), StateError>;
}

#[derive(uniffi::Error)]
pub enum StateError {
    /// The core has no library to ask, or keeps no token for the one it has.
    NoLibrary,
    /// A 403: the role may not triage, or may not delete for good.
    NotAllowed,
    /// A 404: the item is no more, or is not seen.
    Gone,
    /// `not_trashed`: `delete_for_good` of an item that is not in the Trash.
    NotInTrash,
    /// May pass: no connection, a time limit, a lost connection, a 5xx.
    NoAnswer { detail: String },
    /// Anything else.
    Failed { detail: String },
}
```

- Each is one request: `PATCH /api/items/{id}` with `trashed: true`, `trashed: false`,
  `inbox: false` or `inbox: true`; `DELETE /api/items/{id}`; `POST /api/trash/empty`.
  The core checks nothing first. The library changes nothing for an item already in
  the state asked for, and the command answers well.
- An app offers Try Again for `NoAnswer` and `Failed`, and for no other.
- The commands over several items, and `set_sensitive` of one, are in
  [A selection](#a-selection), "The commands". `StateError` has two cases more for them.

**What the state gives for it.**

- `ShellState::abilities` has `triage` (mark triaged, move to the Trash, restore:
  `triage`) and `delete_for_good` (delete one trashed item, empty the Trash:
  `empty_trash`). `see_trash` stays, and is the capability `triage` too: they are named
  apart because a screen asks what it means to do. Both follow a `me_changed`.
- `ShellState::emptying` says whether the Trash is being emptied:

  ```rust
  pub enum TrashEmptying {
      No,
      /// `total` is `None` until the library has counted. Both count only what every
      /// user may know of ([server.md](server.md#jobs)), so they can be fewer than the
      /// Trash's grid holds.
      Running { done: u64, total: Option<u64> },
      /// The last emptying gave up before it was done.
      Failed,
  }
  ```

- `ViewerItem` has `in_inbox` and `trashed`, each `None` from the grid's tile and
  until the item is read, then what the library holds. They follow every read of the
  item, so a change of state made anywhere shows in them.
- `ViewerStatus` has `Trashed`: the item is read, is in the Trash, and the viewer's
  grid is not the Trash. `Gone` is a 404, or a grid with no item left. Only someone who may
  triage meets it, since for anyone else the library answers a 404 for a trashed item.
  In it `item` keeps its id and title and has no file, and `details` are `None`. A
  notice naming the item reads it again, as for `Gone`, and the viewer is `Ready` once
  it is out of the Trash. GNOME draws its page In the Trash; until Android's own slice in
  M4 draws it, Android shows `Trashed` as it shows `Gone`.

**The rules.**

1. **Named by its item**, for the reason an edit is
   ([Editing an item](#editing-an-item), rule 1): a command's future may first be
   polled after the app has stepped.
2. **Taken at its first poll, and the core's from then.** Dropping the future stops
   waiting for the answer and does not stop the command. A step, a dropped viewer and
   a dropped grid cancel nothing. Should the task that sends a command panic, it and
   those that waited for it answer `Failed`, the grids and viewers are told so (of one
   over a selection as of an edit that may have been made), and a later one is sent as
   usual.
3. **In order.** Each library has one queue of commands, in the order taken. One on an
   item is sent when no unanswered command before it is on the same item or over a
   selection, and one over a selection when none is before it; so an undo is sent after
   what it undoes, and commands on two items do not wait for each other. A command on one
   item does not wait for an item's edits, which change other parts of it; one over a
   selection does, and they for it. `empty_trash` and `show_sensitive` wait for nothing.
4. **Nothing is shown before the answer by the core.** The state changes with the
   reads that follow: an app that wants the item to look gone at once (GNOME dims a
   tile, and steps the viewer) does that itself, and undoes it when the command fails.
5. **The item is read again** when its command is answered and a viewer's state shows
   it, whatever the answer.
6. **Nothing is tried again and nothing is kept.** A command lives in memory until it
   is answered.

**The grids, with no viewer open.** The library's notice of the change carries this
device, so each grid it touches reloads at once, keeping what is on screen in place
([Bindings](#bindings), "What may have changed"). The tile is gone with that reload.
A device that does not see sensitive items is not shown one, so marking an item sensitive
there takes it out of every grid. Whether this device sees them is kept in memory for each
library from every read of `GET /api/me`; until one has answered, it is taken not to.
The library sends no notice when it changed nothing, the item being already in the
state asked for, nor when the item is gone, so the notice is not all a grid goes by:
when a command is answered well or with `Gone`, each grid of that library with no
viewer open that still holds the item, loaded, in a place the command takes it out
of, reloads the same way. A well answer for an item not loaded in the grid's
generation, while its first reads are out, makes one more reload wait for them, with a
viewer open too: they may be from before the change. For the same reason a well answer
while a search's first read is out has the search read again once it is installed.

**A grid under an open viewer** does not reload, so that the run being gone through
does not move (owner, 2026-12-23). It must still read on correctly: the library's
snapshot does not hold positions still when an item leaves a place
([server.md](server.md#grids)), so a range read later at the run's own offset would
start one item late for each item that left before it. So:

- **The core tells its grids what it did.** When a command is answered well, every grid
  of that library with a viewer open learns the item and the change, in the core, not
  from the notice (`states::Observer`: `taken` before the command can be sent,
  `answered` before its future is; `grid::departed` has the rules). A grid is told
  before the viewers over it, so when a command's future answers, `tile_after` is right.
  A grid that holds the item, loaded, and that the item leaves by the
  change, keeps it as **departed**. An item leaves: every grid but the Trash's when it
  is moved to the Trash; the Trash's grid when it is restored or deleted; the Inbox's
  grid, and a search of the Inbox in the scope of the Inbox, when it is marked triaged;
  and every grid when it is marked sensitive on a device that does not see such items.
- **Any other change is found out from the page.** A notice under an open viewer, of
  another device's change, of one of this device's over a selection, or of one whose
  effect on the place the core
  cannot tell (a tag removed, an item marked triaged in a search for `is:inbox`), has the
  pages of the loaded items it names read again, one at a time and the lowest first, so
  that each is asked for at an offset that counts what was found before it. The items
  the page lacks have left, and are departed too, when a notice named each of them, the
  others are there in their order, followed only by items the page did not hold, and the
  total is lower than the expected by as many or more. No page is judged by an answer
  that a page still to be read again may explain: one that comes while a lower page waits
  is asked for again in its turn, and one that tells of no such item, but has an
  unexpected total or other items, is asked for again once no other page waits, unless
  `may_have_changed` is set already. When something is lacking, moved or added in any other way, or the read fails,
  the page stays as it was and `may_have_changed` is set, as it is at once for an item
  named that is not loaded.
- **An item found gone** differs from one a command took out in one thing: which change
  brings it back is not known. A notice that names it, or a command on it answered well,
  has its page read again, and it is departed no more when the page holds it. While a
  command on it is out it may be back.
- **Pages read before the notice** of a change came may be laid off their places. A page
  not held that answers with an unexpected total while others are to be read again is not
  kept, and is asked for once those are; one that failed holds back none. One kept with an unexpected total, which sets
  `may_have_changed`, or whose total a command out or a return not found yet may have hidden
  a change in, is read again at the next departure or return.
- **A departed item keeps its position and its tile**, and the grid's count stays. The
  viewer steps onto it as onto any position and reads it: an item in the Trash is
  `Trashed`, one deleted `Gone`, one triaged or restored `Ready`.
- **Ranges read from then on are asked for at the position less the departed items
  before it**, and laid at the positions of the run, around the departed ones. The
  total the library answers is held against the count less the departed. A page that
  holds departed items and is read again (a change from elsewhere, or after the cache
  dropped it) keeps them where they are. A page with an item whose command is not
  answered, or that a notice named and that is not read again yet, is not dropped from
  the cache.
- **A range that may hold a change not answered yet is dropped**, and asked for again
  after the next answer to any command: the library may have made the change, and the
  items would be laid one place off. It is one whose total is not the expected one
  while a command is out that would take out an item loaded or bring back one departed
  (owner, 2026-12-23), and any while a command of each of the two kinds is out, or one
  that takes out while a notice may have told of a return, since the two changes hide
  each other in the total. On a poor connection such a page stays `Waiting`, or as it
  was, until the command is answered: 30 seconds at most once it is sent, and longer for one
  that waits behind others, such as a change over a selection whose ranges are being read.
- **An undo takes the item out of the departed**: `restore` or `return_to_inbox`
  answered well for a departed item of a grid that it would come back into. A departed
  item's state follows every command answered well, and it comes back only when it
  belongs again: in the Inbox, one marked triaged and then trashed does not by
  `restore` alone. Nothing comes back into the Trash's grid, where an item trashed
  again is newer than the snapshot, nor does a deleted item anywhere. The item
  is taken to be where it was, which is so in every order but Changed (below). Its
  page, if read in this generation, is read again in place, which sets `may_have_changed`
  when it did not come back there.
- **The library's notice of the command** comes on the stream, and may come before the
  command's answer. Of one that carries this device, a grid under an open viewer leaves
  alone the items departed, once for each command answered well whose notice had not come,
  those, loaded, that a command not yet answered would take
  out, and those of a page not read again yet with any command not yet answered; it meets
  the notice for the others, if any, as another device's. When the command whose notice
  was left alone then fails, or does not take the item out, the notice is met at the
  answer.
- **A range asked for before a departure or a return was recorded and answered after
  it** is dropped and asked for again at once. A read that failed is met as a failure
  whenever it was asked for.
- **A reload in the same order keeps the departed** while a viewer is open, whoever asked
  for it: the app, or the core for a change it could not place
  ([decision 0091](../decisions/0091-a-reload-under-a-viewer-keeps-the-departed.md)). They
  stay at their positions, the count is what the new reads say and the departed, and
  `position` and what a step shows stay as they were. An item loaded whose page is not
  read again yet departs, at a command's answer, from the position it was held at, as any
  other. The first read of the items is dropped, and asked for again after the next answer
  to any command, while a command is out that would take out an item loaded or bring back
  one departed: no total is known to hold it against, and the old tiles stay meanwhile.
  Should another device have shortened the list so far that a departed item would lie past
  its end, it moves up to the end. A departed item that an answer holds is departed no
  more, and the pages from its position on are read again, having perhaps been asked for
  one place off; one trashed again, in the Trash's grid, is so from the reload on.
- **A new order and a new search forget the departed**, as does the end of a search and a
  refused order: the run is another one, and the viewer keeps its position in it.
- **A stray** is an item with a command not yet answered that the grid held in another
  run: one from before a new order or search, or before a reload with no viewer open.
  Whether the new reads count it is not known, nor where it is. While it is not loaded,
  its command counts as one that may change the total, and the notice of it is left alone.
  Its answer, well, where the change takes the item out or brings it in, reloads the grid
  once the first reads have landed, which under a viewer opened meanwhile closes the run
  up by that item. Loaded before the
  answer, it departs as any other. An item the grid never held reloads nothing. The late
  notice of a command answered well, for an item the grid had accounted for and does not
  hold, is left alone too: one notice for each such command, unless one came before its
  answer. Any further notice of the item is met, and so is any of an item held, read again
  yet or not. A command that changed nothing sends no notice, so the next one of an item
  not held, whatever it is of, is taken for its.
- **A departed item whose command got no answer** (`NoAnswer`) is uncertain, since the
  library may have brought it back: its next notice is met as another device's, unless a
  command answered well came first.
- **When the last viewer of the grid is dropped**, a grid with departed items forgets
  them, positions and count becoming what the library holds, and reloads at once,
  keeping what is shown, moved up, until the new tiles answer, as for any change of this
  device's own.
  `may_have_changed` is not set for them, so no pill shows.
- **`ViewerState::tile`** is as it was: the tile the grid holds for the item while the
  viewer is open, departed items included, as `position` and `count` are, so the
  difference of `tile` and `position` stays what an app may rely on today (Android
  finds a neighbour's tile by it).
- **`ViewerState` has `tile_after: Option<u64>`**: the tile the grid will hold for
  the item once its last viewer is dropped, counting no departed item before it. For
  an item that is itself departed it is the tile that takes its position, or the last
  tile when it was the last. `None` when the grid will hold no item, for a viewer of
  one item, and until the counts are known. An app that leaves the viewer scrolls to
  it and puts its
  focus there.
- **What is not followed.** A change to an item the grid has not loaded, whose place it
  does not know. An item that moves or arrives: in a grid ordered
  by Changed every change of state, an undo included, takes the item to an end of the
  order ([data-model.md](data-model.md#state)); an undo may put an item back into
  a grid that does not hold it as departed, its viewer having been opened since; an item
  trashed again comes first in the Trash's grid once that is reloaded, which moves those
  before its old place down by one; and a command still out when the last viewer closes,
  or the grid reloads without one, closes up the run of a viewer opened before the grid
  has caught up. An item that departed, and is back after a reload closed up others
  before it: it had kept its position, not its neighbours. Two changes that hide each
  other in the total, such as an item brought back and another taken out before the notice
  of either is met. The
  grid `may_have_changed`, where it can tell, and ranges read afterwards under the viewer
  may be shifted. Until the notice of a change comes and its page has answered, a step
  onto a page read meanwhile may show the item after, and a page's first items, named by
  another notice, may be taken for gone where a lower item left.

**Emptying.** `ShellState::emptying` is made from the `job` events of kind `purge` on
the shell's stream, whichever device asked for the emptying:

- `started` makes it `Running` with nothing done, and `progress` gives `done` and
  `total`. `retrying` and `requeued` leave it `Running` as it was. Any of them makes a
  job not known before known, and the state `Running` if it was not.
- `succeeded` makes it `No`, unless another `purge` job is known and not ended: it is
  then `Running` with nothing done and no total, since the figures were the ended
  job's.
  `failed` makes it `Failed`, of a job not known before too. That stays until the
  library or the stream says more: any event of another emptying but a happening this
  build does not know, an answer of `empty_trash()`, a change of the active library, a
  reset or a new connection. So with another job known, `started`, `progress`,
  `retrying` and `requeued` of it make the state `Running`, and its `succeeded` makes it
  `No`, since that emptying took everything trashed before it, or `Running` with a third
  known.
- A happening this build does not know changes nothing.
- `empty_trash()` answered well makes it `Running` at once, from the job the library
  answered, so nothing waits for `started`. The answer may come after the job's own
  events: one whose job has already ended, or that was asked for before the latest
  connection, reset or change of library, changes nothing.
- The events are followed only while a listener watches the shell. With none,
  `empty_trash()` answered well leaves it `Running` until the next watch connects.
- A `reset` and a new connection make it `No`: an emptying still under way says so
  with its next event.
- The Trash's grid follows the batches by their notices, and reads itself again when the
  job ends ([A selection](#a-selection), "The commands"), since a batch of items this device
  does not see sends it none. Each notice carries the device that
  asked, whose grid reloads in place, and others' grids read `may_have_changed`.
  Under an open viewer the asking device's grid meets it as another's too, as it
  meets any notice it has not accounted for: the loaded items it names are found gone
  and keep their places, and for the others it reads `may_have_changed`.
- A library stopped while it empties takes the job up again when it next starts
  ([server.md](server.md#jobs)), and says so with `started`.

**In the developer client:** `hoard-dev` has a command for each call: `item-change`,
`item-delete` and `empty-trash`.

**What stays in the app:** the dimmed tile; stepping the viewer after a command; the
toasts, their Undo and which toast is the latest; the two questions before a delete;
and the count of commands not yet answered, which quitting waits for with the edits'.

### A selection

Designed for every app by `design-gnome-selection` on 2026-12-28
([interaction.md](interaction.md#a-selection), decisions
[0108](../decisions/0108-a-selection-is-made-of-items.md),
[0109](../decisions/0109-the-cores-grid-holds-the-selection.md) and
[0111](../decisions/0111-the-library-answers-what-it-changed-and-undo-reverses-exactly-that.md)),
and built: the selection itself (`vm-selection`, `hoard_core::grid::selection`), "The
commands" (`vm-selection-commands`, `hoard_core::shell`, `hoard_core::states`) and "Edits
over a selection" (`vm-selection-edits`, `hoard_core::grid::summary`, `hoard_core::shell`)
are as the code has them. GNOME is the first user
([gnome-screens.md](gnome-screens.md#selecting)). What it asks of the library is in
[server.md](server.md#many-items-at-once).

**The selection is the grid's.** A `GridModel` holds at most one, for the place or the
search it shows.

```rust
pub struct GridState {
    // …
    /// `None` while nothing is being selected. `Some` with a count of 0 is the mode
    /// begun with nothing selected yet.
    pub selection: Option<SelectionState>,
    /// In the Trash, for someone who may empty it: it holds items hidden from them.
    pub unseen: bool,
}

pub struct SelectionState {
    /// What is selected, which `count` counts. `Nothing` while the count is 0.
    pub holds: Selecting,
    /// The collections picked; or the items picked; or, with `everything`, the grid's
    /// count less those taken out.
    pub count: u64,
    /// Everything in the result is selected, less what was taken out again.
    pub everything: bool,
    /// The items of a range made over tiles that are not loaded are still being read; or,
    /// of collections, the place's children are, which show whether each is still there.
    pub reading: bool,
    /// A range could not be read as the person made it, and was given up (rule 3), or a
    /// collection selected was not found again. True until the next call that changes the
    /// selection.
    pub range_lost: bool,
    /// What acting on a selection of this size takes.
    pub size: SelectionSize,
    /// Whether the selected items are sensitive, as far as the grid knows.
    pub sensitive: SelectedSensitive,
    /// Rises with every change of what is selected: a list asks `selected_in` again.
    pub version: u64,
}

pub enum SelectionSize {
    /// The library answers the items it changed, so the change can be undone.
    Fits,
    /// "Everything", of more items than a request can name: it can be changed, and
    /// cannot be undone. An app asks first.
    BeyondUndo,
    /// A set of more IDs than a request can name: it cannot be acted on.
    TooMany,
}

pub enum SelectedSensitive {
    None,
    All,
    /// Some are and some are not, or the grid does not know every item.
    SomeOrUnknown,
}

pub struct GridItem {
    // …
    /// Only someone who sees sensitive items is ever given a sensitive one.
    pub sensitive: bool,
}

#[uniffi::export]
impl GridModel {
    /// Begins selecting, with nothing selected. Changes nothing while a selection is.
    pub fn begin_selecting(&self);
    /// Ends it, and forgets what was selected.
    pub fn end_selecting(&self);
    /// Selects the tiles from `first` to `last`, or takes them out, beginning a
    /// selection if there is none. Positions are the grid's own; folder tiles among
    /// them are passed over.
    pub fn select(&self, first: u64, last: u64, selected: bool);
    /// Selects the tile if it is not selected, and takes it out if it is. Taking out the
    /// last one ends the selection.
    pub fn toggle(&self, position: u64);
    /// Selects everything in the result, or every collection among the children
    /// ("A selection of collections", below).
    pub fn select_all(&self);
    /// The selected positions among `count` from `first`, as runs in order.
    pub fn selected_in(&self, first: u64, count: u64) -> Vec<Run>;
    /// The selection as it stands, to act on. `None` with nothing selected.
    pub fn selected(&self) -> Option<Arc<Selected>>;
}

pub struct Run { pub first: u64, pub count: u64 }

/// What a selection named when it was taken. It does not change with the grid.
#[derive(uniffi::Object)]
pub struct Selected { /* … */ }

#[uniffi::export]
impl Selected {
    pub fn count(&self) -> u64;
    /// Whether it names this item, as far as is known: an app dims the tiles on screen.
    pub fn holds(&self, item: String) -> bool;
}
```

**How it is held.**

1. **As items**, or in their place as collections, which [A selection of
   collections](#collections) says; these rules are of items. Either a set of item IDs, or
   "everything" with a set of IDs taken out. Positions are how an app says what a person
   pointed at; nothing is kept as a position but a range whose items are not yet known
   (rule 3). With each ID the core also keeps the position its tile had when it was picked,
   which says in what order [a slideshow](#a-slideshow) plays them, and until a range over
   tiles that are not loaded has answered, which of them `count` is not to count twice, or not at all. The
   last call that names an item decides, whatever the order in which ranges answer. A call
   that can change nothing does nothing: one that takes tiles out with no item picked and
   no range held that may bring one, or selects them with "everything" and none taken out,
   reads no range, and leaves `version` and `range_lost`.
2. **A loaded tile gives its ID at once.** `select` and `toggle` over loaded tiles
   change the set in the call, and the state tells the listeners.
3. **A range over tiles that are not loaded is read.** The core asks the library for
   the IDs of the whole range (`only=ids`, 10,000 at a time), at the positions and
   with the snapshot of the grid as it stood at the call, less the departed before
   them as any range is. Until they answer, the range is held as asked: `selected_in`
   gives its positions as selected, `count` counts them, and `reading` is true. The
   reads are carried through a reload and a new order, which they were asked before. A
   grid reads one range at a time, and none that nothing waits for any more: its
   selection has ended, and no `Selected` was taken of it.
   - **Its ends prove it.** Both ends of a range are tiles a person pointed at, so
     they are loaded and the core holds their IDs. The IDs read must begin with the
     one and end with the other. When they do not, the result moved between the call
     and the read (another device's change, or this device's own through the viewer),
     and the positions no longer name what was pointed at: the range is given up.
     Its tiles that were loaded at the call stay selected, by rule 2; the rest are
     not, and `range_lost` says so. So it is when the library answers fewer IDs than
     were asked for, or more.
   - **An end that is not loaded** (the focused tile a range runs from, scrolled so far
     away that the core dropped its page; a jump to the grid's end by a key) has no ID
     to hold the answer against. The answer's total is held against the grid's count
     instead: the range stands when they are the same and the end that is loaded, if one
     is, matches, and is given up otherwise. What that cannot tell is one item that left
     and one that came in between, which can move the range by a place, over tiles that
     nobody had seen.
   - **While a new order or search has not answered its first read** no position names an
     item yet, and tiles that are not loaded are passed over.
   - **When the last viewer closes** and the departed are taken out of the grid, the
     positions held move up with the tiles after them: those of a range still being read
     or that failed, and those kept with the items.
   - **After a plain reload** the core cannot tell which items came or went before a
     range, so its positions stay as asked: until its read answers, `selected_in` may give
     tiles beside those that were pointed at, and `count` may be off where it meets other
     calls. The answer puts both right; a range whose read failed stays so.
   - **After a new order** the positions of a range still being read are other items':
     `selected_in` gives them no more, and `count` goes on counting them.
   - **A read that fails** leaves the range held as asked, with `reading` false. It is
     tried again once, when the selection is acted on, at
     the same positions and under the same proof; so is one that fails while a command
     waits for it. When the command's own try fails the range is
     given up in the same way and the command answers `NoAnswer`. A failure of
     `retry_summary`'s read is not that try. A `Selected` keeps the
     range, and acting on the same one again reads it again.
   - **A read is shared** by the grid and every `Selected` that holds the range: whoever
     needs it first makes it, and the others wait. An answer is kept, a failure is not.
   - **A tile taken out of a range still being read** is remembered by its ID, which
     the tile gave when it loaded, and stays out when the read answers.
4. **`selected_in`** answers from what the grid holds: with a set of IDs, the loaded
   tiles whose item is in it and the ranges still being read; with everything, every
   item's position but the loaded tiles taken out. It reads nothing and waits for
   nothing, so a platform's list can ask it for every range it draws. It asks again when
   `version` or `tiles_version` has risen: a tile that loads may be of a selected item.
   `version` rises when a range becomes its items or is given up, too, and goes on from
   one selection of the grid to the next. A departed tile is never given.
5. **`count`** is the set's size and the positions still being read, less the items
   picked at the positions of a range that takes them out; or the grid's
   item count, the departed not counted, less the IDs taken out. An item that left the result since it was
   picked, by another device's doing, is still counted: the library passes it over
   and the answer gives the number changed.
6. **`sensitive`** is `All` or `None` when the selection is a set of IDs each picked
   from a loaded tile, or whose tile has loaded since, and they agree, and
   `SomeOrUnknown` otherwise. A tile read again brings its item's value up to date.
7. **It lasts**, whichever kind it holds, through a reload, whoever asked for it, a new
   order, and a viewer
   opened and closed over the grid. It ends with `end_selecting`, when a call that takes
   items out (`toggle`, `select`) or rule 9 leaves a `count` of 0
   ([decision 0213](../decisions/0213-selecting-ends-with-the-last-item-taken-out.md)), with a
   new search text or scope, with the end of a search, and when the model is dropped. One begun while
   a new search's first read is out is of the items still shown, and ends when the
   results take their place.
8. **Its size** is `TooMany` for a set of more IDs than a request can name
   (`hoard_api::SELECTION_IDS`), the positions still being read counted; `BeyondUndo`
   for "everything" in a grid of more items than that; `Fits` otherwise. "Everything"
   with more IDs taken out than a request can name is `TooMany` too
   ([decision 0119](../decisions/0119-a-change-of-more-items-than-a-request-can-name-asks-first-and-has-no-undo.md)).
9. **What this device takes out of the result leaves the selection.** When a command
   of this device on one item is answered well and takes an item out of the grid (as
   [An item's state](#an-items-state) says an item leaves), that item's ID leaves the
   set, and the set of those taken out of "everything", loaded or not. A range read that
   answers later does not bring it back. The count of "everything" follows the grid's, and
   so the reload the command brings.
10. **Everything means the grid as it was last read.** `selected()` of "everything"
    takes the grid's place or search, its sort and the snapshot of its last first read
    that answered, and for a
    smart collection the query the items of that read were read by, which the range
    says (`GridRange.query`) and never the one the collection's own read answered, which
    another device may have changed in between; so what the last reload brought
    in is named and what was added since is not. A library too old to say the query
    is named without one, which it refuses. While a new order has not answered, they
    are the old order's, which names the same items. It is `None` until the grid has been
    read once, a collection's kind and query included.

**The commands** are the `ShellModel`'s, beside one item's, for the reason those are:
a selection's action outlives the mode and the grid it was made in.

```rust
pub enum StateChange {
    MoveToTrash, Restore, MarkTriaged, ReturnToInbox, MarkSensitive, MarkNotSensitive,
}

#[uniffi::export]
impl ShellModel {
    /// One request for the whole selection. Answers what the library changed.
    pub async fn change_selected(
        &self, of: Arc<Selected>, change: StateChange,
    ) -> Result<Arc<Changed>, StateError>;
    /// The opposite change, for exactly the items `changed` names. Answers how many
    /// the library changed back. `Failed` for a `Changed` that cannot be undone.
    pub async fn undo(&self, changed: Arc<Changed>) -> Result<u64, StateError>;
    /// Asks the library to delete a selection of the Trash for good. Answers when the
    /// library has taken the request: `ShellState::emptying` follows the work.
    pub async fn delete_selected_for_good(&self, of: Arc<Selected>) -> Result<(), StateError>;
    /// One item, marked sensitive or not.
    pub async fn set_sensitive(&self, item: String, sensitive: bool) -> Result<(), StateError>;
    /// Whether this device shows sensitive items: `PATCH /api/me/device`.
    pub async fn show_sensitive(&self, show: bool) -> Result<(), StateError>;
}

/// What a change over a selection changed.
#[derive(uniffi::Object)]
pub struct Changed { /* … */ }

#[uniffi::export]
impl Changed {
    pub fn count(&self) -> u64;
    pub fn change(&self) -> StateChange;
    /// False when the library changed more items than a request can name, and so
    /// answered no list of them.
    pub fn can_undo(&self) -> bool;
}

pub enum StateError {
    // …
    /// A selection of more IDs than a request can name. Nothing was sent.
    TooMany,
    /// `result_changed`: "everything" in a smart collection whose query is another now.
    ResultChanged,
}
```

- `change_selected` is `PATCH /api/items` with the selection and the change
  ([server.md](server.md#many-items-at-once)); taken while a range is still being
  read, it waits for those reads, and answers `NoAnswer` when one fails for the second
  time (rule 3). It acts in the library the selection was made in, whichever is active by
  then, and so does the undo of its `Changed`. A `Selected` whose size was `TooMany` is
  answered `TooMany` and
  nothing is sent. `undo` is the
  same operation with the opposite value and the IDs the library answered, and of none
  sends nothing. The library passes over an item the device does not see, so where
  sensitive items are not shown, the undo of `MarkSensitive` changes nothing and answers 0.
  `delete_selected_for_good` is `POST /api/trash/delete`. `set_sensitive` is `PATCH
  /api/items/{id}`.
- **The rules of one item's commands hold** ([An item's state](#an-items-state),
  rules 2 and 4 to 6): taken at the first poll and the core's from then, nothing shown
  before the answer, nothing tried again, nothing kept. A `Selected` and a `Changed`
  are the app's to keep for as long as it offers Try Again or Undo.
- **In order.** A command over a selection is sent once every command taken before it
  is answered, and those taken after it wait for it, so an undo follows what it undoes
  and one item's command never overtakes a change that names it.
  `delete_selected_for_good` has its place in that order too, and `show_sensitive` has none.
- **The grids, with no viewer open,** reload at the notice, which carries this device,
  and at a well answer, as for one item's command: when the grid holds, loaded, an item
  the library changed and the change takes out, or when the answer lists none because they
  are more than a request can name.
- **A grid under an open viewer** meets a change over a selection as another device's:
  the loaded items its notice names that left keep their places, and for the others, or
  a notice of many, it sets `may_have_changed`. When the answer lists none, being of more
  items than a request can name, and the change may bring items back, the pages of the
  departed are read again to find those that are. It reads itself again when its last viewer
  closes, whatever it found. The
  mode cannot be acted in while a viewer covers the grid, so this is met only by an Undo
  or a Try Again pressed from the viewer, and by another grid's selection. Ranges read
  under that viewer afterwards may be shifted by the items not loaded.
- **`set_sensitive`** follows one item's rules whole. An item marked sensitive by a
  device that does not see sensitive items leaves every grid, and departs under an
  open viewer as one moved to the Trash does; its viewer then reads `Gone`. For a
  device that sees them nothing leaves: the tile and `ViewerItem::sensitive` (an
  `Option<bool>`, as `in_inbox` is) follow the next read.
- **`show_sensitive`** answers once the library has; the `me_changed` that follows
  reads the account again and reloads every grid and count, as it does today.
  `ShellState` gains `sensitive_granted` and `shows_sensitive`, from `GET /api/me`.
- **`ShellState::emptying`** follows a selection's deletion as it follows an emptying:
  both are `purge` jobs. When a `purge` job ends, well or not, the Trash's grid
  reloads in place, or under an open viewer once that closes: its last batch may have held
  only items this device does not
  see, whose notice never reaches it, and `GridState::unseen` is only as fresh as the
  grid's last read ([server.md](server.md#grids)).
- **A notice of many** (`items_changed` with `many`, [server.md](server.md#events))
  names no item, so a grid cannot find its items "all loaded". A grid of a place it
  names meets it as a notice whose items are not loaded: this device's own reloads
  it in place, another's sets `may_have_changed`, as does this device's own under an
  open viewer. A viewer reads its item again.

**Edits over a selection** (designed by `design-gnome-selection-edits` on 2026-12-28;
[interaction.md](interaction.md#edits-over-a-selection),
[server.md](server.md#many-items-at-once)).

```rust
#[uniffi::export]
impl GridModel {
    /// Keeps `SelectionState::summary` current while `keep` is true: an app asks
    /// while it shows the details of the selection.
    pub fn summarise_selection(&self, keep: bool);
    /// Reads a summary that failed again, and with it the ranges whose read failed.
    pub fn retry_summary(&self);
}

pub struct SelectionState {
    // …
    pub summary: SelectionSummaryState,
}

pub enum SelectionSummaryState {
    /// Nobody asked, or nothing is selected, or more than a request can name.
    None,
    /// Being read for the first time, or again after the selection changed: what is
    /// in common is not known.
    Reading,
    Ready { summary: SelectionSummary },
    Failed { can_retry: bool },
}

pub struct SelectionSummary {
    pub count: u64,
    /// The tags every selected item carries, by name.
    pub tags: Vec<DetailsTag>,
    /// A row for each field a person sets, in the order of one item's details, without
    /// the title and the description.
    pub fields: Vec<SummaryField>,
}

pub struct SummaryField {
    pub key: String,
    /// `None` for a built-in field, which the app names, as in `DetailsField`.
    pub name: Option<String>,
    /// For a value every item shares: where it opens, as `DetailsField::link`.
    pub link: Option<String>,
    pub kind: FieldKind,
    pub choices: Vec<String>,
    pub held: Held,
}

pub enum Held { None, Same { value: DetailsValue }, Mixed }

pub enum SelectionEdit {
    AddTag { tag: TagToAdd },
    RemoveTag { tag: i64 },
    SetField { key: String, value: DetailsValue },
    ClearField { key: String },
}

#[uniffi::export]
impl ShellModel {
    /// One request for the whole selection.
    pub async fn edit_selected(
        &self, of: Arc<Selected>, edit: SelectionEdit,
    ) -> Result<Arc<Edited>, EditError>;
    /// Reverses exactly what `edited` changed. Answers how many items it put back.
    pub async fn undo_edit(&self, edited: Arc<Edited>) -> Result<u64, EditError>;
}

/// What an edit over a selection changed, with what it takes to reverse it.
#[derive(uniffi::Object)]
pub struct Edited { /* … */ }

#[uniffi::export]
impl Edited {
    pub fn count(&self) -> u64;
    /// The tag added or removed, as the library has it; `None` for a field.
    pub fn tag(&self) -> Option<DetailsTag>;
    pub fn can_undo(&self) -> bool;
}
```

- **The summary** is `POST /api/items/summary` for `selected()`. It is read when it
  is first asked for, and again when the selection changes, when an edit of this
  device, over a selection or of one item, is answered, and at whatever may have changed
  an item: `items_changed`, `tags_changed`, `fields_changed`, `me_changed`, a `reset`,
  and with "everything" the first answer of a reload, which names a new snapshot. An
  `items_changed` counts for whichever place it names, since an item picked by hand may
  have left the grid's. One read is out at a time: a reason that comes while it is out
  starts one more when it answers, and the answer of a read begun before the selection
  last changed, or before an edit of this device was answered, is dropped. It waits for
  the ranges still being read (rule 3); a range whose read failed makes it `Failed`,
  and `retry_summary` reads that range again, under rule 3's proof and without giving
  it up. A read whose task panics is one that failed. While the selection is `TooMany` it
  is `None`. What `summarise_selection` asked
  ends with the selection, and with none it asks nothing.
- **Its fields** are the library's answer joined with the fields the core knows: the
  built-in ones, and the library's custom fields, which the grid reads when a summary
  is first asked for and again at a `fields_changed` and a `reset`. While those cannot
  be read the summary is `Failed`. A field the core does not know, or that is held in a
  way it does not know, is left out.
- **`Reading` after `Ready`** only when the selection changed: a read for any other
  reason keeps showing the summary it has until the new one answers, so the rows do
  not empty under a person who is editing.
- **It is read again as often as the library changes**, with no pacing: the owner accepted what
  that costs on 2027-01-02, and issue 442 closed.
  Measured on 2027-01-01 on GNOME: 100,000 items and all of them selected, the server in
  release, the app in debug, the library in memory, the owner's machine in use. While
  300 small files were added by another client and the grid caught up, about 30 s, the
  summary was read about 330 times, 66 ms each at the median and 122 ms at most in the
  last series. The window redrew as fast as without the details. The import took longer
  with them shown, by medians of three series, of 3, 5 and 5 runs each way: 14.8% (9.9 s
  and 11.3 s, single runs from 9.7 to 15.7 s), 9.1% (11.0 s and 12.0 s) and 5.2% (11.0 s
  and 11.5 s). The first two were timed to about a second, the last to a hundredth. Over
  all 13 runs each way it is 8% (11.0 s and 11.9 s).
- **`edit_selected`** is `PATCH /api/items` with the edit's change; `undo_edit` is the
  opposite tag change for the items answered, or `restore` with the values answered.
  They follow the rules of the commands above: in order with every other command,
  nothing shown before the answer, nothing tried again. `EditError` is one item's
  ([Editing an item](#editing-an-item)), with `TooMany` and `ResultChanged` added to
  it as to `StateError`; a 404 is `Refused`, being of a tag or a collection that is no
  more and not of an item. An undo the library refuses because the tag, the field or
  the choice is no more is `Refused` too, which cannot be tried again. The undo of an
  `Edited` whose `can_undo` is false answers `Failed`, and of none sends nothing.
- **Its value** is checked as one item's edit is, with nothing sent when it is not valid:
  a tag's name and a built-in field at the first poll, a custom field when its turn
  comes, against the fields read then. `title` and `description` are `WrongType`: the
  library takes neither for many items.
- **`Edited::tag`** has the tag as the library answers it, with its path. It is read
  before the edit is sent when the edit names it by ID, and after it for a new name; when
  that last read fails, the edit was made all the same and the path is empty.
- **An edit does not end the selection** and takes nothing out of it. The grid
  reloads in place at the answer, as for any change of this device, when it holds,
  loaded, an item the library changed or when the answer lists none; under an open viewer
  it reads itself again once the last one closes. An item picked by
  hand that the edit took out of the result stays in the set and is counted. Rule 9
  is for a command on one item: the core cannot tell which of the items an edit
  changed have left a search's result.
- **`Edited`** is the app's to keep while it offers Undo. Above the limit on IDs
  `can_undo` is false, as `Changed`'s is.

**In the developer client:** `hoard-dev items-change`, which sends every change, edit
and undo as the library takes it, `items-summary` and `trash-delete` take their body as
JSON, and `--ids` on the grid command prints the IDs of a range.

**What stays in the app:** the mode's look and its keys; which tile is the end of a
range; the dimmed tiles; the toast, its Undo and the `Changed` it keeps; the questions
that ask first.

### Collections

Designed for every app by `design-gnome-collections` on 2026-12-28
([interaction.md](interaction.md#collections), decisions
[0129](../decisions/0129-a-selection-is-filed-from-the-action-bar-through-a-chooser.md)
to [0142](../decisions/0142-the-chooser-of-collections-can-make-one.md)). GNOME is the
first user ([gnome-screens.md](gnome-screens.md#collections)). What it asks of the
library is in [server.md](server.md#arranging-and-filing-many).

Built: `make_collection` and `collection_tree`, which the New Collection form, the
chooser and the details' popover use, filing (`vm-filing`, `hoard_core::shell`), the
order of items changed by hand (`vm-item-order`, `hoard_core::grid::placing`), and a
collection's own commands and the order of a place's children (`vm-collections`, the same
two), and the selection of collections (`vm-select-collections`,
`hoard_core::grid::selection::collections`): what follows is as the code has it, but for
what it says is not built.

**Filing** is the `ShellModel`'s, for the reason a selection's commands are: a
`Selected` outlives its grid, and a drag hands one back after the place has changed.

```rust
pub enum Filing {
    /// Into a regular collection, at its end.
    Add { into: i64 },
    /// Into one and out of another, as one change.
    Move { into: i64, out_of: i64 },
    Remove { out_of: i64 },
}

#[uniffi::export]
impl ShellModel {
    /// One request for the whole selection. Answers what the library changed.
    pub async fn file_selected(
        &self, of: Arc<Selected>, filing: Filing,
    ) -> Result<Arc<Filed>, FilingError>;
    /// One item, from its tile.
    pub async fn file_item(&self, item: String, filing: Filing)
        -> Result<Arc<Filed>, FilingError>;
    /// Reverses exactly what `filed` did, a reorder included: takes out what was
    /// added, and puts back in its place what was taken out or moved. Answers how
    /// many items it changed.
    pub async fn undo_filing(&self, filed: Arc<Filed>) -> Result<u64, FilingError>;
}

/// What a filing changed, or a reorder, with what it takes to reverse it.
#[derive(uniffi::Object)]
pub struct Filed { /* … */ }

#[uniffi::export]
impl Filed {
    /// The items added, taken out or moved, without those renumbered to make room.
    pub fn count(&self) -> u64;
    /// False where the library changed more items than a request can name, and so
    /// answered nothing to reverse it by.
    pub fn can_undo(&self) -> bool;
}

pub enum FilingError {
    NoLibrary,
    NoAnswer { detail: String },
    NotAllowed,
    /// A collection named is no more.
    CollectionGone,
    /// Text that is no item's ID, for one item's filing.
    Gone,
    TooMany, ResultChanged,
    /// A smart collection, or the library refused it; for a reorder, not where an
    /// order can be changed.
    Refused { detail: String },
    Failed { detail: String },
}
```

- `file_selected` is `PATCH /api/items` with `file` or `unfile`, and `file_item` the
  same of the one item, so that a move is one change whatever it holds
  ([decision 0130](../decisions/0130-a-drop-on-a-collection-adds-and-with-shift-moves.md));
  `undo_filing` is `refile` with what was answered: `take` of `into` with the items
  added, `put` of `out_of` with those taken out and their positions, and `put` of a
  collection filed into, or reordered, with the items moved or renumbered in it. Of a
  `Filed` with nothing to put back it answers 0 and sends nothing, and of one whose
  `can_undo` is false `Failed`. The library
  passes over an item that is no more, so filing one answers a `Filed` of 0, as for an
  item already there (owner, 2026-12-31).
- **The order items are filed in** is the library's to find: `file` is sent with
  `order`, the grid the `Selected` was made in and its sort, as they were last read
  when it was taken (none before the first read), so a selection stays a set of IDs
  (rule 1 of [a selection](#a-selection)) and still lands in the order its grid
  showed. Everything selected is filed with no `order`: the library uses the
  selection's own grid. They follow the rules of
  [a selection's commands](#a-selection): in order with every other command, nothing
  shown before the answer, nothing tried again, waiting for ranges still being read.
- **`Filing::Add` does not end the selection** and takes nothing out of it, as an
  edit does not. `Remove` and `Move` are the app's to end the mode for. The grids
  reload in place at the answer: those that hold an item changed, and those of a
  collection the filing or its undo names, or of a search scoped to it, which may hold
  none of them yet. A grid or a tag the `Selected` was made in that is gone or changed
  since refuses nothing: the items are filed by their IDs
  ([server.md](server.md#arranging-and-filing-many)).
- **The viewer** files the item it shows: `ItemViewer::file(item: String, collection: i64)`
  and `unfile(item: String, collection: i64)`, by the rules of
  [an edit](#editing-an-item): sent in the order made, the item read again after each, an
  edit already given carried through a step. They are `PATCH
  /api/collections/{id}/items`. A collection taken out of goes from the details at once,
  and one filed into shows with the read, as a tag does. A collection that is no more is
  `Refused`, and so is filing an item that is no more, which this route refuses.
  `Details::collections` holds only regular collections, as the library answers them, so
  no `DetailsCollection` says whether it is smart (issue #241).

**An order changed by hand** is the grid's, which knows the neighbours.

```rust
pub enum Step { Earlier, Later, ToStart, ToEnd }

#[uniffi::export]
impl GridModel {
    /// In a regular collection's grid, in its own order and with no search, for
    /// the items of `of` and the item at `before`, or the end. A selection of this
    /// grid is moved there, side by side, in the order it has. One made elsewhere
    /// is filed there, with `out_of` taken out of that collection too; those of
    /// its items already in this collection stay where they are. `Refused`
    /// anywhere else, and for "everything".
    pub async fn place_items(
        &self, of: Arc<Selected>, before: Option<u64>, out_of: Option<i64>,
    ) -> Result<Arc<Filed>, FilingError>;
    /// The selected items, or with none selected the item at `position`, one step.
    pub async fn step_items(&self, position: u64, step: Step)
        -> Result<(), FilingError>;
    /// The same for the collections among this place's children.
    pub async fn place_children(&self, collections: Vec<i64>, before: Option<u64>)
        -> Result<Arc<Moved>, CollectionError>;
    /// The selected collections, or with none selected the one at `position`, one step.
    pub async fn step_children(&self, position: u64, step: Step)
        -> Result<(), CollectionError>;
}
```

- **Shown at once.** The loaded tiles take their new places at the call; the grid
  reloads in place at the answer, and at a refusal, which puts them back. With no answer
  the tiles go back to where they were and the grid says `may_have_changed`, since the
  library may have made the move and a reload would fail as well (owner, 2026-12-31).
  Where nothing was sent, since the items of the selection could not be read, they go back
  and the grid says nothing.
  What is moved is the loaded tiles of the selection, found by their items. `Earlier` and
  `Later` are shown only when every item moved is loaded, since which is the first or the
  last is not known otherwise; the rest comes with the reload. Only the loaded tiles are
  placed again: a page not known whole after it is read again, and shows what it has.
- **While a reorder is out** the grid asks for no page of items and drops the answer to one
  asked for before, so that no older order shows, and a reload that a change of this
  device's asks for waits. Reorders given meanwhile are shown on top of each other. After
  the last answer the grid reloads once, if the library answered any of them, or a reload
  waited; when none got an answer the tiles are put back as they were before the first,
  and that before a reload that waited, so that one that fails leaves the order the library
  last gave. A reorder whose sending panicked is put back and reloads.
  Only a list shown moved is put back; children kept to be put back are read again after a
  change of items, as those shown are.
  A step or a place that moves nothing reloads nothing. A reload by the app, a new order
  and a new search are read at once and forget what was before; a reorder that is answered
  after one of them, and changed something, reads the grid again. The positions kept with the selection
  are forgotten as at a new order, and the items stay selected. While tiles are shown
  moved, `select` passes over those not loaded.
- **Under an open viewer** nothing moves: a reorder is not shown, and the grid catches up
  once the last one closes, as at an edit. Of one shown before the viewer opened, the
  putting back and the reload wait for that too, in that order; what departed under the
  viewer does not come back with the tiles, and items put back are read again as they are
  shown.
- **`Refused`, with nothing sent and no tile moved:** another place, a smart collection,
  another order than the collection's own, a search, "everything", a position that is a
  folder tile or not loaded, a selection of another library, an `out_of` that is this
  collection, and an `out_of` with a selection of this grid, whose items stay in the
  collection. `TooMany` as for any selection.
- A step is the library's to place, since the selected items need not be loaded or
  side by side: `move` with `keep` and `to`. `Earlier` gathers them before the item
  that precedes the first of them, `Later` after the item that follows the last of
  them; a step with nowhere to go changes nothing.
- **A place's child collections** are reordered in the grid of the top level of collections
  or of a regular collection, with no search, whatever order its items are in.
  `place_children` moves those named that are this place's children among themselves, and
  brings in those that are not, which show with the reload; `before` is the position of a
  child, which may be one of those moved. It is `PATCH /api/collections` with the place as
  `parent`, `keep` and `before`. `step_children` moves the
  selected collections, or with none selected the one child at `position`, which is `keep`
  and `to`. The rules of the items' hold, for both lists: while any reorder is out
  the grid asks for no page of either and drops the answer to one asked for before. A
  refusal reloads the grid, though no tile was shown moved. With no answer the tiles go
  back and the grid says `may_have_changed`, in any order of its items.
  `Refused`, with nothing sent and no tile moved: a place that holds no collections (a tag
  or the top level of tags included), a smart collection, a search, and a position that is
  an item or not loaded. So is a step of the kind that is not selected: `step_items` while
  collections are, `step_children` while items are (owner, 2027-01-01); and
  `step_children` while tiles asked for are still to be read, since what is selected is not
  known yet. While the selected are only being looked for after a reload it is sent.
- `place_items` is `PATCH /api/collections/{id}/items` with `move` and `keep` for a
  selection of this grid, whose `before` may be one of the items moved, and `PATCH
  /api/items` with `file`, `before`, `order` and `out_of` for one made elsewhere, which
  is shown with the reload at the answer, and with none says `may_have_changed`, if the
  grid still shows the collection's own order. A
  selection is of this grid when it was made in a grid of this collection, in this
  library and with no search, whichever `GridModel` that was. Both are sent in the order
  of [a selection's commands](#a-selection), as `place_children` and `step_children` are.
- A reorder's `Filed` and a move's `Moved` hold every position the library says it
  changed, not only the moved rows', so an undo restores the order exactly. A reorder that
  changed more positions than a request can name cannot be undone, and its `count` is then
  the items it named; a filing whose renumbered items are too many is undone without them.

**A collection's commands** are the `ShellModel`'s, beside `make_collection`.

```rust
pub struct CollectionInfo {
    pub id: i64,
    pub name: String,
    pub kind: ShellCollectionKind,
    /// The names above it, from the top level.
    pub path: Vec<PathStep>,
    /// How many collections are inside it, at every depth.
    pub collections_inside: u64,
}

#[uniffi::export]
impl ShellModel {
    /// Read from the library, for the question before a deletion.
    pub async fn collection(&self, id: i64) -> Result<CollectionInfo, CollectionError>;
    pub async fn rename_collection(&self, id: i64, name: String)
        -> Result<(), CollectionError>;
    /// Into a regular collection, or to the top level with `None`; before the
    /// sibling `before`, or at the end.
    pub async fn move_collections(
        &self, collections: Vec<i64>, into: Option<i64>, before: Option<i64>,
    ) -> Result<Arc<Moved>, CollectionError>;
    /// Puts each back where it was.
    pub async fn undo_move(&self, moved: Arc<Moved>) -> Result<(), CollectionError>;
    pub async fn delete_collections(&self, collections: Vec<i64>)
        -> Result<(), CollectionError>;
}

/// Where each collection moved was, to put it back.
#[derive(uniffi::Object)]
pub struct Moved { /* … */ }

pub enum CollectionError {
    NoLibrary,
    NoAnswer { detail: String },
    NotAllowed,
    /// As `make_collection` finds it: a name over 128 characters as sent that the library
    /// refuses is too long, and the rest is found before anything is sent. A name the
    /// library alone refuses, one of invisible characters, is `Refused`.
    InvalidName { problem: NameProblem },
    /// A sibling has the name, where the collection is or would be: `named` is the
    /// collection it was refused for, `None` where it could not be read.
    NameTaken { named: Option<String> },
    /// The collection, or the one it was to go into, is no more.
    Gone,
    /// Into itself, into a collection inside it, or into a smart one; for a reorder, not
    /// where children can be reordered, with nothing sent.
    Refused { detail: String },
    Failed { detail: String },
}
```

- For `NameTaken` from a move, the library answers the ID of one of the collections in
  `ApiError.collection`, and the core reads its name before it answers. A rename's is the
  name given.
- `move_collections` sends no `keep`: the collections take the order given. Of a `Moved`
  that changed nothing, `undo_move` sends nothing.
- Every one of them, `collection` included, waits its turn with the library's other
  commands, so a filing into a collection followed by its deletion files, then deletes.
- They are `PATCH /api/collections/{id}` for a rename, `PATCH /api/collections` for a
  move and its undo, and `POST /api/collections/delete`. Each answers once the
  library has; the shell's top-level collections and every grid of collections
  follow the `collections_changed` that the library then sends, as they do today.
- A grid whose place was deleted fails as a place that is not found does; an app
  that deleted it shows another place first.

**A selection of collections** is the grid's too
([decision 0138](../decisions/0138-folder-tiles-of-collections-can-be-selected.md)).

```rust
pub enum Selecting { Nothing, Items, Collections }

pub struct SelectionState {
    // …
    /// What the selection holds. `count` counts that kind.
    pub holds: Selecting,
}

#[uniffi::export]
impl GridModel {
    /// As `select` and `toggle`, over this place's children, which must be
    /// collections. Changes nothing while items are selected, as `select` and
    /// `toggle` change nothing while collections are.
    pub fn select_children(&self, first: u64, last: u64, selected: bool);
    pub fn toggle_child(&self, position: u64);
    pub fn selected_children_in(&self, first: u64, count: u64) -> Vec<Run>;
    /// The collections selected, in the grid's order. Those known so far while `reading`
    /// is true, some of which may be there no more: an app acts on them once it is false.
    pub fn selected_collections(&self) -> Vec<i64>;
}
```

- It is a set of collection IDs, of at most `hoard_api::SELECTION_IDS`: a range or
  `select_all` that would pass it stops there, with the first of its tiles in the grid's
  order. `holds` goes back to `Nothing` when the last collection is taken out; the mode
  stays, and either kind can be selected. The last item taken out ends it (rule 7). `select_all` selects every collection among the children
  while `holds` is `Collections`, or while it is `Nothing` in a place with children and no
  items; every item otherwise. Until it is known whether the place has children and no
  items, it only begins the mode. With each ID the core keeps the position its tile was last
  seen at, for the order of `selected_collections` and so that `count` counts none twice.
- **Tiles that are not loaded** and that a range or `select_all` covers are held as the
  positions asked for, to be selected or taken out, and a later call takes its positions
  from an earlier one. Meanwhile `reading` is true, `count` counts those to be selected and
  `selected_children_in` gives them. While a selection of collections is held the grid reads
  every page of its children, after those shown and under the same limit of reads; each page
  settles the positions asked for in it. Nothing here is "everything": the set is always
  the IDs.
- **Given up.** A reload, a new order, a reorder that moves the children's tiles or puts them
  back, and a page that cannot be read give up every position still asked for, since it names
  another tile by then or none: `range_lost` is true until the next change, and what was
  loaded stays (owner, 2027-01-01). So does a page that answers another count of children
  than the first of its generation, since its tiles may not be where the grid has them. What
  is asked for during a reload stands if the first read finds as many children as before.
  The next call reads a page that failed again.
- **What left.** A collection that leaves the children (deleted or moved, by any device)
  leaves the selection when the children are read again. While collections are selected
  `reading` is true until every page of a generation's children was looked at, so that an app
  waits before it moves or deletes them. Once no page is still to be read, those found in
  none of them leave (owner, 2027-01-01). When the pages add up to the count of the first,
  each child once, they are known to be gone. When a page could not be read, or the pages do
  not add up, as when another device moved children between two reads, `range_lost` is true
  too. What cannot be told from the count is one that came in as another went between two
  reads: a collection passed over for it leaves without a sign. When the generation fails as a
  whole none leaves, and `reading` stays true until a reload finds them. While the tiles are
  shown moved by a reorder, none leaves before it is over. Selecting a tile that stayed from
  before the reload, on a page that could not be read, reads that page again.
- The rest of rule 7 holds: it lasts through a reload, a new order and a viewer, and ends
  with a search, with `end_selecting` and with the model.
- `size`, `sensitive` and `summary` are of a selection of items; for collections they
  are `Fits`, `None` and `None`, `everything` is false, and `selected()` is `None`.
- Tags are never selected: `select_children` and `toggle_child` in a tag's grid, or at the
  top level of tags, change nothing, nor do they in a search or a smart collection; they do
  not begin the mode there.

**In the developer client:** `hoard-dev items-file <into> <item>…` (with `--out-of` and
`--before`) and `items-unfile <out-of> <item>…`, beside `collections-move`,
`collections-delete` and the other collection commands it has. `collection-rename` is
not built.

**What stays in the app:** the drag, its picture and its targets, and the `Selected`
or the collection IDs it carries; the half-second a drag rests; where between two
tiles a drop lands, as a position; the chooser and its tree; the toasts with the
`Filed` or `Moved` they keep; the questions.

### Tags

Designed for every app by `design-gnome-tags` on 2026-12-28
([interaction.md](interaction.md#tags), decisions
[0144](../decisions/0144-a-tags-actions-are-in-the-manager-and-on-its-tile.md) to
[0153](../decisions/0153-a-tag-is-not-merged-into-a-tag-beneath-it.md)). Built: the
lists and the two abilities (`vm-tag-lists`) and a tag's commands (`vm-tag-commands`),
all in `hoard_core::shell`. Putting tags on items is [an edit](#editing-an-item), and
is built. GNOME is the first user
([gnome-screens.md](gnome-screens.md#tags)). What it asks of the library is in
[server.md](server.md#managing-tags).

**The lists** a tree and a chooser are drawn from are the `ShellModel`'s.

```rust
pub struct TagRow {
    pub id: i64,
    pub name: String,
    pub aliases: Vec<String>,
    /// Items carrying it or a tag beneath it.
    pub item_count: u64,
    pub has_children: bool,
    /// From the top level, for a search's results; empty in a list of children.
    pub path: Vec<PathStep>,
    /// The alias a search matched, when the name did not.
    pub matched_alias: Option<String>,
}

pub enum TagListState { Reading, Ready, Failed { reason: GridFailure } }

pub trait TagListListener {
    /// The state or the rows changed.
    fn on_change(&self, state: TagListState) -> Result<(), ListenerError>;
}

#[uniffi::export]
impl ShellModel {
    /// The children of a tag, or the top level: read whole, in pages, and read
    /// again when the library's tags change. Held by the app while it shows it. Its
    /// counts are as of the last read: `reload` reads them again.
    pub fn tag_list(&self, parent: Option<i64>, listener: Arc<dyn TagListListener>)
        -> Result<Arc<TagList>, ShellError>;
    /// The tags a text finds anywhere in the tree, read whole in the same way.
    pub fn tag_search(&self, text: String, listener: Arc<dyn TagListListener>)
        -> Result<Arc<TagList>, ShellError>;
}

#[uniffi::export]
impl TagList {
    pub fn state(&self) -> TagListState;
    pub fn rows(&self) -> Vec<TagRow>;
    pub fn reload(&self);
}
```

- A list is `GET /api/tags`, by `parent` or by `text`, pages of 500 on one snapshot
  until it is whole. It is of the library shown when it was made, and is `NoLibrary`
  with none. A tree holds one for the top level and one for each tag it has opened.
- It reads when made, at `reload`, and when the event stream connects, says `reset`,
  `tags_changed` or `me_changed` (the counts are of the items this device sees).
  `items_changed` reads nothing. Every notice waiting is taken before a read, so a burst
  costs one read in flight and one after it.
- It is `Reading` until its rows are first read, and again while a list that never had
  rows is read after a failure; over rows there are, a read changes nothing until it
  answers. A failure keeps the rows, but for `Gone`, a parent that is no more, which
  empties them. No timer tries a failed read again.
- The listener is told when the state or the rows differ from what it was last told,
  one call at a time, and is dropped when it returns an error. Dropping the list stops
  it and lets go of its share of the event stream.
- A search's text is sent as typed, once typing has paused, as a search of
  items is; a list for a text that was replaced is dropped. Blank text is `Ready`
  with no rows. So is text over 128 characters, trimmed and counted as the server
  counts it, for which nothing is sent. Every refusal of a search is a failure: a
  library too old to search tags answers 400, which does not mean nothing matches.

**A tag's commands** are the `ShellModel`'s.

```rust
pub struct TagInfo {
    pub id: i64,
    pub name: String,
    pub aliases: Vec<String>,
    pub path: Vec<PathStep>,
    /// Items carrying the tag itself, as this person sees them.
    pub own_items: u64,
    /// Whether any item at all carries it.
    pub in_use: bool,
    /// Tags directly inside it.
    pub children: u64,
}

/// The tag that has a refused name.
pub struct TagHolder {
    pub tag: i64,
    pub name: String,
    /// The alias that has the name, when it is not the tag's name.
    pub alias: Option<String>,
    /// From the top level: an app offers no merge the library would refuse.
    pub path: Vec<PathStep>,
}

#[uniffi::export]
impl ShellModel {
    pub async fn tag(&self, id: i64) -> Result<TagInfo, TagError>;
    pub async fn make_tag(&self, name: String, parent: Option<i64>)
        -> Result<i64, TagError>;
    /// The name and the aliases together, as one change.
    pub async fn edit_tag(
        &self, id: i64, name: Option<String>,
        add_aliases: Vec<String>, remove_aliases: Vec<String>,
    ) -> Result<(), TagError>;
    /// Under a tag, or to the top level with `None`.
    pub async fn move_tags(&self, tags: Vec<i64>, into: Option<i64>)
        -> Result<Arc<MovedTags>, TagError>;
    pub async fn undo_move_tags(&self, moved: Arc<MovedTags>) -> Result<(), TagError>;
    pub async fn merge_tags(&self, tags: Vec<i64>, into: i64) -> Result<(), TagError>;
    /// With `only_unused`, deletes nothing when any of them is carried by an item
    /// or holds a tag, and fails with `InUse`: what the question then says.
    pub async fn delete_tags(&self, tags: Vec<i64>, only_unused: bool)
        -> Result<(), TagError>;
}

/// The parent each moved tag had, to put it back.
#[derive(uniffi::Object)]
pub struct MovedTags { /* … */ }

pub enum TagError {
    NoLibrary, NoAnswer { detail: String }, NotAllowed,
    /// As a collection's name: a name too long is the library's refusal, the rest is
    /// found before anything is sent.
    InvalidName { problem: NameProblem },
    /// `refused` is the name or alias the library would not take, as it was sent.
    NameTaken { refused: String, by: TagHolder },
    /// A tag named is no more.
    Gone,
    /// Under or into itself or a tag beneath it, or a name the library alone refuses,
    /// one of invisible characters.
    Refused { detail: String },
    /// More tags than a request names.
    TooMany,
    /// `items` as this person sees them; `more` when other items carry one.
    InUse { items: u64, more: bool, children: u64 },
    Failed { detail: String },
}
```

- They are `POST /api/tags`, `GET` and `PATCH /api/tags/{id}`, `PATCH /api/tags`,
  `POST /api/tags/merge` and `POST /api/tags/delete`. Each answers once the library
  has; every `TagList`, every grid of tags and the items' details follow the
  `tags_changed` and `items_changed` the library then sends, as they do today.
- They wait their turn with the library's other commands, as a collection's do. An
  undo goes to the library the move was made in.
- A name is trimmed, and a blank one or one with a control character is `InvalidName`
  with nothing sent; a slash is allowed. An `edit_tag` with nothing to change sends
  nothing, as does the undo of a move that changed nothing. Over 100,000 tags to move,
  merge or delete is `TooMany`, with nothing sent.
- The library refuses a parent that is no more as it does a name, when a tag is made:
  after a 400 `make_tag` reads the parent once, and answers `Gone` when there is none.
  When that read fails in any other way, the answer is the library's refusal of the tag.
- `make_tag` makes a tag where it is asked for; a name typed on an item still makes
  its tag at the top level, through `TagToAdd::New`.
- **Two more abilities.** `Abilities` gains `manage_tags` (`manage_tags`), and
  `arrange_collections` (`arrange_collections`), which
  [Collections](#collections) needs and did not name: ten booleans. Built.
- A move of a tag and a tag beneath it moves the outer one, as the library has it;
  the app need not thin the selection.
- A grid whose place was a tag that is merged or deleted fails as a place that is
  not found does; an app that did it shows another place first.

**The tag manager in Back.** It has no grid, so it is not a place, and the history is
the app's ([decision 0214](../decisions/0214-back-is-kept-by-the-app-not-the-core.md)): an
app makes the manager a stop in it, and calls `keep_last_shown` with the
top level of Tags for it. The core has nothing for it. What the manager shows (the rows
open, the selection, the scroll) is the app's too.

**In the developer client:** `hoard-dev tags` with `--text`, `tag`, `tag-make`,
`tag-change`, `tags-move`, `tags-merge` and `tags-delete`, beside the other tag
commands it has.

**What stays in the app:** the tree and its selection; the drag and its targets; the
choosers; the dialogs and the questions; the toast that keeps a `MovedTags`.

### Search (M3)

Designed for every app by `design-gnome-search-building` on 2026-12-28
([interaction.md](interaction.md#search), decisions
[0154](../decisions/0154-the-chips-builder-is-not-scheduled.md) to
[0158](../decisions/0158-a-saved-search-is-changed-in-the-search-entry.md)), and **not
built**: the signatures below are the design, and the slices that build them may
change their spelling, not what they hold. GNOME's screens are in
[gnome-screens.md](gnome-screens.md#suggested-values); what it asks of the library is
in [server.md](server.md#search).

**Suggested values** are the query editor's, which answers tags and fields today
([search-and-viewing.md](search-and-viewing.md#values-that-are-suggested), issue
#101). Its suggestion gains a third case beside `Tag` and `Field`:

```rust
Value {
    /// The key it is a value of, as the library spells it.
    key: String,
    /// The value as it is shown; what replaces the token is beside it, as for
    /// the other cases, quoted where it must be.
    value: String,
    /// A second part to show: the collections above one, or nothing.
    detail: Option<String>,
}
```

- `QueryEditor::suggest` answers values where `hoard_query::expected_at` says a value
  of a key is expected and the key's values are a set. From the language: `is`,
  `kind`, yes and no. From the fields the editor already keeps: a choice's choices.
  For `in`: the regular collections, which the editor reads with `collection_tree()`
  the first time a value of `in` is asked for and again after a
  `collections_changed`. For `added_by` and `changed_by`: `GET /api/users/names`,
  read the first time one is asked for in an editor's life; a name that appears
  later is suggested by the next editor.
- What an app shows for `inbox`, `sensitive` and `untagged`, and a kind's icon, are
  the app's strings: the core answers the word.
- `hoard_query`'s printer quotes a value that holds a comma or `..`
  ([search-and-viewing.md](search-and-viewing.md#values-that-are-suggested)).

**Saving and changing a search** are the grid's, which holds the search
(`GridModel::set_search`, `GridState::search`): its text, its scope, its order and its
snapshot. Where the app goes afterwards, and the history an edit is an entry of, are
the app's, as all navigation is.

```rust
pub enum SaveAs {
    /// A smart collection of the query, its scope written in, and the order.
    Smart,
    /// A regular collection holding the results as they stand, in their order.
    Results,
}

pub struct SearchView {
    // … as built.
    /// The query as `SaveAs::Smart` would save it; `None` while it has a mistake,
    /// is unfinished or empty, in the Trash, and while `editing`.
    pub to_save: Option<String>,
    /// The order `SaveAs::Smart` would save: the one in force, or the default
    /// when that is random.
    pub sort_to_save: Option<GridOrder>,
    /// The smart collection whose saved search this search is changing.
    pub editing: Option<EditingSaved>,
}

pub struct EditingSaved {
    pub collection: i64,
    pub name: String,
    /// Whether the query, or an order that is not random, differs from what was
    /// saved when the edit began.
    pub changed: bool,
}

pub struct GridSearch {
    // … as built: the text and the scope.
    /// With it, the search is an edit of this smart collection's saved search:
    /// of the whole library, starting from the saved query and order.
    pub editing: Option<i64>,
}

#[uniffi::export]
impl GridModel {
    /// Makes a collection of the search in force and answers its ID.
    pub async fn save_search(&self, name: String, parent: Option<i64>, kind: SaveAs)
        -> Result<Saved, CollectionError>;
    /// Files the results into a collection `save_search` made and could not
    /// fill.
    pub async fn fill_saved(&self, collection: i64) -> Result<u64, FilingError>;
    /// Saves the query and the order to the collection being edited, and forgets
    /// the order this device kept for it.
    pub async fn save_edit(&self) -> Result<(), CollectionError>;
}

pub struct Saved {
    pub collection: i64,
    /// False when a regular collection was made and its items could not be
    /// filed: `fill_saved` tries that again.
    pub filled: bool,
}
```

- An edit is a grid of `Place::All` whose `GridSearch` names the collection: the
  grid reads the collection's query and sort (`GET /api/collections/{id}`) and
  starts from them. `CollectionInfo` answers them too (`query`, `sort`), for an app
  that wants them.
- `to_save` is the canonical text: `in:` with the path for a regular collection, the
  tag's name for a tag, `is:inbox` for the Inbox, the saved query for a smart
  collection, each joined to the typed query with parentheses where either needs
  them.
- `save_search` with `Smart` is `POST /api/collections` with `smart`. With `Results`
  it is `POST /api/collections`, then `PATCH /api/items` with `file` over everything
  the search holds at the grid's snapshot (`{"all": {"in": {"search": …}, …}}`), in
  the grid's order. `save_edit` is `PATCH /api/collections/{id}` with `query` and
  `sort`.
- `CollectionError::Refused` covers a query the library will not save; the mistake
  it names is shown as any mistake of the search.
- Nothing follows a change of the saved search made elsewhere during an edit: the
  edit holds what it began with, and `save_edit` writes over.

**A search in the Trash.** The grid of `Place::Trash` takes a search, for someone
with `see_trash`: its scope is the Trash and cannot be chosen, its default sort is
`trashed:desc`, and `to_save` is `None`. A selection made in it names the search
with that scope, for every command of the Trash's selection.

**What is kept.** `keep_last_shown` takes a place: an app keeps the Trash for a
search in it and the collection for an edit of it, as it keeps the place a search
started in today.

**In the developer client:** `hoard-dev search --scope trash`, `suggest` answering
values, `search-save` and `collection-set-search`.

### An item's pages

Designed for every app by `design-gnome-pages` on 2026-12-28
([interaction.md](interaction.md#an-item-of-several-pages), decisions
[0163](../decisions/0163-left-and-right-turn-pages-and-then-go-on-to-the-next-item.md) to
[0170](../decisions/0170-a-page-leaves-its-item-by-the-trash.md)), and **not built**:
the signatures below are the design, and the slices that build them may change their
spelling, not what they hold. GNOME is the first user
([gnome-screens.md](gnome-screens.md#pages)). What it asks of the library is in
[server.md](server.md#pages).

**The viewer knows the pages of the item it shows.**

```rust
/// The most pages an item holds: `hoard_api::ITEM_PAGES`.
pub fn item_pages() -> u32;

pub struct ViewerItem {
    // …
    /// From the grid's tile at once; `pages.len()` once the item is read.
    pub page_count: u32,
    /// The item's pages in order, once it is read; empty until then. Pending pages
    /// are not among them.
    pub pages: Vec<ViewerPage>,
    /// The position in `pages` of the page shown. `file` and `original` above are
    /// that page's, and so is what the details say of the file.
    pub page: u32,
}

pub struct ViewerPage {
    pub id: String,
    pub kind: ItemKind,
    /// `None` for a page that has no thumbnail: a sound with no cover.
    pub thumbnail: Option<HttpRequest>,
    pub file: ViewerFile,
    pub original: Option<ViewerOriginal>,
}

pub struct ViewerState {
    // …
    /// Whether `turn` has somewhere to go: a page, or an item.
    pub can_turn_back: bool,
    pub can_turn_forward: bool,
}

#[uniffi::export]
impl ItemViewer {
    /// The next page, or from the last page the first page of the next item; back,
    /// the page before, or the last page of the item before.
    pub fn turn(&self, forward: bool);
    /// The page at this position of the item shown.
    pub fn show_page(&self, page: u32);
    /// The page with this ID, for Show on a file added as a page: at once when the
    /// item is read, and otherwise when it has been. A page the item does not hold
    /// leaves the viewer on its first.
    pub fn show_page_id(&self, page: String);
}
```

- `next` and `previous` stay what they are: from item to item, arriving at the first
  page. `turn` back onto an item arrives at its last page, which is known only when
  the item is read: until then the viewer shows the item's tile and thumbnail, as on
  any step, and then that page.
- An item read again keeps `page` on the page it showed, by its `id`; when that page
  is gone, on the page now at that position, or the last.
- The grid of an item's pages is drawn from `pages`. It has no model of its own, no
  ranges and no snapshot, and which pages are selected in it is the app's.
- The viewer made from one item turns its pages and has no item to go on to.

**Reshaping** is the library's, as [an item's state](#an-items-state) is: commands of
`ShellModel` that name their item, are carried through whatever the app shows next,
show nothing before the answer and are never tried again by themselves.

```rust
pub enum SplitInto { SeparateItems, OneItem, Trash }

#[uniffi::export]
impl ShellModel {
    /// Every page of the item, in the order wanted.
    pub async fn order_pages(&self, item: String, pages: Vec<String>)
        -> Result<(), ReshapeError>;
    pub async fn split_pages(&self, item: String, pages: Vec<String>, into: SplitInto)
        -> Result<Arc<Split>, ReshapeError>;
    /// Puts back what `split` took out. Answers how many pages came back.
    pub async fn undo_split(&self, split: Arc<Split>) -> Result<u32, ReshapeError>;
    /// One request for the whole selection, in the order of the grid it was made in.
    pub async fn combine_selected(&self, of: Arc<Selected>)
        -> Result<Arc<Combined>, ReshapeError>;
    /// Answers how many items came back from the Trash.
    pub async fn undo_combine(&self, combined: Arc<Combined>) -> Result<u64, ReshapeError>;
}

#[derive(uniffi::Object)]
pub struct Split { /* the item, the pages, the items made, the order before */ }

#[uniffi::export]
impl Split {
    pub fn pages(&self) -> u32;
    pub fn items(&self) -> u32;
    pub fn into(&self) -> SplitInto;
}

#[derive(uniffi::Object)]
pub struct Combined { /* what the library answered */ }

#[uniffi::export]
impl Combined {
    /// How many items were combined, the one that stayed included. 0: nothing changed.
    pub fn count(&self) -> u64;
    pub fn item(&self) -> Option<String>;
}

pub enum ReshapeError {
    /// The library did not answer, which may pass.
    NoAnswer,
    NotAllowed,
    /// The item is gone, or in the Trash.
    Gone,
    /// `pages_changed`: the item's pages are no longer what the command named. The
    /// item is read again.
    PagesChanged,
    /// More pages than an item holds. Found before anything is sent where the core
    /// can count them.
    TooManyPages,
    /// As `StateError`'s, for "everything" in a smart collection.
    ResultChanged,
    Failed,
}
```

- `ShellState`'s abilities gain `reshape`.
- `split_pages` into separate items with every page of the item named leaves the
  first out of what it asks, so that it stays as the item; into one item or the
  Trash it answers `Failed` for every page and sends nothing.
- `undo_split` puts each page back at the place it had when the pages that stayed
  are still in the order they were in, and at the item's end otherwise; `undo_combine`
  takes out the pages of each item it restores and leaves those whose item is no
  longer in the Trash ([server.md](server.md#pages)).
- `order_pages` shows at once in every viewer of the item, and goes back if it
  fails; the others show when the library has answered and the item is read again.
- `combine_selected` on a selection of more items than `item_pages()` answers
  `TooManyPages` and sends nothing. A `Selected` keeps the place, the search and the
  order of the grid it was taken from, which is what `by` is sent from.
- After a split, a combine and their undos the grids reload in place, as after any
  change of this device.

**The upload list** takes two more kinds of add
([interaction.md](interaction.md#the-upload-list-gnome-m2)):

```rust
pub struct AddOptions {
    // …
    /// Every file given becomes a page of one new item, in the order given.
    pub as_one_item: bool,
}

#[uniffi::export]
impl UploadList {
    /// Files as pages of an item that exists, at its end, in the order given. The
    /// app orders them first, with `in_name_order`.
    pub fn add_pages(&self, item: String, files: Vec<UploadFile>);
    /// Every file under these paths, folders read through, with its name and size:
    /// what the app lists before files are added as one item.
    pub async fn list_files(&self, paths: Vec<String>) -> Vec<UploadFile>;
    /// The order of names: without regard to case, numbers as numbers, a folder's
    /// files together where the folder's name falls. The core sorts nothing by
    /// itself: `as_one_item` and `add_pages` take the order they are given.
    pub fn in_name_order(&self, files: Vec<UploadFile>) -> Vec<UploadFile>;
}

pub enum UploadState {
    // …
    /// `page`: the page the file became, for a file added as a page or as one item.
    Added { item: String, page: Option<String> },
}
```

- Files given as one item are committed together when the last is sent; one whose
  sending failed holds the commit until it is tried again or cancelled, and a
  cancelled one is left out. With `pages` from the commit's answer each row knows its
  page: it is added when the item is ready, or failed by `page_refused` with its
  reason, and all fail by `item_refused` when no page was fine.
- Files given as pages are committed together by `POST /api/items/{id}/pages`, and
  each row is added when its page has joined (an `items_changed` for the item, then
  the item read) or failed by `page_refused`. A list that missed its notices asks
  `GET /api/items/{id}/pages/{page}`.
- When that commit is refused, every row of it fails with the reason: more pages than
  the item holds (the library counts pending pages, which the core cannot, so the
  core's own check before sending is not the last word), the item in the Trash, the
  item gone, or not allowed. `UploadFailure` gains those four.
- The batch's event carries how many pages were added beside how many items, and,
  when every page went to one item, that item and the first of the pages, which is
  what Show opens with `show_page_id`.

**In the developer client:** `hoard-dev item-pages` (list, `--order`, `--split`,
`--rejoin`), `items-combine` with `--undo`, and `add --as-one` and `add --into`.

**What stays in the app:** the page count and what turns a page; the grid of pages,
its drag, its selection and its mode; fetching the next page's picture ahead; the
toasts and the `Split` or `Combined` each keeps for its Undo.

### Attachments and versions

Designed for every app by `design-gnome-files` on 2026-12-28
([interaction.md](interaction.md#attachments) and its
[A page's versions](interaction.md#a-pages-versions), decisions
[0171](../decisions/0171-attachments-are-managed-in-the-details.md) to
[0178](../decisions/0178-a-version-leaves-its-page-by-the-trash.md)), and **not
built**, except `ViewerItem::subtitles` and `cover`, which hold what the first
page's file and the probe give today. The signatures are the design; the slices that
build them may change their spelling, not what they hold. What it asks of the
library is in [server.md](server.md#attachments-and-versions).

```rust
pub enum AttachmentKind { Subtitles, Cover, Lyrics, Notes, Other }

/// `hoard_api::PAGE_VERSIONS` and `ITEM_ATTACHMENTS`, as `item_pages()` is.
pub fn page_versions() -> u32;
pub fn item_attachments() -> u32;

pub struct ViewerAttachment {
    pub id: String,
    pub kind: AttachmentKind,
    /// The page it is for: subtitles and a cover. `None`: the item's.
    pub page: Option<String>,
    pub name: String,
    pub type_name: String,
    pub size: u64,
    pub request: HttpRequest,
    /// Subtitles the library can read. `None` for the other kinds.
    pub playable: Option<bool>,
    /// For subtitles: the language's name in the app's language, when one is known.
    pub language: Option<String>,
}

pub struct ViewerSubtitle {
    pub attachment: String,
    /// The language's name in the app's language, when one is known.
    pub language: Option<String>,
    /// The file's name without its ending. The app's label is the language, this
    /// name when there is none, and both when another entry of its menu, one of the
    /// file's own tracks included, has the language.
    pub name: String,
    /// The track as WebVTT.
    pub request: HttpRequest,
}

pub struct ViewerVersion {
    pub id: String,
    pub is_default: bool,
    pub file: ViewerFile,
    pub thumbnail: Option<HttpRequest>,
}

pub struct ViewerItem {
    // …
    /// Every attachment of the item, the item's own first and then each page's, in
    /// the order they were attached.
    pub attachments: Vec<ViewerAttachment>,
}

pub struct ViewerPage {
    // …
    /// The page's versions, the default first, then as they were added; never the
    /// original. One entry for a page of one version.
    pub versions: Vec<ViewerVersion>,
    /// The position in `versions` of the one shown; 0 unless `show_version` chose.
    pub version: u32,
    /// Versions added and not yet joined, which count towards `page_versions()`.
    pub pending_versions: u32,
    /// Attached subtitles the library can read. The app lists them after the
    /// tracks the file itself carries.
    pub subtitles: Vec<ViewerSubtitle>,
    pub cover: Option<ViewerAttachment>,
}

#[uniffi::export]
impl ItemViewer {
    /// Shows another version of the page shown. `ViewerPage::file` and `thumbnail`
    /// become that version's. A turn, a step or a read that no longer holds the
    /// version goes back to the default.
    pub fn show_version(&self, version: String);
}
```

- `ViewerItem::subtitles` and `cover`, which M2 built for the first page, become the
  shown page's and are read from `ViewerPage`.
- `ItemViewer::open_at(item, page, version)` makes a viewer of one item at a page and
  a version, for Show on an upload's row.

**The commands** are `ShellModel`'s, as [reshaping](#an-items-pages) is: they name
their item, are carried through whatever the app shows next, and are never tried
again by themselves. An attachment's change shows at once and goes back if it fails;
the others show when the library has answered and the item is read again.

```rust
#[uniffi::export]
impl ShellModel {
    pub async fn rename_attachment(&self, item: String, attachment: String, name: String)
        -> Result<(), FileError>;
    /// To `Subtitles` or `Cover` it becomes `page`'s; to another kind, the item's.
    pub async fn set_attachment_kind(&self, item: String, attachment: String,
        kind: AttachmentKind, page: Option<String>) -> Result<(), FileError>;
    pub async fn remove_attachment(&self, item: String, attachment: String)
        -> Result<Arc<RemovedAttachment>, FileError>;
    pub async fn undo_remove_attachment(&self, removed: Arc<RemovedAttachment>)
        -> Result<(), FileError>;
    pub async fn set_default_version(&self, item: String, page: String, version: String)
        -> Result<Arc<DefaultChange>, FileError>;
    pub async fn undo_default_version(&self, change: Arc<DefaultChange>)
        -> Result<(), FileError>;
    pub async fn trash_version(&self, item: String, page: String, version: String)
        -> Result<Arc<TrashedVersion>, FileError>;
    /// Answers whether the version came back.
    pub async fn undo_trash_version(&self, trashed: Arc<TrashedVersion>)
        -> Result<bool, FileError>;
}

#[derive(uniffi::Object)]
pub struct RemovedAttachment { /* the item, the attachment */ }
#[uniffi::export]
impl RemovedAttachment { pub fn name(&self) -> String; }

#[derive(uniffi::Object)]
pub struct DefaultChange { /* the item, the page, the default before */ }
#[derive(uniffi::Object)]
pub struct TrashedVersion { /* the item, the page, the item made in the Trash */ }

pub enum FileError {
    NoAnswer,
    NotAllowed,
    /// The item, the page, the version or the attachment is gone, or the item is
    /// in the Trash. For an undo of a removal: the 30 days have passed. For
    /// `trash_version`: the version is the page's default.
    Gone,
    /// A name that is empty, too long or holds a slash; a cover for a page that is
    /// not a sound; subtitles for a page that is a picture. Found before anything
    /// is sent.
    NotValid,
    TooMany,
    Failed,
}
```

**The upload list** takes two more kinds of add:

```rust
#[uniffi::export]
impl UploadList {
    /// Files attached to an item. `page`: the page shown, which the library gives
    /// the subtitles and a cover among them. Folders are not given.
    pub fn attach(&self, item: String, page: Option<String>, files: Vec<UploadFile>);
    pub fn add_version(&self, item: String, page: String, file: UploadFile, default: bool);
}

pub enum UploadState {
    // …
    /// A file attached. It is the item's when this shows.
    Attached { item: String, attachment: String },
    /// `Added` gains `version`, for a file added as a version, once it has joined.
}
```

- Files attached are committed together by `POST /api/items/{id}/attachments` when
  the last is sent, and are attached when it answers. The list gives no kind: the
  library guesses, and never refuses a file for it.
- The batch's event carries how many files were attached and how many versions
  added, beside its items and pages.
- A version is added when it has joined (an `items_changed` for the item, then the
  item read) or failed by `version_refused`, whose `wrong_kind` is a new
  `UploadFailure`; a list that missed its notices asks `GET
  /api/items/{id}/versions/{version}`. Until then its row is processing, with the
  conversion's progress.
- A commit the library refuses fails every row of it with the reason, as
  [adding pages](#an-items-pages) does.

**In the developer client:** `hoard-dev attach` (with `--kind`, `--page`),
`item-attachments` (list, `--rename`, `--kind`, `--remove`, `--restore`), `add
--version-of` with `--default`, and `item-versions` (list, `--default`, `--trash`,
`--rejoin`).

**What stays in the app:** the version control and its menu; the sections of the
details and their rows; the drop on the details; Save a Copy; the player taking a
subtitle track; the toasts and what each keeps for its Undo.

### Editing a picture

Designed for every app by `design-gnome-image-edits` on 2026-12-28
([interaction.md](interaction.md#editing-a-picture), decisions
[0179](../decisions/0179-a-picture-is-edited-in-a-mode-of-the-viewer.md) to
[0185](../decisions/0185-a-saved-edit-is-made-as-a-pending-version.md)), and **not built**. The
library's side is in [server.md](server.md#editing-a-picture).

```rust
pub enum NotEditable { NotAPicture, TooLarge, PageFull, Saving, NotAllowed, Trashed }

pub struct ViewerVersion {
    // …
    /// `None`: this version can be edited by this person now.
    pub not_editable: Option<NotEditable>,
}

pub struct ViewerPage {
    // …
    /// An edit this device saved is being made for this page.
    pub saving_edit: bool,
}

pub struct PictureSize { pub width: u32, pub height: u32 }

/// What the library is asked to make. Sizes are pixels of the picture after its
/// flip and quarter turns.
pub struct PictureEdit {
    /// Mirrored side to side, before anything else.
    pub flip: bool,
    /// Quarter turns clockwise, 0 to 3.
    pub turns: u8,
    /// Tenths of a degree clockwise, -450 to 450.
    pub angle: i16,
    pub crop: CropFrame,
}

/// An upright rectangle: its centre, in half pixels, and its size.
pub struct CropFrame { pub x: f64, pub y: f64, pub width: u32, pub height: u32 }

pub enum CropRatio { Free, Original, Fixed { width: u32, height: u32 } }
pub enum FrameHandle { Inside, Top, Bottom, Start, End, TopStart, TopEnd, BottomStart, BottomEnd }

/// The picture's size after `turns`.
#[uniffi::export]
pub fn edit_upright_size(width: u32, height: u32, turns: u8) -> PictureSize;
/// The frame around the whole picture: what an editor opens with.
#[uniffi::export]
pub fn edit_whole_frame(size: PictureSize) -> CropFrame;
/// `frame` made to fit a picture turned by `angle` and held to `ratio`: shrunk
/// about its centre until every corner is inside.
#[uniffi::export]
pub fn edit_fit_frame(size: PictureSize, angle: i16, frame: CropFrame, ratio: CropRatio)
    -> CropFrame;
/// `frame` after `handle` was dragged by (`dx`, `dy`) pixels of the picture, held
/// inside the picture turned by `angle` and to `ratio`.
#[uniffi::export]
pub fn edit_drag_frame(size: PictureSize, angle: i16, frame: CropFrame, ratio: CropRatio,
    handle: FrameHandle, dx: f64, dy: f64) -> CropFrame;
/// `edit` after a quarter turn, the frame keeping the part of the picture it held.
#[uniffi::export]
pub fn edit_turned(size: PictureSize, edit: PictureEdit, clockwise: bool) -> PictureEdit;
/// `edit` after a flip of the picture as the editor shows it. The frame's place is
/// mirrored and the angle changes its sign: the flip is applied before the angle.
#[uniffi::export]
pub fn edit_flipped(size: PictureSize, edit: PictureEdit, vertically: bool) -> PictureEdit;
/// Whether `edit` changes anything, which is what makes Save available.
#[uniffi::export]
pub fn edit_changes(size: PictureSize, edit: PictureEdit) -> bool;

#[uniffi::export]
impl ShellModel {
    /// Answers when the library has taken the edit, which is then being made.
    pub async fn save_edit(&self, item: String, page: String, from: String, edit: PictureEdit)
        -> Result<Arc<SavedEdit>, EditError>;
    /// Answers whether the edit was taken back.
    pub async fn undo_edit(&self, saved: Arc<SavedEdit>) -> Result<bool, EditError>;
}

#[derive(uniffi::Object)]
pub struct SavedEdit { /* the item, the page, the version, the default before */ }

#[uniffi::export]
impl SavedEdit {
    /// Answers when the edit has joined its page as the default, or why it did not.
    pub async fn joined(&self) -> Result<(), EditError>;
}

pub enum EditError {
    NoAnswer,
    NotAllowed,
    /// The item or the page is gone or in the Trash, or `from` has left the page.
    Gone,
    PageFull,
    TooLarge,
    /// The library could not make the picture.
    Failed,
}
```

- The functions hold no state and are the arithmetic the library checks an edit by,
  from one module of `hoard-api`, tested against the same cases: a frame they give
  is one the library takes.
  - Every frame they give has its edges on whole pixels when the angle is 0, and a
    centre in half pixels always.
  - A frame is never made smaller than 16 pixels a side by a drag, a ratio or an
    angle, except where the picture itself, turned by the angle, has no room for
    16: then it is as large as fits, 1 at the least.
- `save_edit` sends a key with the edit. When it had no answer and the same edit of
  the same version is saved again, the same key is sent, so the library makes the
  edit once. It is never tried again by itself.
- `joined` follows the version as [a version added](#attachments-and-versions) is
  followed: `items_changed` and the item read, `version_refused`, and
  `version_state` for a model that missed its notices. It is carried through
  whatever the app shows. A model made later knows nothing of an edit an earlier
  one saved: the edit joins all the same, and no Undo is offered.
- `saving_edit` is true from `save_edit`'s answer until `joined` answers.
- **In the developer client:** `hoard-dev item-versions --edit` with `--flip`,
  `--turns`, `--angle` and `--crop`, and `--unedit`.

**What stays in the app:** the editor's widget, its frame while it is dragged, the
ratio chosen, the scale, the question on leaving, the toast and its `SavedEdit`.

### A slideshow

Designed for every app by `design-gnome-slideshow-playing` on 2026-12-29
([interaction.md](interaction.md#a-slideshow), decisions
[0190](../decisions/0190-a-slideshow-plays-on-a-page-of-its-own.md) to
[0195](../decisions/0195-a-smart-collection-can-be-a-soundtrack.md)), and
**not built**: the signatures below are the design, and the slices that build them
may change their spelling, not what they hold. GNOME is the first user
([gnome-screens.md](gnome-screens.md#a-slideshow)). It asks the library nothing new:
it reads ranges, items and a collection's items as a grid and a viewer do
([server.md](server.md#grids)). This is an unsaved slideshow of one view.

**The core holds the sequence and the rule for each slide's time. The app holds the
clock, the players and the transition.**

```rust
pub struct SlideshowSettings {
    /// 1,000 to 600,000.
    pub interval_ms: u32,
    pub shuffle: bool,
    pub repeat: bool,
    pub item_sound: bool,
    /// The longest a video or a sound plays. `None`: to its end.
    pub longest_ms: Option<u32>,
}

#[uniffi::export]
impl ShellModel {
    /// The grid's place or search, in its order, from `from` or from its start.
    pub fn slideshow_of_grid(&self, grid: Arc<GridModel>, from: Option<u64>,
        settings: SlideshowSettings) -> Arc<SlideshowModel>;
    /// What a selection named, in the order the grid had it.
    pub fn slideshow_of_selected(&self, selected: Arc<Selected>,
        settings: SlideshowSettings) -> Arc<SlideshowModel>;
    /// A collection's own items, in the order kept for it.
    pub fn slideshow_of_collection(&self, collection: i64,
        settings: SlideshowSettings) -> Arc<SlideshowModel>;
    /// The viewer's grid, from the item and the page it shows.
    pub fn slideshow_of_viewer(&self, viewer: Arc<ItemViewer>,
        settings: SlideshowSettings) -> Arc<SlideshowModel>;
}

pub struct SlideshowState {
    pub phase: SlideshowPhase,
    /// The slide to show, while `Showing`.
    pub slide: Option<Slide>,
    /// The slide a step forward would show, for fetching a picture ahead. `None`
    /// when it is not yet known, and at the end of a show that does not repeat.
    pub next: Option<Slide>,
    /// The place of the slide's item in the pass, from 1, and how many items the
    /// pass has. Pages are not counted. A show that began in the middle of its
    /// source begins at that place's number.
    pub position: u64,
    pub total: u64,
    pub can_step_back: bool,
    pub can_step_forward: bool,
    /// The way the last step went, for a transition that has a direction.
    pub forward: bool,
    pub settings: SlideshowSettings,
    pub soundtrack: SoundtrackState,
}

pub enum SlideshowPhase {
    /// The source is being read.
    Reading,
    Showing,
    /// The last slide of a show that does not repeat is over.
    Ended,
    /// The source is empty, or a whole pass showed no slide.
    Empty,
    /// The source could not be read, or three slides in a row could not be shown.
    Stopped { reason: SlideshowTrouble },
    /// The person may no longer view.
    NotAllowed,
}

pub enum SlideshowTrouble { NoAnswer, Refused, CannotShow }

pub struct Slide {
    /// Different for every slide given, the same slide given twice included.
    pub serial: u64,
    pub item: String,
    pub page: String,
    pub kind: ItemKind,
    pub title: String,
    pub thumbnail: Option<HttpRequest>,
    pub file: ViewerFile,
    /// A sound's cover, when it has one.
    pub cover: Option<HttpRequest>,
    pub timing: SlideTiming,
}

pub enum SlideTiming {
    /// A still picture.
    For { ms: u32 },
    /// An animation: whole loops until this long has passed.
    Loops { at_least_ms: u32 },
    /// A video or a sound: to its end, or to the limit if that comes first.
    ToEnd { limit_ms: Option<u32>, sound: bool },
}

#[uniffi::export]
impl SlideshowModel {
    pub fn state(&self) -> SlideshowState;
    pub fn listen(&self, listener: Arc<dyn SlideshowListener>);
    /// The slide's time is over. Ignored unless `serial` is the slide shown.
    pub fn finished(&self, serial: u64);
    /// The slide could not be shown: it is passed over.
    pub fn failed(&self, serial: u64);
    pub fn step(&self, forward: bool);
    pub fn first(&self);
    pub fn set_settings(&self, settings: SlideshowSettings);
    /// Reads the source again and goes on from the item it was at.
    pub fn try_again(&self);
    /// Where the show is, for the grid or the viewer it returns to. `position` is
    /// the item's position in the grid the show was made from, given only on the
    /// first pass of a show of a grid or a viewer, in that grid's order.
    pub fn shown(&self) -> Option<SlideshowPlace>;
    pub fn track_finished(&self, serial: u64);
    pub fn track_failed(&self, serial: u64);
    /// Chooses the library's soundtrack, or none, and keeps the choice. In a show
    /// of a saved slideshow it is that show's alone and nothing is kept.
    pub fn set_soundtrack(&self, collection: Option<i64>);
}

pub struct SlideshowPlace { pub item: String, pub page: String, pub position: Option<u64> }

pub struct SoundtrackState {
    /// The collection kept for this library, while it is there.
    pub collection: Option<SoundtrackCollection>,
    /// The sound to play now. `None` with no soundtrack, and while it is read.
    pub track: Option<SoundtrackTrack>,
    /// The collection last chosen was read through and held no sound, so nothing
    /// is kept. True until a soundtrack is next chosen.
    pub no_sounds: bool,
}
pub struct SoundtrackCollection { pub id: i64, pub name: String }
pub struct SoundtrackTrack { pub serial: u64, pub item: String, pub file: ViewerFile }
```

- **What it reads.**
  - A grid's, a viewer's and a collection's show read ranges of that place or
    search themselves, 100 items at a time and one range ahead: the grid they were
    made from is not moved, and a show is not a grid's listener. The order is the
    grid's as it stood, a collection's as `orders` keeps it
    ([Platform seams](#platform-seams)), and `random:<seed>` with a seed of the
    core's choosing while shuffled, which the library orders
    ([server.md](server.md#grids)).
  - **The first pass of a grid's or a viewer's show, in the grid's order, is that
    grid:** the same place or search, sort and snapshot (`until`), so a position is
    the same item for both, as far as a snapshot holds positions still
    ([server.md](server.md#grids)). That is what `from`, a viewer's position and
    `shown().position` rest on, and they are as right as the viewer's own steps
    through that grid. A shuffled pass, a collection's show and every later pass
    take a snapshot of their own at their first range, and give no position.
  - **Every item is read** (`GET /api/items/{id}`) while the slide before it shows,
    as the viewer reads the item it shows: the range gives which item is next, and
    the read gives its pages, each page's ID and file with its type and size, and a
    sound's cover. The pages are slides in order.
  - **A selection keeps its order.** With each ID a selection holds, the core keeps
    the position its tile had when it was picked, and uses it for nothing but this:
    `slideshow_of_selected` plays the IDs by that position, or shuffled by the core
    itself, reading each item as its turn nears. "Everything" less some is played
    as its grid is, passing over the IDs taken out.
- **What is passed over,** without a word to the app: an item whose read says it is
  gone, in the Trash or no longer seen; an item with no page; a sound while
  `item_sound` is off; and what the app reports with `failed`. Three slides failed
  in a row, with none shown between, is `Stopped { CannotShow }`. A pass that ends
  with no slide given, or with every slide given reported `failed`, is `Empty`: the
  source is not read round again.
- **The pass.** `position` and `total` count items of the pass being played;
  `total` is the range's, less the IDs taken out. At the end of a pass, with
  `repeat` the source is read afresh, with a new snapshot and a new seed, and the
  show goes on from the source's first item; without, the phase is `Ended`.
  - A show that begins at an item (`from`, or a viewer's) begins its first pass
    there, at that item's number, and the pass ends at the source's last item.
    `step(false)` from there reaches the items before it, down to the source's
    first; `first()` shows the source's first item.
  - `step(false)` from the first slide of a later pass shows the last slide of the
    pass before, and on the first pass does nothing.
- **Shuffle changed in mid-show** keeps the slide and begins a new pass with it, at
  number 1: turned on, a new seed orders what follows, passing over the item shown
  when it comes; turned off, the source's order follows from its first item,
  passing over the item shown likewise. Items shown before the change may come
  again. A show made from a viewer or with `from` while shuffled begins with that
  item, as number 1.
- **The timing rule** is one function of the slide's kind and the settings, tested
  by its table; `interval_ms`, `longest_ms` and `item_sound` changed in mid-slide
  give the slide shown again in the state, with the same `serial` and its new
  `timing`, and the app measures from when it showed the slide. `item_sound` turned
  off while a sound is the slide moves on from it.
- **Changes in the library** are not followed: no notice moves a show. `me_changed`
  without the right to view is `NotAllowed`.
- **The soundtrack** is kept in `kept.json` as `soundtrack`, a collection's ID. The
  model reads that collection's items (`collection_items`) in the collection's
  default order, a regular one's `collection` and a smart one's saved sort, whatever
  `orders` keeps for its grid, reads each sound as its turn nears, as a slide's item
  is read, gives them one at a time, and after the last
  begins again, reading afresh. A track the app reports `track_failed` is passed
  over; when a whole round gave none that played, `track` is `None` until the
  soundtrack is chosen again. A collection that is gone, or that was read through
  and held no sound, clears what is kept; a smart one whose query has mistakes now
  gives no track and stays kept.
- **The chooser's tree with smart collections.** `collection_tree`
  ([Collections](#collections)) leaves smart collections out; a second call,
  `collection_tree_with_smart`, answers the same tree with each smart collection
  where it is, marked as smart, for the soundtrack's chooser alone.
- **In the developer client:** `hoard-dev slides (--place <place> | --collection
  <id> | --search <q>) [--shuffle] [--count <n>]` prints the first `n` slides with
  their timing, and `hoard-dev soundtrack [<collection> | --none]` reads or sets what
  is kept.

**What stays in the app:** the page, the clock and whether it is paused, the
players, the volume and the soundtrack's level, the transition, fullscreen, keeping
the screen awake, and the settings but the soundtrack, which each app keeps with its
own.

### Saved slideshows

Designed for every app by `design-gnome-saved-slideshows` on 2026-12-29
([interaction.md](interaction.md#a-saved-slideshow), decisions
[0196](../decisions/0196-a-saved-slideshow-is-the-librarys.md) to
[0199](../decisions/0199-a-change-while-a-saved-slideshow-plays-is-that-playings-alone.md)),
and **not built**. The library's side is in [server.md](server.md#slideshows).

```rust
pub struct Abilities {
    // …
    /// `manage_slideshows`.
    pub manage_slideshows: bool,
}

pub struct ShellState {
    // …
    /// Every saved slideshow, in order of name. Empty until read.
    pub slideshows: Vec<SlideshowEntry>,
}
pub struct SlideshowEntry { pub id: i64, pub name: String }

pub enum Place { /* … */ Slideshow { id: i64 } }

pub enum SlideshowOrder { Source, Shuffled, Sorted { sort: String } }
pub enum Transition { None, Crossfade, Slide }

pub struct SavedSlideshow {
    pub id: i64,
    pub name: String,
    pub source: SavedSource,
    pub order: SlideshowOrder,
    /// `shuffle` in it follows `order`.
    pub settings: SlideshowSettings,
    pub transition: Transition,
    pub soundtrack: Option<SoundtrackCollection>,
}

pub enum SavedSource {
    All,
    Inbox,
    Tag { id: i64, name: String, path: Vec<String> },
    Collection { id: i64, name: String, path: Vec<String>, smart: bool, broken: bool },
    Search { text: String, scope: Place, scope_name: Option<String>, broken: bool },
    /// What it named was deleted. `SearchScope`: a search's scope, its text kept.
    Gone { was: GoneSource, text: Option<String> },
}
pub enum GoneSource { Tag, Collection, SearchScope }

#[uniffi::export]
impl ShellModel {
    /// One slideshow, for its page.
    pub fn saved_slideshow(&self, id: i64) -> Arc<SavedSlideshowModel>;
    /// A show of a saved slideshow, begun with its order and settings.
    pub fn slideshow_of_saved(&self, id: i64) -> Arc<SlideshowModel>;
    pub async fn rename_slideshow(&self, id: i64, name: String) -> Result<(), SlideshowError>;
    pub async fn delete_slideshow(&self, id: i64) -> Result<(), SlideshowError>;
}

pub enum SavedSlideshowPhase { Loading, Ready, Failed { reason: SlideshowTrouble }, Gone }

pub struct SavedSlideshowState {
    pub phase: SavedSlideshowPhase,
    pub slideshow: Option<SavedSlideshow>,
    /// The fields `Sorted` can name for this source, as a grid of it lists them.
    pub sorts: Vec<SortField>,
}

#[uniffi::export]
impl SavedSlideshowModel {
    pub fn state(&self) -> SavedSlideshowState;
    pub fn listen(&self, listener: Arc<dyn SavedSlideshowListener>);
    /// A grid of what it plays, in its order (shuffled: the source's own), for the
    /// first items and the count. `None` with no source or a broken one.
    pub fn plays(&self) -> Option<Arc<GridModel>>;
    /// The tag and the collection are picked from `tag_list`, `tag_search` and
    /// `collection_tree_with_smart`; a search is in All, or keeps the scope it has.
    pub async fn set_source(&self, source: SourceChoice) -> Result<(), SlideshowError>;
    pub async fn set_order(&self, order: SlideshowOrder) -> Result<(), SlideshowError>;
    pub async fn set_playing(&self, settings: SlideshowSettings, transition: Transition)
        -> Result<(), SlideshowError>;
    pub async fn set_soundtrack(&self, collection: Option<i64>) -> Result<(), SlideshowError>;
}

pub enum SourceChoice { All, Inbox, Tag { id: i64 }, Collection { id: i64 }, Search { text: String } }

/// What saving the show that plays would save.
pub enum Saveable {
    /// A reference: the source and the order as they would be saved.
    Source { source: SavedSource, order: SlideshowOrder },
    /// A selection of this many items: saved through a new collection.
    Selection { count: u64, allowed: bool, too_many: bool },
}

#[uniffi::export]
impl SlideshowModel {
    pub fn saveable(&self) -> Saveable;
    /// The saved slideshow this show was made from, for its name and transition.
    /// `None` for any other show, also after `save`.
    pub fn saved(&self) -> Option<SavedSlideshow>;
    /// Saves the show under `name`, with the settings it has now. A selection is
    /// filed into a new top-level collection of that name first.
    pub async fn save(&self, name: String, transition: Transition)
        -> Result<SlideshowEntry, SlideshowError>;
}

pub enum SlideshowError {
    NoAnswer,
    NotAllowed,
    /// A slideshow has the name.
    NameTaken,
    /// A search's query has mistakes.
    InvalidQuery,
    InvalidName,
    /// A selection's collection could not be made under the name.
    CollectionNameTaken,
    /// The collection was made; filing into it or saving the slideshow failed.
    /// Saving again uses it.
    CollectionMade { then: Box<SlideshowError> },
    /// The slideshow, or what it would name, is gone.
    Gone,
    /// The selection changed or is too large to file (`FilingError`).
    SelectionChanged,
    TooManyItems,
    TooMany,
    Refused,
}
```

- **The list** is read with the shell and again at each `slideshows_changed`, and at
  `reset`. `Place::Slideshow` is a place for `keep_last_shown` and for an app's
  history; it has no grid of its own, and `grid` and its like refuse it.
- **`SavedSlideshowModel`** reads its slideshow and follows `slideshows_changed`,
  and `tags_changed` and `collections_changed` for the names it shows;
  one deleted is `Gone`. A change is shown at once and put back when it fails, as
  [an item's edit](#editing-an-item) is; changes are sent in the order made.
  `plays()` is an ordinary grid model of the source, which follows the library as
  any grid does.
- **`slideshow_of_saved`** reads the slideshow, then plays its source as
  `slideshow_of_collection` and its like play theirs, in `order`: `Source` asks the
  ranges with no sort, `Sorted` with that sort, `Shuffled` with a seed. Its
  `settings` start as the saved ones, and `set_settings` changes that show alone
  ([decision
  0199](../decisions/0199-a-change-while-a-saved-slideshow-plays-is-that-playings-alone.md)).
  It starts with the saved soundtrack, and `set_soundtrack` on it keeps nothing; a
  saved soundtrack with no sounds is `no_sounds` and alters nothing. Its transition
  is `saved()`'s. A source that is gone or broken is `Empty`. An app does not write
  that show's settings to its own.
- **`saveable` and `save`.** A show of a grid, a viewer's grid or a collection knows
  its place or search and the sort it was read with: the order is `Shuffled` while
  `shuffle` is on, `Sorted` when that sort is not the place's default, and `Source`
  otherwise. A show of a selection files what it named
  ([Collections](#collections), `file`) into the collection it makes, and is then a
  show of that collection as far as saving goes: saved again, it is a reference.
  `allowed` is whether the person may make a collection and file into it, and
  `too_many` whether the selection is past what filing takes. `save` checks the name
  and the count against the shell's list before it makes the collection. A show
  that was saved stays the show it was: its settings are the device's still.
- **In the developer client:** `hoard-dev slideshows`, `slideshow <id>`,
  `slideshow-save` (its body as JSON), `slideshow-change <id>` (JSON) and
  `slideshow-delete <id>`.

**What stays in the app:** the page's widgets, the dialogs, the transition's
drawing, and where the app goes after a deletion.

### A layout

Designed for every app by `design-gnome-slideshow-layouts` on 2026-12-29
([interaction.md](interaction.md#a-layout), decisions
[0200](../decisions/0200-a-layout-is-views-split-in-two-with-overlays.md) to
[0203](../decisions/0203-an-overlays-opacity-is-its-own.md)), and **not built**:
built after slideshows of one view. The library's side is in
[server.md](server.md#slideshows).

```rust
pub enum LayoutNode {
    View { id: u32 },
    Split { direction: SplitDirection, ratio: f32, first: Box<LayoutNode>, second: Box<LayoutNode> },
}
pub enum SplitDirection { Row, Column }
pub enum Over { View { id: u32 }, All }
pub enum Fit { Fit, Fill }

pub struct ViewSettings {
    pub order: SlideshowOrder,
    pub interval_ms: u32,
    pub item_sound: bool,
    pub longest_ms: Option<u32>,
    pub fit: Fit,
}

pub struct ViewState {
    pub id: u32,
    /// Tiles in reading order, then overlays as added: 1 and up.
    pub number: u32,
    pub over: Option<Over>,
    /// 10 to 90; an overlay's only.
    pub opacity: Option<u8>,
    /// `None` for a view that plays the show's selection.
    pub source: Option<SavedSource>,
    pub settings: ViewSettings,
    /// The fields `Sorted` can name for this view's source. Empty for a selection,
    /// which is played as selected or shuffled.
    pub sorts: Vec<SortField>,
    /// What `SlideshowState` holds for a show of one view, for this view.
    pub phase: SlideshowPhase,
    pub slide: Option<Slide>,
    pub next: Option<Slide>,
    pub can_step_back: bool,
    pub can_step_forward: bool,
}

pub struct SavedView {
    pub id: u32,
    pub over: Option<Over>,
    pub opacity: Option<u8>,
    pub source: SavedSource,
    pub settings: ViewSettings,
}

pub struct SlideshowState {
    // …
    pub layout: LayoutNode,
    /// One at least. With one, the fields above are its own.
    pub views: Vec<ViewState>,
    pub editing: bool,
    /// Whether `finish_layout` writes to a saved slideshow.
    pub done_saves: bool,
    pub can_add_view: bool,
}

#[uniffi::export]
impl SlideshowModel {
    /// Enters the mode and remembers the layout, the sources and the settings.
    pub fn edit_layout(&self);
    /// The new view's id. `None` at the limit, or for an overlay.
    pub fn split(&self, view: u32, direction: SplitDirection) -> Option<u32>;
    /// The split that parts `first` from `second`: the lowest one with `first` in
    /// its first half and `second` in its second. Kept to 0.1 to 0.9.
    pub fn set_ratio(&self, first: u32, second: u32, ratio: f32);
    pub fn add_overlay(&self, copy_of: u32, over: Over) -> Option<u32>;
    /// False for the only tile. A tile's overlays go with it.
    pub fn remove_view(&self, view: u32) -> bool;
    pub async fn set_view_source(&self, view: u32, source: SourceChoice) -> Result<(), SlideshowError>;
    pub fn set_view_settings(&self, view: u32, settings: ViewSettings);
    pub fn set_opacity(&self, view: u32, opacity: u8);
    /// Leaves the mode. With `done_saves` it answers once the slideshow has taken
    /// the layout, and on an error the mode stays.
    pub async fn finish_layout(&self) -> Result<(), SlideshowError>;
    /// Leaves the mode and puts back what `edit_layout` remembered.
    pub fn cancel_layout(&self);
    /// Whether anything changed since `edit_layout`.
    pub fn layout_changed(&self) -> bool;
    /// What `finished` and `failed` are for a show of one view, named by view.
    pub fn view_finished(&self, view: u32, serial: u64);
    pub fn view_failed(&self, view: u32, serial: u64);
    /// Reads again a view whose source could not be read.
    pub fn try_again_view(&self, view: u32);
}

#[uniffi::export]
impl SavedSlideshowModel {
    /// A grid of what one view plays, for its count.
    pub fn plays_of(&self, view: u32) -> Option<Arc<GridModel>>;
}

pub enum Saveable {
    // …
    /// A show of several views. `selection`: how many items the views that play
    /// the selection would file, and whether that is allowed and not too many.
    Layout { views: u32, selection: Option<SelectionSave> },
}
pub struct SelectionSave { pub count: u64, pub allowed: bool, pub too_many: bool }

pub enum SlideshowError {
    // …
    /// What a view would name was deleted.
    SourceGone { view: u32 },
}
```

- **A view is a sequence of one view's show.** Each reads its own source, keeps its
  own order, pass and timing rule, and is passed over and fails as one view does;
  its `slide` carries its timing. `step` and `first` act on every view; pausing is
  the app's, as for one view. With Repeat off the show is at its end when every
  view is at its own, a view that is `Empty` or cannot be read counting as there;
  while `editing` the show does not end.
- **The show's own state with several views:** `phase` is `Empty` when every view
  is, the failure when no view can be read, and playing otherwise; `slide`, `next`
  and the position are `None`, and `shown()` too; `can_step_back` and
  `can_step_forward` are true when any view's is.
- **Numbers** go through the tree, a split's first half and all within it before
  its second, then the overlays as `views` has them.
- **A view that cannot be read** is read again when the library is reached again,
  and by `try_again_view`, which the app calls for each such view when the show is
  resumed; `try_again` is for all.
- **A show of one view** is a layout of one: the slices that build one view build
  `views` of one, and `set_settings` goes on naming that view's rows.
  `set_settings` for a show of several changes `repeat` alone; a view's rows are
  `set_view_settings`'s.
- **`split`** copies the view's source and settings into a new view that starts at
  its source's start; **`set_view_source`** checks a search's query, answers when
  the source's first range has been asked for, and starts that view afresh; no
  other command of the mode asks the library anything.
- **`finish_layout`** with `done_saves` (a show made by `slideshow_of_saved`, with
  `manage_slideshows`) writes `views` and `layout` whole, each view as it stands in
  the show, with what `set_settings` changed of it before the mode. `repeat`, the
  transition and the soundtrack are not written
  ([0199](../decisions/0199-a-change-while-a-saved-slideshow-plays-is-that-playings-alone.md)).
  With nothing changed it writes nothing and answers at once. It has no version to
  compare: it overwrites what another device changed meanwhile. The slideshow
  deleted meanwhile is `Gone`; a view's tag or collection deleted is `SourceGone`.
- **`cancel_layout`** puts back views that were removed or given another source,
  which start again from their source's start; the others go on.
- **An overlay over a tile that is split** stays over that tile's first half.
- **`save`** saves `views` and `layout`. Views of a selection share the collection
  it makes.
- **`SavedSlideshow`** gains `layout: LayoutNode` and `views: Vec<SavedView>`.
  `SavedSlideshowModel::plays()` is the first view's and `plays_of` any view's;
  `set_source` and `set_order` are for a slideshow of one view, and `set_playing`
  for one of several changes `repeat` and the transition alone.
- **A search chosen for a view** by `set_view_source` is in All, or keeps the scope
  the view's search had.
- **What an app keeps as the device's last settings** from an unsaved show of
  several views is `repeat` alone.
- **Whether every view is heard** is the app's to mix: the core says each view's
  `item_sound`.
- **In the developer client:** `hoard-dev slides --layout <JSON>` plays several
  views' sequences in text.

**What stays in the app:** the rectangles, the picked view, the dividers' drag
until it ends, the players and their mixing.

### Library settings

Designed for every app by `design-gnome-library-settings` on 2026-12-30
([interaction.md](interaction.md#library-settings), decisions
[0206](../decisions/0206-an-admin-sees-a-sign-of-failed-jobs-outside-library-settings.md) to
[0208](../decisions/0208-every-admin-sees-the-invites-that-are-waiting.md)), and **not
built**: the signatures below are the design, and the slices that build them may
change their spelling, not what they hold. GNOME is the first user
([gnome-screens.md](gnome-screens.md#library-settings)). What it asks of the library
is in [server.md](server.md#library-settings) and [auth.md](auth.md#the-api).
Everything here is of the active library and follows a switch as the shell does.

```rust
pub struct DeviceRow {
    pub id: i64,
    pub name: String,
    /// The device this core runs on.
    pub is_this: bool,
    /// The computer that holds the library, which is never removed.
    pub is_local: bool,
    pub last_seen_at: Option<i64>,
}

pub struct PersonRow {
    pub id: i64,
    pub name: String,
    pub role: Role,
    pub is_owner: bool,
    pub is_me: bool,
    pub sensitive_granted: bool,
}

pub struct InviteRow {
    pub id: i64,
    pub name: String,
    pub role: Role,
    pub expires_at: i64,
    pub made_by: String,
}

pub enum ProblemItem {
    None,
    /// `title` is the item's title, or its file's name where it has none.
    Seen { id: i64, title: String },
    Hidden,
    Gone,
}

pub struct ProblemRow {
    pub id: i64,
    pub kind: JobKind, // Probe, Convert, Thumbnails, Purge, Reconcile, Other { name }
    pub item: ProblemItem,
    pub failed_at: i64,
    pub error: String,
    pub can_retry: bool,
}

pub enum ListState { Reading, Ready, Failed { reason: GridFailure } }

pub enum SettingsFailure { NoAnswer, NotAllowed, NameTaken, NameRefused, Gone, Used, NotSharing, NotRetryable, Failed }

#[uniffi::export]
impl ShellModel {
    /// The asking person's devices, the local one first. Read when made and again
    /// at `devices_changed`, a reconnect and a `reset`.
    pub fn my_devices(&self, observer: Arc<dyn ListObserver>) -> Arc<DeviceList>;
    /// For someone who may administer: everyone, the owner first, and the invites
    /// that are waiting. Read again at `people_changed`; an invite is dropped at
    /// its `expires_at` by the core's clock.
    pub fn people(&self, observer: Arc<dyn ListObserver>) -> Arc<PeopleList>;
    /// Read again at `people_changed`.
    pub fn devices_of(&self, person: i64, observer: Arc<dyn ListObserver>) -> Arc<DeviceList>;
    /// For an admin on a device that does not hold the library: the addresses of
    /// `GET /api/sharing`, read again at `sharing_changed`.
    pub fn sharing_addresses(&self, observer: Arc<dyn ListObserver>) -> Arc<AddressList>;
    /// The library's failed jobs, the latest to fail first, a page after another
    /// as `more()` asks; at `problems_changed` it reads again as many as it held.
    pub fn problems(&self, observer: Arc<dyn ListObserver>) -> Arc<ProblemList>;

    pub async fn rename_library(&self, name: String) -> Result<(), SettingsFailure>;
    pub async fn rename_person(&self, person: i64, name: String) -> Result<(), SettingsFailure>;
    pub async fn set_role(&self, person: i64, role: Role) -> Result<(), SettingsFailure>;
    pub async fn grant_sensitive(&self, person: i64, granted: bool) -> Result<(), SettingsFailure>;
    pub async fn remove_person(&self, person: i64) -> Result<(), SettingsFailure>;
    /// `person` is `None` for a device of one's own.
    pub async fn remove_device(&self, person: Option<i64>, device: i64) -> Result<(), SettingsFailure>;
    pub async fn make_invite(&self, name: String, role: Role, observer: Arc<dyn InviteObserver>)
        -> Result<Arc<Invite>, SettingsFailure>;
    pub async fn withdraw_invite(&self, invite: i64) -> Result<(), SettingsFailure>;
    pub async fn retry_problem(&self, problem: i64) -> Result<(), SettingsFailure>;
    pub async fn dismiss_problem(&self, problem: i64) -> Result<(), SettingsFailure>;
    /// Every problem that had failed by the list's last read (its `as_of`), the
    /// pages not yet fetched included. Answers how many.
    pub async fn dismiss_problems(&self) -> Result<u64, SettingsFailure>;
    /// An add-a-device code for the active library, kept as `SharingModel` keeps
    /// the bundled library's: made while watched, renewed when used or run out,
    /// withdrawn when the last listener goes.
    pub fn device_code(&self) -> Arc<DeviceCodeModel>;
}

#[uniffi::export]
impl Invite {
    pub fn link(&self) -> String;
    pub fn expires_at(&self) -> i64;
}

#[uniffi::export(with_foreign)]
pub trait InviteObserver: Send + Sync {
    /// The invite was used: the new person's device, by its name.
    fn on_used(&self, device_name: String);
    /// It was withdrawn, by any admin, or ran out, unused.
    fn on_gone(&self, reason: InviteGone); // Withdrawn, Expired
}
```

- **`ShellState` gains** `is_owner`, from `me`'s user, and `problem_count`, `None`
  for someone who may not administer
  and until read: from `GET /api/me` and each `problems_changed`. `Abilities` are as
  they are: `administer` is what shows the admin's groups.
- **Renaming this device** is `rename_this_device`, built
  ([Bindings](#bindings)); `ShellState`'s `name` follows a `library_changed` by reading
  `server-info` again, and the library's entry keeps the new name.
- **Each list** has `state()`, `rows()` and `reload()`, as [a tag list](#tags) has, and
  tells its observer when either changes. `PeopleList` has `people()` and `invites()`;
  `ProblemList` has `more()` and `total()`. A list is held by the app while it shows
  it, and holds a share of the active library's event stream meanwhile.
- **A command's failure** is one of `SettingsFailure`: `NoAnswer` (may pass),
  `NotAllowed` (a 403: the person is no admin any more), `NameTaken` and
  `NameRefused`, `Gone` (the person, device, invite or problem is there no more; a
  removal of something gone succeeds instead), `Used` (withdrawing an invite that was
  used meanwhile: the library's `code_used`), `NotSharing` (a code or an invite
  while the listener is closed), `NotRetryable`, and `Failed`. A command already
  sent is carried through whatever the app shows next.
- **`Invite`** holds the link, which the library gives once. The app keeps it until
  its screen of settings closes, so that it hears of a use after the invite's page
  was left; dropped, the invite stays waiting in the library, and the observer is
  told nothing more. The observer hears of a use from `code_used`, and of a
  withdrawal or the end of its time from `people_changed` and the core's clock. The
  core does not keep links.
- **`DeviceCodeModel`** has `SharingModel`'s `code`, `new_code()`, `watch` and
  `unwatch`, and `can_make`: on the computer that holds the library it is
  `SharingState`'s `on`, and anywhere else true. A `not_sharing` while that says a
  code can be made (the listener is open with no address to give) is `CodeView::Failed`.
  On the
  computer that holds the library the app shows `SharingModel` for the switch and
  the addresses, as built, and this for the code; `SharingModel`'s own code goes when
  `gnome-settings-devices` is built. On another device of an admin the addresses are
  `GET /api/sharing`'s, read by `sharing_addresses(observer)`, a `ListObserver` list
  of strings.

### Fields

Designed for every app by `design-gnome-fields` on 2026-12-30
([interaction.md](interaction.md#fields)), and **not built**. What it asks of the
library is in [server.md](server.md#managing-fields).

```rust
pub enum FieldType { Text, Number, Date, Url, Choice, YesNo, Other { name: String } }

pub struct FieldRow {
    pub id: i64,
    pub name: String,
    pub key: String,
    pub field_type: FieldType,
}

pub struct ChoiceRow { pub id: i64, pub name: String, pub value_count: u64 }

pub struct FieldDetail {
    pub row: FieldRow,
    pub choices: Vec<ChoiceRow>,
    /// Items with a value: the type changes only at zero.
    pub value_count: u64,
}

pub struct NewField { pub name: String, pub key: String, pub field_type: FieldType, pub choices: Vec<String> }

pub enum FieldFailure {
    NoAnswer, NotAllowed, Gone,
    NameTaken, KeyTaken, KeyRefused, NameRefused, ChoiceTaken,
    InUse { items: u64 },
    Failed,
}

#[uniffi::export]
impl ShellModel {
    /// The custom fields in the library's order and the hidden built-in keys; read
    /// again at `fields_changed`.
    pub fn field_list(&self, observer: Arc<dyn ListObserver>) -> Arc<FieldList>;
    pub async fn field(&self, id: i64) -> Result<FieldDetail, FieldFailure>;
    /// The key New Field proposes for a name.
    pub fn key_for(&self, name: String) -> String;
    pub async fn add_field(&self, field: NewField) -> Result<FieldRow, FieldFailure>;
    pub async fn rename_field(&self, id: i64, name: String) -> Result<(), FieldFailure>;
    pub async fn set_field_key(&self, id: i64, key: String) -> Result<(), FieldFailure>;
    /// `choices` is the first choice or more when the type becomes `Choice`, sent
    /// with it in one request; empty otherwise.
    pub async fn set_field_type(&self, id: i64, field_type: FieldType, choices: Vec<String>)
        -> Result<(), FieldFailure>;
    /// Before another field, or last.
    pub async fn move_field(&self, id: i64, before: Option<i64>) -> Result<(), FieldFailure>;
    /// With `only_unused`, a field that items have a value for is `InUse` and
    /// stays. A field already gone is deleted: success.
    pub async fn delete_field(&self, id: i64, only_unused: bool) -> Result<(), FieldFailure>;
    pub async fn add_choice(&self, field: i64, name: String) -> Result<(), FieldFailure>;
    pub async fn rename_choice(&self, field: i64, choice: i64, name: String) -> Result<(), FieldFailure>;
    pub async fn order_choices(&self, field: i64, choices: Vec<i64>) -> Result<(), FieldFailure>;
    pub async fn remove_choice(&self, field: i64, choice: i64) -> Result<(), FieldFailure>;
    pub async fn set_hidden(&self, key: String, hidden: bool) -> Result<(), FieldFailure>;
}
```

- `FieldList` has `state()`, `rows()`, `hidden()` and `reload()`.
- **`field(id)`** is read by the app when a field's page opens, and again at each
  `fields_changed` and after a command of that field is refused. Its counts are as
  of the read: `delete_field` with `only_unused` and the library's `in_use` are what
  decide.
- **`key_for`** lowercases the name and turns each run of characters a query cannot
  write (`hoard_query::is_valid_key`) into one `_`; takes `-` and `_` off the start
  and `_` off the end; cuts it to 64 characters and takes `_` off the end again; and
  gives a result that is a built-in key, a query keyword or a sort word `_field`
  after it. A name with nothing left gives an empty key. It does not look at the
  other fields: a key one has is proposed all the same. The library still decides:
  a key it refuses is `KeyRefused`, one another field has `KeyTaken`.
- **Which part a refusal is of** comes from the library's `field`
  ([server.md](server.md#managing-fields)): `name_taken` is `NameTaken`, `KeyTaken`
  or `ChoiceTaken`, and `invalid_request` `NameRefused` or `KeyRefused`, or `Failed`
  where it names neither.
- **Hidden fields are left out by the core**, so each app need not: the details'
  rows ([Editing an item](#editing-an-item)) and a selection's, the orders a grid
  offers (`sortable`) and a slideshow's `sorts`, but for the one in force or saved,
  and the suggestions of keys and values. `sortable` is then what is offered, not
  what is taken: `set_order` takes any built-in field, hidden or not, so an order
  remembered for a place is put back on a new grid. A typed
  query is parsed as before. The details, grids and suggestions already read again
  at `fields_changed`, and read the hidden list with the fields.
- **The order** needs nothing new of them: they list custom fields "as `GET
  /api/fields` orders them", which is no longer by name; `vm-fields` strikes "(by
  name)" where [Editing an item](#editing-an-item) says it.
- **`set_hidden`** sends the one key, as `hide` or `show`.

### Libraries on GNOME

Designed by `design-gnome-libraries`
([gnome-screens.md](gnome-screens.md#libraries)), not built. The paired libraries,
`look`, `pair`, `switch`, `rename_this_device` and `forget` are built, as `HoardCore`
is described below, and are what the screens use. Asked beyond them:

- **The core is made without the bundled library's answer** (owner, 2026-12-30).
  Making `HoardCore` no longer reads the bundled server and no longer fails with
  `NoAnswer`: the bundled entry is listed first at once, with the name last read (kept
  in the store directory; the app's name for it until one was) and its role unknown,
  and is filled in when the server answers. The shell shows the bundled library's
  connection as it shows any, and the app goes on driving the server's start. Paired
  libraries, `look` and `pair` work meanwhile.
- **Tokens are read after the core is made.** Whether each paired library's token is
  held is read on the core's own thread once `HoardCore` exists, so a store that is
  slow or waits holds nothing up; until it is known a library is neither
  `needs_pairing` nor `store_failed`, its client waits for the read, and the result is
  announced to the listeners.
- **A store that fails is told apart from a token that is not there.**
  `SecretStore::get` already answers an error or no value. A `LibraryEntry` gains
  `store_failed`, true while the last read of its token ended in the store's error,
  with `needs_pairing` then false; the shell's connection for it ends as
  `Ended { StoreFailed }`, and `retry_now()` reads the store again. `ConnectionEnd`
  gains that variant for every app: Android shows it as its page for a library that
  refuses the connection otherwise, in the slice that adds it.
- **`forget` reads no token to forget.** With no token to be had (`needs_pairing`,
  `store_failed`) it forgets without telling the library and answers that it did not.
- **A library that stopped accepting this device is marked.** `needs_pairing` is
  also set when a library's connection ends as `DeviceRevoked`, is saved, and stays
  until that library is paired again.
- **A link of the bundled library is known.** `CodeLook` gains `this_device`, true
  when the link's library is the bundled one, and `pair` refuses such a link with
  `PairingError::OwnLibrary` without using the code.
- **Adding is counted per library** (owner, 2026-12-30). `UploadRow` gains `library`,
  the id of the library entry it was added under. `UploadListState` holds a batch for
  each library with rows in place of the one: its `BatchProgress`, its rows' order
  and its `busy`. `on_batch_finished` names the library whose batch ended, and
  `cancel_all` takes a library. Files added to a library join that library's batch
  and no other's.
- **Forgetting gives up that library's adds.** `forget(id)` cancels the rows of that
  library that are not finished and removes all its rows, before the entry goes.

The state of the connection is known for the library shown alone, which with the
mark above is all these screens show.

### Moving in

Designed by `design-gnome-moving-in`
([gnome-screens.md](gnome-screens.md#add-from-an-address),
[server.md](server.md#fetching-from-an-address)), not built.

```rust
impl UploadQueue {
    /// Asks the active library to fetch `address`. The row it makes is in the
    /// list at once.
    pub fn add_address(&self, address: String, options: AddOptions) -> Result<(), AddressError>;
}

pub enum AddressError { NoLibrary, NotAnAddress, NotWeb, HasSignIn, TooLong }

/// Why the library did not fetch: a variant of `UploadFailure`, `Fetch { why }`.
pub enum FetchFailure {
    Nobody, AdminOnly, NoAnswer { host: String }, Status { host: String, code: u16 },
    Page, Stalled { host: String }, NoSpace, Redirects, Stopped, Failed,
}

pub enum TransferPhase { None, Running, Done, Cancelled, Failed }

pub struct TransferState {          // an export's, or an import's
    pub phase: TransferPhase,
    pub folder: Option<String>,
    pub done: u64,
    pub total: u64,
    pub failure: Option<TransferFailure>,
}

pub enum TransferFailure {
    NoSpace { needed: u64, free: u64 }, FolderRefused, Busy, NotEmpty, NotAnExport,
    Incomplete, UpdateServer, Stopped, NotAllowed, NoAnswer, Failed { detail: String },
}

pub struct Estimate { pub items: u64, pub bytes: u64 }

pub struct ExportLook {
    pub library: String, pub exported_at: i64, pub version: String,
    pub items: u64, pub bytes: u64, pub people: Option<u32>, pub devices: Option<u32>,
}

pub struct MovingState { pub export: TransferState, pub import: TransferState }

pub trait MovingListener: Send + Sync { fn on_change(&self, state: MovingState); }

impl MovingModel {                  // HoardCore::moving(), of the bundled library
    pub fn state(&self) -> MovingState;
    pub fn watch(&self, listener: Arc<dyn MovingListener>) -> u64;
    pub fn unwatch(&self, id: u64);
    pub async fn estimate(&self) -> Result<Estimate, TransferFailure>;
    pub async fn export(&self, folder: String, people: bool) -> Result<(), TransferFailure>;
    pub async fn cancel_export(&self) -> Result<(), TransferFailure>;
    pub async fn look(&self, folder: String) -> Result<ExportLook, TransferFailure>;
    pub async fn import(&self, folder: String, people: bool) -> Result<(), TransferFailure>;
    pub async fn cancel_import(&self) -> Result<(), TransferFailure>;
}
```

- **A fetch is a row.** `add_address` checks only what the library would refuse at
  once (the `AddressError`s), sends `POST /api/fetches` and makes an `UploadRow` in
  the active library's batch ([Libraries on GNOME](#libraries-on-gnome)), whose
  `name` is the address until the library says the file's, whose `size` may be
  unknown (`UploadRow::size` becomes an `Option`, and a batch with such a row has no
  time left), and which carries `address`. `Uploading { sent }` is what it has
  received, and `Processing` follows the item the fetch names. The row follows the
  library's `fetches_changed`. Its `Failed` carries `UploadFailure::Fetch`, with
  `can_retry` true for `NoAnswer`, `Status`, `Stalled`, `NoSpace`, `Stopped` and
  `Failed`. Cancelling it is the list's cancel; retrying asks for the fetch anew.
  The library's reasons map: `not_allowed` to `Nobody`, `admin_only`, `no_answer`,
  `status`, `page`, `stalled`, `no_space`, `redirects`, `stopped` and `failed` to
  their namesakes, and `refused` to the reason an upload's refusal has.
- **Fetches outlive the app, and are the person's.** When the list is first watched
  for a library, and at each `fetches_changed`, the core reads `GET /api/fetches`.
  A fetch this device did not ask for in this run (one from before a restart, or
  one the same person asked for on another device) is a row only while it is
  waiting, fetching or processing; it joins the batch's count, and when it ends it
  raises no summary of its own and is forgotten by the device that asked. Removing
  a finished row of this device's forgets it at the library.
- **`moving()`** answers `SharingError::NotBundled`'s like without a bundled
  library, and its commands `NotAllowed` to someone who may not administer. Its
  state follows `export_changed` and `import_changed`. The library's `reason`s map:
  `no_space`, `folder` to `FolderRefused`, `stopped`, and `failed` to `Failed`.
- **The shell says when the library is importing**: `ShellConnection` gains
  `Importing { done, total }`, from `server-info` and `import_changed`, and every
  other model treats the library as not ready meanwhile. A device that is not on
  the local socket learns it from `server-info` when a request is answered
  `importing`, and asks again as it does for a library that does not answer;
  Android shows it as its page for a library that cannot be reached, in the slice
  that adds the variant.

## What stays out

- **Rendering and navigation.** Each UI owns its screens, routes and lifecycle.
- **Media bytes.** The core hands a UI a URL and the headers to send; the platform's
  image and video libraries fetch and cache.
- **User-facing text.** The core returns typed codes and structured data. Copy lives in
  the [strings catalog](#strings).

## Platform seams

- **HTTP** is supplied by the platform behind a trait the core defines: `reqwest` on the
  desktop (proposed for Windows too, [windows.md](windows.md#the-parts)), OkHttp on Android
  (shared with the Android image and video libraries). The
  trait covers plain requests, bounded upload chunks, and a streamed response for the
  event stream, which the core pulls chunk by chunk
  ([decision 0012](../decisions/0012-streamed-responses-are-pulled.md)).
- **Secure storage** for device tokens is supplied by the platform, behind the
  `SecretStore` trait (`get`, `set`, `remove` by a string key), which Kotlin can
  implement. The core keeps a library's token under `pairing::token_key(id)`, the id
  being the library entry's (below).
  `MemorySecretStore` serves tests and, until issue #72, the GNOME app; the developer
  client keeps its tokens in a JSON file
  readable by the user only (mode 0600), under each address of the link it paired from,
  since `--server` names an address and it keeps no list of libraries: `tokens.json` in
  its own configuration
  directory (`$XDG_CONFIG_HOME/hoard-dev`, an empty or relative one ignored, else
  `$HOME/.config/hoard-dev`) or where `--store` says (owner's choice, 2026-12-09). Each
  change holds an exclusive lock on `tokens.json.lock` beside it, so two runs at once
  lose no write; a symlinked file, even a dangling one, is written through to its target; the temporary file
  is made private whatever a leftover's mode was. The file is opened only by a command
  that needs a token: socket commands need none. Android's is
  `KeystoreSecretStore`, over the Keystore ([android.md](android.md#platform-pieces)).
  The GNOME app of M2 shows only its bundled library, which needs no token; its store
  comes in M3, with pairing with another library (issue #72), and is libsecret
  ([gnome.md](gnome.md#tokens), designed). The Windows app's will be
  Windows Credential Manager ([windows.md](windows.md#tokens)).
- **A per-device store** for what is kept between uses and is not secret (the place
  last shown, the order chosen per place, recent searches, the list of paired
  libraries) is a directory the platform supplies
  ([interaction.md](interaction.md#a-grid)). The paired libraries are
  `libraries.json` in it: a version (2), the active library's id and, per library, the
  library's ID, its addresses in the order the library gave them, its name, the user's
  and the device's names, the device's id and the user's role there (as last read). A
  file of version 1, from before a library had more than one address
  ([decision 0080](../decisions/0080-a-pairing-code-carries-every-address.md)), is
  read: each of its libraries is kept with its one address and no library ID, and stays
  so until it is paired again (owner's choice, 2026-12-22, over such a device learning
  the other addresses by itself); the file is written as version 2 at the next change.
  It is written
  to a temporary file named for the process and the write, renamed over the old one,
  and the directory is synced after; a file that does not parse is
  moved aside to `libraries.json.damaged` and the device starts with no libraries. A file
  of another version is moved aside the same way, so nothing is lost. A path that
  cannot be read as a file (a directory, no permission), or a damaged file that cannot
  be moved aside, starts the device with no libraries rather than failing. A library
  listed twice is loaded once, the first; one with no address is left out. Whether each library's token is held is read from
  the secret store when the core is made (`needs_pairing`, below).
  What the view-models keep per library is `kept.json` beside it: a version (1) and, per
  library id, an entry whose fields all default, so that a later slice adds one without a
  new version. The shell keeps there the place and scroll position last shown
  (`last_shown`: a `Place` and the position of the first tile shown; owner's choice,
  2026-12-09, with `vm-shell`), and the grids the order of each place (`orders`: the
  place as `all`, `inbox`, `trash`, `collections`, `tags`, `collection:<id>` or
  `tag:<id>`, to the order as `hoard_api::Sort` writes it; written when an order is
  set and read when a grid is made; a file with no `orders` still loads), and the
  library's last ten searches (`recent_searches`, see the grid's search above). It is read when the core is made and written whole at
  each change, to a temporary file renamed over the old one; a file that does not parse
  or is of another version is moved aside to `kept.json.damaged` and nothing is kept.
  Forgetting a library removes its entry; a failure to do so is not an error. Both
  files use one private helper for the load and the write. A change is made to a copy,
  saved, and only then kept; changes wait for one another, and reading what is kept
  waits for no save.
- **Neither store holds up the core.** Work on the core's threads that waits for a save,
  for the secret store, or for another change that waits for either, runs through
  `runtime::blocking` (tokio's `block_in_place`): the thread's other tasks go on on
  another one. The two steps of a pairing, the token and the entry, stay one piece of
  synchronous work, so a cancelled call cannot stop between them, which is why it is not
  `spawn_blocking`. A call the app makes itself (`switch`, `keep_order`) runs on the
  app's own thread and holds that.
- <a id="addresses"></a>**A library's addresses.** A paired library has one or more
  addresses, and the core chooses which to use: when the library is first needed, when
  a request cannot connect or runs out of time, when one is answered 401 over plain HTTP
  ([Listeners](#listeners)), and when the platform calls
  `HoardCore::network_changed()`. Choosing is
  [auth.md's rule](auth.md#choosing-an-address): every address asked at once through
  `HttpClient::send` with a 3-second limit, the earliest-listed that passed within
  1 second of the first. For a plain-HTTP address the request is
  [the proof](auth.md#proving-the-library), so the token is never part of choosing, and
  no request with the token is made for an address that has not passed (one `Route` for
  each library and device hands both out together, and nothing else does); an
  `https://` address is asked `server-info` and must give the library's ID (any
  answer, for a library with no ID kept). Every
  client of that library, the event stream's and the uploader's included, then uses the
  chosen address. One choice is made at a time, and all who need an address wait for it; one under way
  when the network changes is thrown away and made again. When the choice changes while connected, requests in flight end as
  they will, the event stream is opened again at the new address, as after any
  reconnect (the same address chosen again leaves it alone; none passing closes it,
  [Listeners](#listeners)), and what the apps were given to load files from
  ([interaction.md](interaction.md#what-each-screen-needs-from-the-core)) is given
  again with the new address, through the listeners that gave it. A request for a file
  made while no address is chosen names the last one and carries no token, and one
  already given is given again without it as a choice begins, and with it once an address
  passes: what an app holds carries the token only for the address in use. A request that could
  not connect, or was answered 401 at a plain-HTTP address, is sent once more at the
  address then chosen, since the library did nothing with it; one that ran out of time
  is not. A 401 to the second is `DeviceRevoked`
  ([auth.md's rule](auth.md#proving-the-library)), as is one at an `https://` address.
  When every address has answered, refused the connection or run out of time, none was held back, none passed
  and one failed its proof with the library's own ID, the connection ends
  as `DeviceRevoked`; a library with no ID kept cannot tell that from no answer. That
  end, unlike others, is not for good: `network_changed()` and the next start choose
  again. Anything else that does not pass, an address with no `prove` included, is no
  answer: the shell is `Retrying` and each retry chooses again. Each time the shell
  reads `GET /api/me` for a library that has an ID, the core merges the `addresses` it
  gives into the ones it keeps, by [auth.md's rule](auth.md#choosing-an-address), the one
  in use never dropped; a
  library with no ID kept stays at its one address. The platform may hold addresses back through an `AddressGate`
  (`async fn may_ask(address) -> Result<bool, ListenerError>`, given when the core is
  made; none means all may be asked). One that fails, for the reason in
  [A listener that throws](#a-listener-that-throws), or has not answered within the
  3 seconds holds its address back. Android's holds back a local address while the app lacks the
  local-network permission ([android.md](android.md#network)), and
  `ShellConnection::Retrying` says which addresses were held back, so the app can say
  so. The keyed hash is BLAKE3's ([dependencies.md](dependencies.md)).
- **State updates** go to the UI through listener callbacks. Kotlin wraps them as Flows;
  the GTK app receives them over channels on the main loop.

The core owns its async runtime. UIs never run core futures on their own event loop.

## Bindings

C# bindings for the Windows app will be generated by `uniffi-bindgen-cs`, a third-party
generator that follows UniFFI's releases by some weeks. The workspace's UniFFI version
moves only to a version that it and the Kotlin generator both support, and nothing that
ships is generated for C# until a release of it supports the version pinned; the two
Windows spikes that need bindings generate from its unreleased upgrade
([windows.md](windows.md#building-the-core-in),
[decision 0088](../decisions/0088-uniffi-upgrades-wait-for-both-generators.md),
[decision 0218](../decisions/0218-the-windows-spikes-generate-from-the-generators-unreleased-upgrade.md)). What
this section says of Kotlin was found by building. What it says of C# was seen in
`spike-windows-bindings`, whose findings are in
[windows.md](windows.md#what-the-bindings-spike-saw).

Kotlin bindings are generated by UniFFI from its proc macros. Async functions surface as
suspend functions, and Kotlin implements the platform traits. The binding tool has no
stream type: a continuous update to the UI is a listener callback, and a streamed HTTP
body is pulled.

`hoard-core` builds as both `lib`, for Rust callers, and `cdylib`, the library the
Android app loads, and calls `uniffi::setup_scaffolding!()`. UniFFI is a workspace
dependency pinned to an exact version, shared with `hoard-uniffi-bindgen`, because the
generator must match the library it reads. `uniffi.toml` beside the crate's manifest
names the Kotlin package. The release profile does not strip
([android.md](android.md#building-the-core-in) says why).

**The entry point is `HoardCore`** (`hoard_core::libraries`): the platform makes one
with its `HttpClient`, its `SecretStore`, the store directory and, on the desktop, a
client bound to the bundled server's local socket. It owns the runtime and the paired
libraries, and the view-models that follow hang off it. Making it fails with
`LibraryError::NoAnswer` when the bundled server does not answer, and with `Failed` for
an empty store directory, one it cannot read, a runtime that does not start, or, with a
bundled client, a call from inside an async runtime (it reads the bundled server before
it answers). The
secret store is never called with the libraries' state locked, so a store that calls
back into `HoardCore` does not deadlock. The exported surface is
`pairing_link(text)` (`None` for text that is not a pairing link; `Addresses`, the
normalized addresses the link names, in its order, a repeated one once and the first
eight at most, so an app can tell a link, and which addresses it may need a permission
for, before any request; or `OlderLibrary` for a link with `at` and no `to`, which an
app lets through as a link and `look` answers with `UpdateServer`, asking nothing) and
`HoardCore`:

- `state()` is a `LibrariesState`: `libraries` (`LibraryEntry`: `id`, `name`, `address`
  (the one in use, or the last that was: after a start, until one is chosen, the first
  kept; a change is announced to the listeners and not saved), `addresses` (all that are kept;
  none for the bundled library, whose `address` is as it was),
  `user_name`, `device_name`, `bundled`, `role`: the user's role there, `None` for a
  library kept before roles were, and `needs_pairing`: a paired library whose token this
  device no longer holds, so it is to be paired again; read when the core is made, false
  once paired, true when a client cannot be made for want of a token; owner's choice,
  2026-12-18, with `core-libraries`) and the `active` id. A paired library's `id`
  is the library's ID, which `server-info` gives at pairing, or its base URL for one
  kept from before libraries had IDs; the bundled one's is `"bundled"`, it is listed first, read from the
  server's information and `me` when the core is made, never stored and never
  forgotten (`LibraryError::CannotForget`). With no active library stored, the bundled
  one, or the first, is active. The role is set at pairing from the code's user, for the
  bundled library when the core is made, and refreshed whenever the shell reads `me` for
  the active library (a change is saved and announced to the listeners); a library
  never shown since pairing keeps the role it was paired with. The library's name and
  the user's name follow the server the same way, when the shell reads the library's
  information and `me` (owner's choice, 2026-12-18, with `core-libraries`).
- `watch_libraries(listener)` and `unwatch_libraries(id)`; the listener is told the
  current state at once, then each change, as below.
- `look(link)` gives a `CodeLook` (library name and ID, the address that answered,
  `replaces`: the id of the library entry pairing would replace, if any, user's name,
  role, kind, expiry) and uses nothing up; `pair(link, device_name)` uses
  the code, keeps the token under `pairing::token_key`, keeps every address the link
  names and makes the library active. Each asks `server-info` of every address the link
  names at once and goes on at the one [chosen](#addresses); an address the platform's
  `AddressGate` holds back is left out. `pair` chooses for itself, so it may go over
  another address than the one the look showed; the library paired is the one at the
  address `pair` chose. Both fail with a
  `PairingError`: `Used`, `Expired`, `NotAHoardCode` (also a withdrawn or unknown code,
  and text that is no link), `NoAnswer`, `UpdateApp`, `UpdateServer`, `NameTaken`,
  `InvalidDeviceName`, `Unreadable` (an answer the core could not read), `Storage`
  (this device could not keep the token or the list of libraries) and `Failed` (an
  internal error, or another refusal) (owner's choice, 2026-12-18, with
  `core-libraries`). `NoAnswer` carries the addresses that were asked and those held
  back, so an app can ask for what holds them and try again. A failure of the code's use
  itself names nothing as held back: an address was reached, and the server may have used
  the code, so it is not sent again (2026-12-23). When no address passed, the
  first listed that speaks another API version decides the error; else it is `NoAnswer`
  if one was held back or none answered; else the first answer's own failure. An answer
  whose library ID is not 32 lowercase hex characters is `Unreadable`. Pairing a library already
  listed replaces its entry and token: the entry with its ID, and every entry without an
  ID whose address the link names (owner's choice, 2026-12-23, over replacing one). The
  new entry takes the first one's place, and what `kept.json` holds for an entry without
  an ID moves to the new id when that has nothing of its own. Then the device each old
  token stood for is revoked, best effort (owner's choice, 2026-12-18, with
  `core-libraries`), at whichever address proves itself with the old token: those the old
  entry kept, then the link's. An address that does not gets no token (owner's choice,
  2026-12-23, over the old entry's addresses only: a library that moved is a common
  reason to pair again).
- `switch(id)`, `rename_this_device(id, name)` (answers the updated `LibraryEntry`) and
  `forget(id)`; they fail with a
  `LibraryError`: `NotFound`, `CannotForget`, `NameRefused` (renaming a device: the
  library answered `invalid_request` or `name_taken`; the core checks nothing before
  sending), `NoAnswer`, `Failed`. `forget` revokes the device when the library can be reached (a 401
  counts, the device being gone already) and returns whether it did; it forgets either
  way (no connection, a time limit, a lost connection and an unexpected failure of the
  platform's client all count as not reached; owner's choice, 2026-12-18, with
  `core-libraries`), though a secret store that fails to remove the token ends it as `Failed` once
  the library is gone. Any other refusal forgets nothing.
- `sharing()` is the `SharingModel` of the bundled library, the same one each time, or
  `SharingError::NotBundled` without one (`Failed` for a task that failed). Its
  `state()` is a `SharingState`: `on`, `changing`, `addresses`, `failure`
  (`SharingFailure`: `PortInUse` or `Failed`, the last change of the switch that failed,
  cleared by the next success and when the last listener leaves) and `code` (`CodeView`:
  `None`, `Making`, `Ready { link, expires_at }`, `Failed { detail }`).
  `watch(listener)` and `unwatch(id)` take a `SharingListener` (`on_change(state)`,
  `on_device_added(device_name)`); `set_sharing(on)` and `new_code()` answer with the
  state, a refusal being in it, not an error. Of `set_sharing` calls that overlap, the
  latest one's answer is kept, an earlier one's dropped whenever it comes, and
  `changing` stays until the latest is answered, or is dropped unanswered (its caller
  cancelled). Should the server have applied them in another order, a watched model
  reads the switch again at the `sharing_changed`; an unwatched one has no stream to
  correct it, and the next `watch` reads it again. While at least one listener watches,
  one task holds a share of the bundled library's event stream, the one its shell and
  grids share ([Listeners](#listeners)), reads the switch again at each (re)connection,
  `reset` and `sharing_changed` (another device opened or closed the listener; a read
  begun before or during a change of the switch does not undo it, and is taken again),
  and while sharing is on keeps one add-a-device code: made at once, renewed at its
  `expires_at` and when `code_used` names it, asked about again after a `reset` or
  reconnect. A `code_used` of any code this watch made, the one being replaced included,
  names the device to the listeners once; a code the server reports used with no name
  is renewed and names nobody. A code that cannot be made is `CodeView::Failed` until
  `new_code()`. A code exists only while a listener watches: the last listener to go,
  by `unwatch` or dropped for an error, withdraws it, and any made in flight, and ends
  the task, which drops its share of the stream. A task told to stop does nothing more,
  even while a request of its own is still out, so a watch soon after has one task
  keeping the code; `new_code()` with nobody watching makes none
  ([auth.md](auth.md#pairing)).
- Rust-only, `active_client()`: an `ApiClient` for the active library.
- `shell()` is the `ShellModel`: one for the core's life, following the active library,
  so an app keeps one listener across a switch (owner's choice, 2026-12-09, with
  `vm-shell`). Its `state()` is a `ShellState`: `library` (the active library's `id`, or
  none), `name` (the server's library name, the entry's until read), `user_name`,
  `server_version` (the server's, `None` until read, and again after a switch), `role`
  (`None` until read), `abilities`, `sensitive_granted` (the user may see sensitive items)
  and `shows_sensitive` (this device's switch for them is on), both false until read,
  `inbox_count` and `collections` (the top-level ones,
  in their manual order: `ShellCollection` with `id`, `name` and `kind`, regular, smart
  or `Other`; each `None` until read), `connection` and `emptying` (a `TrashEmptying`:
  `No`, `Running { done, total }` or `Failed`, made from the `purge` jobs' events by the
  rules of [An item's state](#an-items-state)). `Abilities` are ten booleans,
  all false until read: `add` (`edit_items`), `make_collection`
  (`create_tags_and_collections`), `see_trash` (`triage`), `administer`
  (`administer`), `edit` (change an item's tags and fields: `edit_items`),
  `make_tags` (`create_tags_and_collections`), `triage` (`triage`),
  `delete_for_good` (`empty_trash`), `manage_tags` (`manage_tags`) and
  `arrange_collections` (`arrange_collections`). `ShellConnection` is `NoLibrary`, `Connecting`, `Connected`, `Retrying
  { next_attempt_in_ms, held_back }` (the addresses the platform's [gate](#addresses) held back at the last choice) or `Ended { reason }`, the reason `DeviceRevoked` (a 401) or
  `Refused { status, detail }`: an end reaches Kotlin as a state, not as an error. Through
  `Refused` the core goes on trying, and `Connected` follows, with no `Retrying` between,
  once the server takes the stream ([Listeners](#listeners)).
  `watch(listener)` and `unwatch(id)` take a `ShellListener`; while at least one
  listener watches, one task holds a share of the active library's event stream, the
  one its grids share ([Listeners](#listeners)), reads the
  library's name, the user (`GET /api/me`), the Inbox's count and every page of the
  top-level collections at each (re)connection and `reset`, and the Inbox's count again
  at each `items_changed` naming the Inbox or a place this build does not know, the
  notice that makes a new item [ready](server.md#items) included (a burst
  of notices costs one read in flight and one after it). A `collections_changed` reads
  the top-level collections again (a read begun before `make_collection` is still
  dropped), and a `me_changed` reads `GET /api/me` and the Inbox's count again, so the role,
  the abilities, `sensitive_granted`, `shows_sensitive` and the role the library entry keeps
  change without a reconnect, and the
  count follows the sensitive switches; `tags_changed` and
  `fields_changed` leave the shell alone. A read that fails keeps what was known, and
  while the stream stays connected is tried again, only the parts that failed, after
  the stream's waits (`EventSettings`): the first, doubling to the longest, and back to
  the first once a round of reads succeeds; a new connection state, a `reset` or a
  notice that schedules a read replaces the pending retry (owner's choice, 2026-12-15,
  with `change-notices`). When the active
  library changes (a switch, a forget, a pairing) the share is dropped (and the stream
  closed, when nothing else holds it), the state starts over for the new library (its
  entry's names, the rest unknown, `Connecting`, or `NoLibrary` with none; a library with
  no token kept is `Ended { DeviceRevoked }` and subscribes to no stream) and the new
  library's stream is subscribed to; what an older library's request answers later is
  dropped. An `Ended { DeviceRevoked }` stays so until the library changes or, for a paired
  one, the network does, and the last `unwatch` leaves
  the connection as it was. The last listener to go drops the share.
  `retry_now()` ends the wait before the active library's stream's next attempt, for its
  grids too, so that the attempt is made at once (the Can't reach page's Try again), after
  a refusal as after a failure; while connected, connecting,
  revoked or not watched it does nothing and leaves nothing behind to cut a later wait
  short.
  `make_collection(name, parent)` checks the name as the server does (trimmed; not
  empty; no control character; no `/`: `InvalidName` with a `NameProblem`, sent to no
  server) and makes a regular collection. Its length, at most 128 characters in NFC, is
  left to the server: a 400 for a name of more than 128 characters as sent is
  `InvalidName` with `TooLong` (one that only grows past 128 in NFC reads as
  `ParentGone`). It answers the
  `ShellCollection`, which a top-level one is already in the state, at the end; the
  state then reads the top-level collections again, after the answer, and drops that
  read, or a reload's, if another collection was made meanwhile or the active library
  changed. Failures are a
  `MakeCollectionError`: `NoLibrary`, `InvalidName`, `NameTaken`, `ParentGone`,
  `NotAllowed`, `NoAnswer`, `Failed`.
  `move_to_trash(item)`, `restore(item)`, `mark_triaged(item)`, `return_to_inbox(item)`,
  `delete_for_good(item)` and `empty_trash()` answer `Result<(), StateError>` by the
  rules of [An item's state](#an-items-state). The first five are queued at their first
  poll by library, device and item, in one queue the view-models share; one task of the
  core's own per item sends them one request at a time. At an answer the open viewers
  are told first, then the command leaves the queue, then its future is answered.
  `empty_trash` has a task of its own and waits for no other command. `last_shown()` and `keep_last_shown(place,
  position)` read and save, at once, the place and position last shown for the active
  library; `Place` is `All`, `Inbox`, `Trash`, `Collections`, `Tags`, `Collection { id }`
  or `Tag { id }`, and the app calls `keep_last_shown` when it wants the place kept
  (GNOME as it closes, Android in `onStop`), not on every scroll. `keep_last_shown` fails with a
  `ShellError`: `NoLibrary` or `Failed`.

- `grid(place, utc_offset_minutes, units)` makes a `GridModel` (`hoard_core::grid`) of a
  `Place` (the shell's) in the active library, `GridError::NoLibrary` with none or with
  no token kept. A grid keeps that library's client and its device for its life and does
  not follow a switch: the app makes a new one. It starts reading at once, and
  `utc_offset_minutes` is sent with a smart collection's items and with a search. Every
  span the grid reports (a search's mistakes) is in `units`, the `TextUnits` of the
  `QueryEditor`. Its `state()` is a
  `GridState`, small: `place`, `name` (a collection's or tag's, `None` elsewhere and
  until read), `path` (`PathStep { id, name }`, from the top level, nearest last),
  `collection_kind`, `children_count` and `item_count` (each `None` until known,
  `Some(0)` at once where the place has none), `status`, `order` (in force: the
  server's answer, else what was asked) and `default_order`, `sortable`, `own_order`,
  `trashed_order`, `may_have_changed`, `refreshing` (true from a `reload()`, whoever asked, until the
  reads it started have all answered or one has failed, and from no other cause; the
  app decides which reloads show an indicator),
  `tiles_version`, `searchable`, `scoped_search`,
  `search` (its `answer` and `results_shown`, the tiles being a search's results:
  from the first answer installed for a search until it ends; false while a search's
  text has never been good, when the tiles are still the place's; GNOME waits for
  `results_shown` before showing a search's grid, 2026-12-11), `selection`
  ([A selection](#a-selection)) and `unseen` (in the Trash, for someone who may empty it:
  it holds items hidden from them, as the last answer of its items said; false elsewhere).
  `GridStatus` is `Loading`,
  `Ready`, `Empty { kind }` (`Library` for All, `Place` for any other) or `Failed {
  reason, can_retry }`; the reason is `NoAnswer`, `Gone` (404), `NotAllowed` (403),
  `DeviceRevoked` (401), `SavedQueryWrong` (`invalid_query` from a smart collection),
  `Refused { status, detail }` or `Failed { detail }`, and only `NoAnswer`,
  `DeviceRevoked` ([not for good](#addresses)) and `Failed` may be retried. `Failed` is the read that learns the counts; a later range that fails
  leaves its tiles `Waiting`, asked for again at the next `show` that covers them.
  A grid that has shown nothing and failed with `NoAnswer`, and a search whose first read
  failed so, are read again without a `reload()` once the [event stream](#listeners) has
  said `Connected` since that read began, whether before it failed or after; a read still
  out is not made twice, and any other failure, or a grid that has shown items, is left
  as it is (2026-12-23).
  `sortable` is every built-in key in `BUILT_IN_KEYS`' order, each a `SortField { key,
  name, kind }` (`name` only for a custom field, which the app names otherwise), then the
  custom fields in the server's order; the fields are read when the grid is made and at
  each reload; this device's own `fields_changed` brings one, and another device's sets
  `may_have_changed`. `GridOrder` is
  `Field { key, descending }`, `Random { seed }`, `Collection` and `Trashed { descending
  }`, `hoard_api::Sort` in the core's own type; `own_order` is true in a regular
  collection and `trashed_order` in the Trash, and `set_order` refuses the order a place
  does not offer, or a field not in `sortable` (ignoring case), as
  `GridError::OrderNotOffered` (`GridError` also has `NoLibrary`, `SearchNotOffered` and
  `Failed`): `Collection` only once a regular collection's kind has
  been read, as a custom field only once the fields have.
  `set_order` reads the place's lists again and keeps the place's read and the fields
  already read, unless the grid has failed, `may_have_changed`, or waits to reload for
  this device's own change, or what it holds of the place or the fields may be wrong (a
  read of one failed, or a search was installed or ended while the grid
  `may_have_changed` or waited to reload): then it reads everything again.
  - **A kept order the place refuses.** When the first read of the items is refused as
    `invalid_request` in an order the place was read in before or that came from
    `kept.json` (its field was deleted, or its collection became smart), the grid reads
    everything again in the place's default order and forgets the kept one, and the state
    says nothing of it (owner's choice, 2026-12-19). No other failure drops an order, and
    an order just set that the place refuses fails the grid as `Refused`. A collection or
    tag found `Gone` has its kept order forgotten; the recent searches made in it stay
    (owner's choice, 2026-12-19). An order kept meanwhile by another grid is not the one
    refused and stays; a failure to save is not an error. A search that had failed stays
    failed over the fallback: the failure is the search's.
  - **Search.** `set_search(Some(GridSearch { text, everywhere }))` shows the items a
    query matches in place of the place's own, flat (`children_count` 0), and
    `set_search(None)` shows the place again in its kept order (a generation of the
    place; its tiles go until it answers). `searchable` is false in the Trash, where
    `set_search(Some(..))` is `GridError::SearchNotOffered`. `scoped_search` is true where
    the place offers the scope switch (the Inbox, a collection, a tag): a search there
    runs in the place and everything beneath it (the server's scope `inbox`,
    `collection:<id>`, `tag:<id>`), or with `everywhere` in the whole library (`all`).
    In All and at the two top levels a search is of the whole library whatever
    `everywhere` says. `search` is `None` or a `SearchView { text, everywhere (as in
    force), check, answer, results_shown }`. `check` is the `QueryCheck` of the text last
    set, and `answer` how far it was answered: `Unread` while the text is not good,
    `Reading`, `Results`, `Refused` when the library found mistakes in it, `Failed` when
    its first read failed. The text is checked at once
    with the editor's syntax check; while it is `Incomplete` or `Wrong` nothing else
    changes and the last good result stays on screen (the place's items, or an earlier
    search's), its tiles and counts untouched. A good text's first read, page 0 of `GET
    /api/search` with the scope, `utc_offset` and the search's order, is made apart from
    the grid's generations; each `set_search` and `set_order` of a search counts, and an
    answer to an older one is dropped. When it answers, the grid begins a generation
    whose items are the search's, installs the answer as the learned first page (count
    and snapshot), and loads the shown pages as any list does; the old tiles go. When the
    server refuses it as `invalid_query` its mistakes become `search.check` through
    `check_answer` and nothing else changes; any other failure fails the grid as a first
    read does (`Failed`), and `reload()` runs that search again, never an older search's
    results under its text; a reload while a good search's results are shown reads them
    again as any generation, and one while the text is not good reads the generation on
    screen again (the place, or the last good search) and starts no search. Installing
    a search's results, and ending a search, keep the place's read and the fields
    already read, so the status follows the answer at once; what a search had to read of
    a collection (its kind and saved query) is kept with the place's. A notice that
    touches the place while a search's first read is out is met once the read is
    installed: another device's sets `may_have_changed`, this device's reloads the
    installed search once. A search with no matches is
    `Empty { kind: NoMatches { scoped } }`, `scoped` when it was limited to the place.
    What may have changed is decided for a search as for All.
    A search starts newest added first (`added:desc`) with each `set_search` from
    `None`; while one is set `set_order` offers the field sorts and random only (`own_order`
    false, `Collection` and `Trashed` are `OrderNotOffered`), keeps nothing in `kept.json`,
    and lasts until `set_search(None)`. Each generation reads its pages in the order it
    was installed with, so a `set_order` during a search changes nothing on screen until
    its first read answers; with a text that is not good it sets only the order the next
    good search starts in.
  - **A smart collection's search.** The server has no scope for one (issue #84), so a
    search in one that is not `everywhere` sends the saved query and the typed one
    together as `(saved) (typed)` with the scope `all`, the saved query being the
    `query` of the place's read (read with the search's first read if not yet known); a
    blank typed text sends the saved query alone, and a blank saved query sends the typed
    text alone. A mistake the server reports wholly
    inside the typed part moves back by the length of `(saved) (` in bytes, then into the
    grid's units; one wholly inside the saved part fails the grid as `SavedQueryWrong`;
    one across both, and any `TooDeep` (the parentheses add a level), spans the whole
    typed text. A closing parenthesis added after the
    typed text counts as part of it, so a quote left open runs to the end of the text. A
    query over the server's 4096 bytes (a smart collection's saved one and the typed
    text together, or the typed text alone) is not sent: its check is `Wrong` with one
    `MistakeKind::TooLong` spanning the whole typed text.
  - **Recent searches.** `keep_search()` adds the grid's search to its library's last ten
    when the check is `Good` and the text is not blank, and does nothing otherwise:
    newest first, a `RecentSearch { text, place, everywhere }`, the text trimmed and
    the same text once (the
    newest kept, with its place and scope). `recent_searches()` reads them on any grid of
    the library and `forget_searches()` empties them; each save is at once, and one that
    fails is `GridError::Failed`. A search kept before the library answered is dropped
    from them when the library refuses its text (`invalid_query`, or a query too long to
    send), even if the search was since left or its grid dropped; a saved query that is
    wrong, or any other failure, drops nothing (owner's choice, 2026-12-19). They are
    `recent_searches` in `kept.json`, an entry per search of `text`, `place` (as for `orders`) and `everywhere`; a file with none still
    loads, and an entry whose place this build does not know is left out.
  - **Tiles are one space, the children first, then the items.** `show(first, count)`
    says which are on screen and `tiles(first, count)` reads them from what is loaded:
    `Waiting`, `Child { child }` (`id`, `name`, `kind`: regular, smart, tag or `Other`,
    `item_count`) or `Item { item }`
    (`id`, `kind`, `title` or else the file name, `duration_ms`, `page_count`, `has_original`,
    `sensitive`, `thumbnail`
    as the `HttpRequest`s of the 256 and 512 pixel thumbnails that `thumbnail_request`
    builds, which the app's image loader sends, and `sort_value`), fewer than `count` past
    the end, and all `Waiting` while the counts are not known. `tiles_version` rises
    whenever a loaded tile changes, and the app then reads the tiles it shows again.
  - **The loader.** At each generation (the grid made, `reload()`, `set_order`) it reads
    the place (`collection(id)` or `tag(id)`, for name, path and kind; a smart collection
    then has no children), the fields and the lists: children (`collections`, `tags`, by
    pages of 100) where the place has them, and items (`grid`, `tag_items`,
    `collection_items`, by pages of 100) in the order asked, or the place's default. A
    list's first read learns its count and its snapshot (`until`), which every later page
    of the generation sends: it is the page the first shown tile is in, else page 0 (the
    children's and the items' first pages until the children's count places the items;
    without a `show`, page 0 after the place and the fields). Then `show` reads the pages
    the shown tiles are in, then the one either side, two reads in flight at most, none
    asked for twice and a newer `show` replacing what was not started. An answer asked
    in an earlier generation is dropped. The generation a `set_order` begins reads the
    lists alone where the place's read and the fields are kept, as above. A reload keeps
    the old tiles shown until the list's first read answers, drops the old pages outside
    the shown ones then, and keeps those until their new page replaces them; `set_order`
    clears the tiles. A page of items is asked for at the library's offset, less the items
    departed before it, and laid around those in it
    ([A grid under an open viewer](#an-items-state)). Reads of an earlier generation
    still out count toward the two in
    flight until they answer. A
    later page whose answer has another count than the list's, less the departed, sets
    `may_have_changed` (or is dropped while a command of this device may explain it, or
    under a viewer while pages are to be read again),
    and an empty later page is asked for again only at the next `show`. The cache holds
    40 pages of items, and past that drops the page farthest from the first shown tile,
    never one that the last `show` would read again (the shown pages and the one either
    side) nor one with an item whose command, or the read a notice asked for, is not
    answered, so a `show` wider than
    the bound holds what it shows.
  - **What may have changed.** The grid holds a `Subscription` to the library's shared
    stream for its life. An `items_changed` that names `all` or a place this build does
    not know touches All, a collection, a tag and the two top levels; one naming `inbox`
    touches the Inbox and `trash` the Trash; any other is ignored. One made by the
    grid's own device reloads at once, keeping what is shown in place (while a viewer is
    open it is met as another's, below, but for the items this device took out); while a
    generation's
    first reads are out it starts no new one but marks one more reload, begun when they
    have answered or failed, so a burst of notices costs one reload in flight and one
    after it. A reload of this device's own change, at once or waiting, keeps a search's
    failure, with `SearchAnswer::Failed`; the place is then read once the search is ended
    or a new one's read begins. A grid never sees a [processing](server.md#items)
    item, and no notice
    names one: an item enters a grid, its thumbnail made, with the notice that makes it
    ready. Another's, or the server's own, whose items are all loaded in this
    generation, makes the pages holding them be read again with the same snapshot; the
    page is applied in place (`tiles_version` rises) only if its count and its items,
    in order, are the stored page's, so a title or a badge changes in place and an item
    that left or moved sets `may_have_changed` instead, as does such a read that fails.
    With a viewer open the loaded items are read again whether or not all are, and one
    that left keeps its place ([A grid under an open viewer](#an-items-state)). A
    page dropped from the cache while its read was out is kept as any page read. A
    change to a page whose refresh
    read is already out reads that page once more after the read answers, since the read
    may have begun before the change. The children count items, those beneath them too, so
    an `items_changed` that touches a place with children and starts no reload has their
    pages read again in place, by whoever it was made and whether or not its items are
    loaded: those shown and beside them now, the others when next shown, and one whose
    read is out once more after it. A new count changes its tile; a child added, gone or
    moved, or a read that fails, leaves the tiles and sets `may_have_changed`. The two top
    levels, which hold no items, do nothing else for it. Any other that touches the place's
    items, and `reset` (`react_to_reset`), set `may_have_changed`, which
    `reload()` clears; counts and tiles stay as they were until then. The notices that
    name no items are met as an `items_changed` that touches the grid, by
    `Data::react_to_notice`: from this device a reload now (`may_have_changed` while a
    viewer is open, and nothing for a `tags_changed`), from another `may_have_changed`. A
    `tags_changed` touches the tag grids (`Tags`, `Tag`), any grid showing a search and
    any smart collection (or one not read yet), whose queries may name tags; a
    `collections_changed` the collection grids (`Collections`, `Collection`) and any grid
    showing a search, whose query may name collections; a
    `fields_changed` and a `me_changed` every grid (its sortable keys and queries, and
    the sensitive switches that decide what it holds). Any other grid ignores the notice.
  - `watch(listener)` and `unwatch(id)` take a `GridListener` (`on_change(state:
    GridState)`), with the notifier of the shell. Dropping the model stops its tasks and
    its share of the stream, and an answer that arrives after it stores nothing and
    starts no read.

- `GridModel::open(tile)` and `viewer(item_id)` make an `ItemViewer`
  (`hoard_core::viewer`): the first the viewer of the current item of a grid, the second
  of one item by its id (`ViewerError::NoLibrary`, `NotAnItem`, `Failed`). `open` takes
  a tile in the grid's one space; a tile that is a child, or past the end, opens at the
  first item at or after it, once the children are counted. `state()` is a
  `ViewerState`: `position` and `count` (among the grid's items, children not counted;
  `None` for one item, and `count` until the grid's count is known), `tile` (the grid's
  tile for the position, to scroll the grid to), `tile_after` (the tile the grid will hold
  for the item once its last viewer is dropped, [An item's state](#an-items-state)),
  `has_previous` and `has_next`, `item`,
  `status` and `details`. `item` is a `ViewerItem { id, kind, title, thumbnail }` at
  once from the grid's tile, then, once the item is read, with its thumbnail from the
  same version as the file, and with `file` (`ViewerFile`: the `HttpRequest`
  `file_request` builds for the default version of the first page, file name, media
  type, `type_name`, size, width, height, duration), `subtitles`, `cover`
  (`ViewerAttachment`: request, file name, media type) and `original`: a
  `ViewerOriginal` (request, file name, media type, `type_name` and size) for the first
  page's version with `original: true`, the
  [original](data-model.md#items-and-their-files) kept beside its conversion, for Open
  Original in Another App; `None` when the page has none, from a grid's tile and until
  read; and with `in_inbox`, `trashed` and `sensitive`, each `None` until read and then what the
  library holds. For one item it is `None` until read. `type_name` is from a table of the media
  types the probe knows, the convertible formats' included (PNG, JPEG, JPEG XL, HEIC,
  HEIF, TIFF, ICO, Matroska, ...), else the file name's extension: named for the
  convertible formats whose capitals are not their name (`jxl` is JPEG XL, `tif` TIFF,
  `hif` HEIF), in capitals otherwise;
  else `None`. The file is always in the [set](server.md#formats), so every platform shows
  it. `kind` is one of the four kinds (`ItemKind`: `Image`, `Animation`, `Video`,
  `Audio`), with `Other` only what a kind this build does not know becomes.
  `ViewerStatus` is
  `Loading`, `Ready`, `Failed { reason, can_retry }` (the grid's `GridFailure`),
  `Gone` (a 404) or `Trashed` (the item in the Trash where the grid is not the Trash, a
  viewer of one item included: `item` keeps its id, kind, title and thumbnail, with
  `in_inbox`, `trashed` and `sensitive` as read, and has no file, attachments or original, and
  `details` are `None`). `details`
  are `Details { title, description, tags, collections, fields, files }` read with the
  item: tags and collections with their id, name and path (`PathStep`s), the collections
  being the regular ones the item is filed in (a smart collection is a query, and is never
  among them), and `fields`
  every field, listed by `details_fields(item, fields)` (`hoard_core::viewer`, which the
  developer client shares): `rating`, `artist`, `album`, `source`, `date`, then the custom fields
  as `GET /api/fields` orders them, then `added` and `changed`. Each `DetailsField` has
  its `key`, a custom field's `name`, its `kind` (`FieldKind`: `Text`, `Url`, `Number`,
  `Rating`, `Date`, `YesNo`, `Choice`, `Moment`; the source's is `Text`), its `value`
  (`None` where the item has none; a `DetailsValue` typed by the field's type: `Text`,
  `Url`, `Number`, `Rating`, `Date`, `YesNo`, `Choice { name }`, `Moment { ms, by }`
  with the user's name), `editable` (true for the first five and for a custom field
  read, false for `added`, `changed` and a value typed from its JSON), a choice field's
  `choices` by name and the `link` it opens (`link_of`: for `source` and a `Url` field,
  the value when it is an `http` or `https` address, or with `https://` before it when
  its scheme was left off, by the rule of [Editing an item](#editing-an-item)). A field
  of a type this build does not know is left out. The custom fields are read once per
  viewer, again at a `fields_changed`, a `reset` and an edit answered `Refused`, again
  when an item has a value for a key they lack, and, while the last read of them
  failed, with each read of an item; if they cannot be read the viewer is still
  `Ready`, and each custom value the item has is typed from its JSON (`Text`, `Number`,
  `YesNo`) with no `name` and cannot be edited.
  `files` is kind, type name, size, dimensions and length of that file, how many
  pages, versions (all pages', originals not counted) and attachments the item has, and
  `original` (`DetailsOriginal`: its type name and size) when the first page has one.
  - **Following the grid.** The viewer holds the grid's inner state, not its
    `GridModel`: the app keeps the model while it uses the viewer, since a dropped model
    stops the grid's reads. It reads the tile at its position; while that is `Waiting` it
    looks again at each change of the grid. Each open viewer has one tile wanted on the
    grid, set at every step and loaded or not (`viewing`, by the viewer, removed when it
    is dropped): its page and the pages either side are read besides what the app shows,
    kept from eviction, and never replace the app's `show`; one viewer's step or drop
    leaves another's. A read of that page that fails makes the viewer `Failed` with the
    grid's reason (`NoAnswer`, can be retried), and `retry()` asks for the page again.
    The item shown is fixed by the tile found, not by the position: while a viewer is
    open **nothing moves**, so a notice made by this device does not reload the grid but
    is met as another device's is, but for the items this device's commands took out,
    which keep their places (the pages of the loaded items it names read again in
    place, those found gone keeping their places too, `may_have_changed` when one moved
    or is not loaded; this device's
    `tags_changed` is left alone), and only `count` and `has_next` follow the grid. A new order, a
    search, or a reload of a place another device changed may still move the grid under
    the viewer, which keeps its position and the item it shows until it steps; what
    departed keeps its place over a reload. `count` is `None` until
    the grid's count is known (and for one item); `tile`, `tile_after`, `has_previous` and
    `has_next` follow the position. When the last viewer is dropped, a grid with items
    departed takes them out and reloads. A position past the last item, as a tile
    opened or a `go(n)`
    given before the count is known, becomes the last item once it is (only an empty
    grid is `Gone`). `next()`, `previous()` and `go(position)` (clamped likewise; nothing
    for one item) begin a step: the item is the new tile's at once and its read starts.
    Each step counts, an answer to an earlier step is dropped, and so is one to an
    earlier read of the same step.
    A viewer has at most two reads of its item out (`READS_OUT`), so that fast stepping
    does not open more connections than the library takes: a read wanted while two are out
    waits for the end of one, and is then of the item shown at that moment, so items
    stepped over are not read. A read counts from when it is wanted: the answer to one
    begun before an edit's answer is dropped while the read after it still waits.
  - **What may have changed.** The viewer holds its own `Subscription` to the library's
    shared stream. An `items_changed` naming the current item or of many, `reset`, and a
    `tags_changed`, `collections_changed`, `fields_changed` or `me_changed` read it again
    and replace its file and details in place; a failure of that read leaves what is
    shown, and the read stays owed: it is made again at the stream's next event or change
    of connection, and at `retry()` (owner's choice, 2026-12-18). A 404 is `Gone` and an
    item in the Trash `Trashed`, and `next()` and `previous()` still
    move on; a notice naming such an item reads it again, and if it is there and not
    trashed (or the grid is the Trash) the viewer is `Ready` again. The answer to a
    command on the state of the item shown, well or not, reads it again too, with no
    notice needed. Other notices are the grid's. `retry()` clears a failure, reads the item
    again and reloads the grid if its first read failed.
  - **Editing** (`hoard_core::viewer`). `add_tag(item, TagToAdd)`,
    `remove_tag(item, tag)`, `set_field(item, key, DetailsValue)`,
    `clear_field(item, key)`, `file(item, collection)` and `unfile(item, collection)`
    answer `Result<(), EditError>` once the library has answered; their rules are those of [Editing an item](#editing-an-item). The command
    checks the value at its first poll (`check_tag_name`, `change_for`, the one-change
    body of `PATCH /api/items/{id}/fields`; `add_tag_change` and `remove_tag_change` for
    `PATCH /api/items/{id}/tags`), against the custom fields read, and finds the active
    library's client, which must be the viewer's library (`NoLibrary` otherwise). It then
    queues the edit by item, with its place in the library's order of commands, and, where the state shows that item, lays it over
    `details` at once (a tag added is not). One task of the core's own per item sends
    the queue one request at a time and answers each command through a channel, so
    dropping the command's future, a step and dropping the viewer stop no edit. An
    answer takes the edit from the queue, puts back from the last read what a failure
    changed, marks the custom fields to be read again after `Refused`, and, where the
    state shows the item, drops a read begun before it and reads the item again. Each
    read of an item lays the item's edits not yet answered back over what it read. A 403
    is `NotAllowed`, a 404 `Gone` (`Refused` for `file` and `unfile`, being of the
    collection), a 400 `Refused`, no connection, a time limit, a lost
    connection or a 5xx `NoAnswer`, anything else `Failed`. `ViewerItem::title` follows
    `details.title`, else the file's name; on a step to an item with a title edit out, the
    tile's item takes the edit's title at once, and so does an item with no `details` (in
    the Trash, or not read yet) when the edit is taken. `field_kind(key, fields)` is the kind
    `set_field` takes for a key.
  - `watch(listener)` and `unwatch(id)` take a `ViewerListener` as the grid's do. Dropping
    the viewer stops its tasks and starts no read; the edits it took are still sent.

- `uploads()` is the `UploadQueue` (`hoard_core::upload_queue`): one for the core's
  life, kept in memory only, never resumed after the app quits. `add(paths, options)`
  takes files and folders in any mix and `add_image(name, png, options)` a pasted
  picture (its name is the app's text); both answer at once, `AddError::NoLibrary` with
  no active library or no token. Folders are read through on a blocking thread before
  their rows appear: a folder's entries by the bytes of their names, folders read where
  they stand, names starting with `.` and symlinked folders passed over, symlinked files
  taken; a path that cannot be read, a path given on its own that is neither a file nor
  a folder (a FIFO, a socket, a device: never opened; owner's choice, 2026-12-18, with
  `uploads-hardening`), and every path of an add whose blocking read could not run, is
  a row `Failed { Unreadable, can_retry: false }`.
  A folder's walk takes only the files whose extension, case ignored, is one of a
  picture, a video or a sound (the set's and the convertible formats': `jpg`, `jpeg`,
  `png`, `webp`, `avif`, `gif`, `heic`, `heif`, `jxl`, `tif`, `tiff`, `bmp`, `mp4`,
  `m4v`, `mov`, `mkv`, `webm`, `avi`, `mpg`, `mp3`, `m4a`, `ogg`, `opus`, `flac`, `wav`,
  ...; the list is `walk::MEDIA_EXTENSIONS`); any other file inside a folder, one with
  no extension included, is passed over and counted in the batch's `passed_over`, and so
  is a dangling symlink whose name is not media (one whose name is media is an
  `Unreadable` row). A path
  given on its own is always sent, whatever its name, and the library judges it ([decision 0079](../decisions/0079-a-folders-walk-takes-only-media-extensions.md), owner's
  choice, 2026-12-18, over passing over a list of extensions that are never media, and
  over sending every file).
  Calls are handled in the order made. `AddOptions` is the regular collections (ids),
  the tags (`TagToAdd::Existing { id }` or `New { name }`, which the server makes) and
  the client's time zone, sent with each commit. A row keeps the library's client it was
  added to and goes on after a switch. One worker takes the first waiting row, makes its
  upload (metadata `filename`, and `filetype` `image/png` for a picture), sends it with
  the core's `Uploader` and commits it; the files go up one at a time, in the order
  added. `watch(listener)` and `unwatch(id)` take an `UploadListener`
  (`on_change(state)`, `on_batch_finished`). The state is an `UploadListState`: `rows`
  (`UploadRow` with `id`, `name`, `size` and a state: `Waiting`, `Uploading { sent }`,
  `Processing { conversion }`, `Added { item }` (`None`: an item purged before it was ready),
  `AlreadyHeld { item }` (`None`: an item the user cannot see) or `Failed { reason, can_retry }`), `batch` and `busy` (anything waiting,
  uploading or processing, and any call of `add` or `add_image` whose rows are not
  appended yet; such a call joins the running batch, or starts one). `busy` keeps a
  batch open; whether a quit would interrupt anything is whether a row is `Waiting` or
  `Uploading`, as a `Processing` row is committed and finishes on the server. A row is `Processing` from its
  commit until the item the commit names is [ready](server.md#items) (one state for the
  commit request and the wait after it, which the user sees as one). A commit's `added` then makes it `Added`;
  `existing` and `restored` make it `AlreadyHeld`, so a file whose bytes a processing
  item already holds (another device's, or another row of the same batch) stays
  `Processing` until that item is ready, and the batch waits for it; `hidden` is
  `AlreadyHeld { None }` at once; an outcome this build does not know is `Added` with
  its item, else `AlreadyHeld { None }`. **Waiting for ready** ([decision
  0057](../decisions/0057-an-item-appears-once-its-thumbnails-are-made.md)): the worker
  hands the committed row to the waiter of its library (`upload_queue::wait`) and goes
  on to the next row. There is one waiter per library with rows waiting, a task that
  holds a `Subscription` to that library's shared stream (`Shared::streams`, by the
  library and device the row was added under), the library active or not; it starts
  with the first such row, opening the subscription before any read, and ends, letting
  go of it, when none of its rows waits; once the `UploadQueue` is dropped, its waiters stop
  and none starts. It reads the item (`GET /api/items/{id}`, with
  the row's client) once just after the commit, so a notice published before the
  subscription is not missed; when an `items_changed` names it; at a `reset` and when
  the stream connects; and, while the stream is not connected, at each `Retrying`, the
  stream's own failed attempts to reconnect; and when an `item_refused` names it. Reads
  at one moment run one after another. It keeps no timer of its own. The read, not the
  event's reason, decides how the row ends, so a refusal told live and one missed while
  the stream was down end the same way. A record with `processing: false` settles the
  row as the commit's outcome says. A 404 (the item purged while processing, after a
  `PATCH` put it in the Trash) makes it `Added { item: None }`: it was added, and there
  is nothing to show, so the app offers no Show for it. A 410 (the item
  [refused](server.md#from-a-file-to-a-ready-item)) fails it with the code's reason:
  `not_media` is `Failed { NotMedia, can_retry: false }`, `not_convertible` is
  `Failed { NotConvertible, can_retry: false }`, and a code this build does not know is
  `Failed { Refused { status: 410, detail }, can_retry: false }` (the body's message, or
  the refusal in words); a row waiting on a processing item another upload made (a
  commit's `existing`) fails the same way. A `converting` event for the item sets
  `Processing { conversion: Some(Conversion { done_ms, total_ms }) }` on each row
  waiting on it, with no read ([server.md](server.md#events)), and a row handed to the
  waiter while another row waiting on its item shows a conversion takes it at once; any
  other processing row has `conversion: None`. A read that fails (no answer, a 5xx) is
  owed: the row is read again at the next update of any kind its subscription gives,
  any event (a `job` included) or connection change, since the server tells a refusal
  once and no `items_changed` follows a refused item. An `existing` after a lost commit (shown as
  `Added`) waits the same way. A stream that ends (`Connection::Ended`, the server
  refusing it with a 401) fails each row waiting on it
  as `Failed { DeviceRevoked, can_retry: false }` (owner's choice, 2026-12-11, with
  `upload-waits-ready`); through a paired library's `Connection::Unpaired`, which is
  [not for good](#addresses), and through any other refusal, which is `Retrying`, the rows
  wait on, and settle when the stream is back. `UploadFailure` is `Unreadable`, `NoAnswer` (the send gave up,
  or a commit's answer was lost), `Interrupted` (the library no longer has the upload),
  `TooLarge` (413), `NotAllowed` (403), `DeviceRevoked` (401), `NotMedia` and
  `NotConvertible` (the library refused the file after its commit because it is not
  media Hoard takes, or because it could not read or convert it), `Refused { status,
  detail }` (another refusal) and `Failed { detail }`; `NoAnswer`, `Interrupted`,
  `DeviceRevoked` of a row being sent, `Failed` and an `Unreadable` file that failed while sending can be retried; a path
  that could not be read at all, and the other refusals, a 5xx included, cannot. A file that
  fails while it is sent (unreadable, or changed) has its upload deleted, best effort,
  so a retry uploads it afresh. A row remembers the length and modification time of the file its upload was made from; a retry that finds the file changed since drops the held upload and makes a new one. A commit answered 408 or 429 is `NoAnswer` and can be
  retried; it did not make the item. A commit
  refused with a 5xx is treated as
  one whose answer was lost: `NoAnswer`, since the server may have failed after it made
  the item and a proxy's 502 or 504 may follow a commit that was made. `retry(row)` puts
  a failed row that can be tried again at the end of the queue: it resumes its upload if
  the server has it. After a commit that may have arrived, the retry finds the upload
  still there (the commit never arrived: it commits again) or gone (the commit used it
  up: `Gone` from the send, or the commit answers `not_found` or `upload_expired`; the
  row uploads again). Without a lost commit before it, either answer makes the row
  `Failed { Interrupted, can_retry: true }`, its upload dropped.
  Only in the second case is the commit's `existing` shown as `Added`, the item the lost
  commit made; in the first it is `AlreadyHeld`, the item being another's. `cancel(row)`
  removes a waiting row, or one being sent, which stops the worker on it, starts the
  next and deletes the partial upload from the server, best effort; a row being
  processed has no Cancel. `cancel_all()` does so to every waiting and uploading row;
  `forget_finished()` removes the added, already-held and failed rows, deleting the
  upload a failed row still holds from the server, best effort. A **batch** is
  everything added while anything was waiting, uploading or being processed; a row added
  or retried while nothing is busy starts a new one. `BatchProgress` is `files`
  (cancelled rows not counted), `finished`, `failed`, `bytes`, `sent` (a processing,
  finished or failed row counts its size), `finishing` (every byte of
  the batch sent, some row still `Processing` and no `add` still being read, for the app to say so rather than sit
  at a full bar), `passed_over` (files a folder's walk passed over in this batch) and
  `seconds_left`: the unsent bytes over the rate of the
  ten seconds before now, rounded up. The rate is of the bytes PATCHes carried, not of
  rows finishing, failing or leaving (those change the unsent bytes, not the rate; the
  first progress report of a send, the server's offset on resuming, carries none). It is
  `None` until two seconds of sending were seen and at a rate of zero, so it falls to
  `None` when sending stalls: while busy the core recomputes it once a second and
  announces it when it changes. Its figures stay after the batch ends, until the next
  starts. When nothing is left to do, `on_batch_finished` of every `UploadListener` is
  called once with a `BatchSummary` (`added`, `already_held`, `failed`, `cancelled`,
  `passed_over`), after the state that shows it; a batch in which every row was cancelled
  ends too, with `cancelled` counted, and so does an add whose folders held nothing but
  files passed over, which makes no row and says so in `passed_over`. `passed_over` sums
  every add of the batch and starts at 0 with the next. `collection_tree()` reads the active library's regular
  collections whole, every page of each level, depth first in manual order, as
  `CollectionNode` with `id`, `name`, `parent` and `path` (the names above it); smart
  collections are left out, and their children not read (the server makes none there)
  (`CollectionTreeError`: `NoLibrary`, `NoAnswer`, `Failed`). The free function
  `measure_paths(paths)` counts each path for Add With Options: a `Measured` with `path`,
  `files`, `bytes` and `folder`, by the walk an add reads folders with (so names starting
  with a dot, symlinked folders and files that are not media are passed over as an add
  passes them over, and left out of `files` and `bytes`; a path given on its own, or one
  that cannot be read, counts as one file). It reads the disk and blocks: a
  platform calls it off its main thread. Rust-only,
  `set_upload_settings`, for tests. A cancel while a row's upload is
  being made lets the call finish and then deletes the upload it made.

- `query_editor(units)` is the `QueryEditor` (`hoard_core::query`). Every position in a
  query text that crosses the bindings (a cursor, a mistake's span, what a suggestion
  replaces, a bold run) is in the unit the app names when it gets one, `TextUnits`:
  `Utf8` bytes, `Utf16` code units or `Chars` (owner's choice, 2026-12-09, with
  `core-query-editing`). A position inside a character, or between the two units of a
  UTF-16 pair, is moved back to its start; one past the end is the end. The editor reads
  the active library at each call, so it follows a switch; the one thing it keeps is the
  fields list below. It checks and suggests:
  - `check(text)` is a `QueryCheck`: the `mistakes` (`Mistake`: a `TextSpan`, a
    `MistakeKind`, `unfinished`) of `hoard_query::parse`, and a `state`: `Wrong` when any
    mistake is not unfinished, else `Incomplete` when any is, else `Good`. `MistakeKind`
    is the syntax's seven reasons and the library's, as `hoard_api::MistakeReason`,
    `TooLong` (a grid's search over the server's 4096 bytes), and `Other` for a reason this build does not know. Syntax only: the library's mistakes
    come with a search, and the Rust-only `check_answer(text, mistakes)` turns those of
    an `invalid_query` (byte spans) into the same `QueryCheck`, for the view-model that
    runs searches.
  - `suggest(text, cursor, limit)` completes the word at the cursor, from
    `hoard_query::expected_at`. Nothing is suggested when nothing is typed, or when neither
    a tag nor a key may be typed there; a value is never suggested yet. Tags come first
    (`GET /api/tags/suggestions`), then keys, `limit` in all: the built-in keys, the
    keywords and the custom fields' keys (`GET /api/fields`, read with the tag lookup
    unless the editor holds the list, the two requests made together) whose folded form starts with
    what is typed. A `Suggestion` has `shown` (a tag's name, its alias when one matched,
    or the key), `bold` (the run of `shown` that matched), `replacement`, `replaces` (the
    word's whole token, else what was typed of it) and a `SuggestionKind`: `Tag { id,
    name, parent, item_count, alias }` or `Field { key, name }`. A tag's replacement is
    its name, never the alias, quoted and escaped when the language needs it or the
    typed word was quoted; a key's is `key:`. Inside quotes only tags are suggested.
  - `suggest_tags(text, limit)` is the tag lookup alone, for a field that takes one
    tag's name (Add With Options): the replacement is the plain name and `replaces` the
    whole text.
  - Both ask the library for a text however long, and find no tag when it refuses the
    text (a 400). A text too long for a request's address (about 64 KB) gets no such
    refusal: the call answers `Failed`.
  - When the fields cannot be read, `suggest` answers the tag suggestions and the
    built-in keys without the custom ones; the editor keeps the active library's fields
    list while that library's shared event stream is connected, and drops it on
    `fields_changed`, a `reset`, a lost connection or a switch of library (owner's
    choice, 2026-12-15, with `change-notices`). A list read before such a drop is not
    kept if it answers after it.
  - Both `suggest`s fail with a `QueryEditingError`: `NoLibrary`, `NoAnswer`, `Failed`.

Every record and error a view-model exports is its own type, converted from `hoard-api`
in Rust, and a role or kind this build does not know is `Other`.

The HTTP trait below is the one in `hoard-core`, in its module `http`. The other shapes
are simplified: they show the form, first run on the owner's phone (Pixel 11 Pro, Android
17, UniFFI 0.33.0, 2026-12-07). How the library gets into the app is
in [android.md](android.md#building-the-core-in).

### The HTTP trait

```rust
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait HttpClient: Send + Sync {
    /// The whole exchange within `timeout`; the whole response in memory.
    async fn send(&self, request: HttpRequest, timeout: Duration)
        -> Result<HttpResponse, HttpError>;
    /// Returns once the response head has arrived. The core pulls the body.
    async fn open(&self, request: HttpRequest, timeouts: StreamTimeouts)
        -> Result<OpenResponse, HttpError>;
}

pub struct HttpRequest {            // uniffi::Record, as are the other structs
    pub method: HttpMethod,         // Get, Head, Post, Put, Patch, Delete, Options
    pub url: String,
    pub headers: Vec<HttpHeader>,   // { name, value }, in order, repeats kept
    pub body: Vec<u8>,              // empty: no body
}
pub struct StreamTimeouts { pub head: Duration, pub idle: Duration }
pub struct HttpResponseHead { pub status: u16, pub headers: Vec<HttpHeader> }
pub struct HttpResponse { pub head: HttpResponseHead, pub body: Vec<u8> }
pub struct OpenResponse { pub head: HttpResponseHead, pub body: Arc<dyn ResponseBody> }

#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait ResponseBody: Send + Sync {
    /// The next chunk, never empty, or `None` once the server has completed the body.
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError>;
    /// The core calls this when it stops reading, finished or not. Never blocks.
    fn release(&self);
}

#[derive(Debug, Clone, uniffi::Error)] // and `Display` and `std::error::Error`
pub enum HttpError {
    /// No connection was made: refused, unreachable, the name did not resolve, or TLS
    /// failed. Nothing reached the server.
    Connect { detail: String },
    /// A time limit the core set passed.
    Timeout { detail: String },
    /// The body was released while a read was waiting.
    Cancelled,
    /// The connection failed after it was made: the server may have acted on the request.
    ConnectionLost { detail: String },
    /// A response arrived that the core cannot use. Raised by the core, not the platform.
    Protocol { detail: String },
    /// Anything the platform did not classify, a request it could not form included.
    Unexpected { detail: String },
}
```

`rust, foreign` lets both Rust and Kotlin implement a trait (`foreign` alone admits
only Kotlin; `with_foreign` is its deprecated spelling). `Duration` is a
`java.time.Duration` in Kotlin.

#### The contract

Every implementation follows it, and [the contract suite](#the-contract-suite) checks
each point. The owner settled the time limits, redirects, retries, the end of a stream
and cancellation on 2026-12-08
([decision 0021](../decisions/0021-the-http-contract.md)).

**Requests and responses.**

- The methods are the six the API uses and `OPTIONS`, which tus's discovery request
  needs ([decision 0050](../decisions/0050-the-http-trait-carries-options.md)).
- A status such as 404 or 302 is a response, not an error.
- The request's method, headers and body reach the server as given; header names
  compare without regard to case, and a repeated name keeps its values' order. The
  platform owns
  `host`, `content-length`, `transfer-encoding` and `connection`; the core does not set
  them. The platform may add others, such as `user-agent` and `accept-encoding`.
- A content encoding the platform asked for is decoded before the core sees the body;
  one it did not ask for is passed through.
- Response header names arrive in lower case, and the values of a repeated name in the
  order received. Different names may arrive in any order (reqwest groups them by
  name).

**Time limits.** The core sets them on every call; no platform default applies.

- `send` finishes within `timeout`, counted from the call to the last byte of the body,
  connecting and the request's body included, or fails with `Timeout`.
- `open` returns the head within `timeouts.head`, counted from the call, or fails with
  `Timeout`.
- Each `next_chunk` call fails with `Timeout` when no byte of the body arrives for
  `timeouts.idle` while it waits. Bytes that arrived while the core was not reading are
  returned at once. A quiet event stream therefore lives as long as the server's
  keep-alives arrive within `idle`. The event stream's limits are a 10-second head and a
  45-second idle, three keep-alives (owner's choice, 2026-12-09, with `core-events`).
  The server sends a keep-alive comment after 15 seconds with nothing else to send
  ([server.md](server.md#events)), so `idle` for the event stream is set above that.
- Connecting is limited to 10 seconds on both platforms, inside the call's own limit.
  A connect that times out is `Timeout`.

**Redirects and retries.**

- A 3xx is returned as a response; the platform never follows it.
- The platform sends a request at most once. The one exception is a request it knows
  was never written, such as one whose pooled connection was found closed before use.
  Android's client adds one more: a `GET` or `HEAD` that went out on a kept connection
  and lost it before an answer's head came is sent once more, on a new connection
  ([android.md](android.md#the-http-trait-in-kotlin)). It is safe to repeat, and the
  server closing an idle connection cannot otherwise be told from it
  ([decision 0104](../decisions/0104-android-repeats-a-read-on-a-dead-connection.md)).
  Every other retry, and every reconnect of a stream, is the core's. (The Android app's
  check of a library that does not answer is a request of the app's own, not a retry:
  [android.md](android.md).)

**How a response ends.**

- `next_chunk` returns `None` only when the server completed the body by its framing:
  its `content-length` reached, or the last chunk of a chunked body. A body that ends
  any other way fails with `ConnectionLost` once the chunks that arrived are returned.
- `send` never returns a shortened body: it fails with `ConnectionLost` instead.
- After `next_chunk` returns `None` or an error, the core does not call it again.
- A body delimited only by the connection closing cannot be told from a lost one, so
  its end is `None`. Hoard's server always frames its bodies.

**Cancelling.**

- The core cancels `send` or `open` by dropping its future, at any stage: connecting,
  writing, waiting for the head, or reading `send`'s body. The platform abandons the
  exchange and closes the connection, so the server sees it close promptly (the suite
  allows two seconds).
- A call that ends in `Timeout` abandons the exchange and closes its connection, as a
  cancelled one does; so does a `next_chunk` that ends in `Timeout`, before any
  `release`. After `open` times out no body exists to release, so this is the only
  thing that closes it.
- `release` never blocks and may be called more than once. It closes the connection if
  the body is unfinished, and a `next_chunk` waiting at that moment fails with
  `Cancelled`.
- A `next_chunk` future the core drops part-way leaves the body unusable: its bytes may
  be lost. The core releases the body after it.

**Errors.** Which platform failure becomes which `HttpError` is part of the contract:

| What happened | Result |
|---|---|
| Any status | `Ok`, a response |
| No connection was made (refused, unreachable, name not resolved, TLS failed) | `Connect` |
| A time limit passed, connecting included | `Timeout` |
| The connection failed or closed after it was made, before the response was complete | `ConnectionLost` |
| The body was released during a read | `Cancelled` |
| A request the platform cannot form (a URL that does not parse); anything else | `Unexpected` |

- The core raises `Protocol` itself and shares the type.
- `HttpError` implements `From<uniffi::UnexpectedUniFFICallbackError>`, mapping to
  `Unexpected`. That is how an exception the implementation did not classify arrives;
  observed with an `IllegalStateException` thrown in Kotlin. The Kotlin implementation
  does its mapping in one place ([android.md](android.md#the-http-trait-in-kotlin)).

#### Implementations

- **`ReqwestHttpClient`**, behind the cargo feature `reqwest`, is the desktop's. It is
  built with redirects and retries off, the 10-second connect limit and no proxy (a
  proxy from the environment would not reach a server on the local network or the
  tailnet), keeps an idle connection 20 seconds, under the server's 30, so that a request
  rarely meets one the server is closing, applies the call's limits itself with tokio's timers, and must be polled on
  a tokio runtime, the core's own. It speaks plain HTTP/1.1 only: TLS, and HTTP/2 with
  it, come with the first slice that needs HTTPS (issue #31). `unix_socket(path)`
  builds the same client bound to the bundled server's local socket
  (`ClientBuilder::unix_socket`), where the peer is the library's owner.
- **`LocalHttpClient`**, behind the cargo feature `local-pipe`, is `unix_socket`'s
  counterpart on Windows: `named_pipe(name, server)` goes to that pipe whatever the URL's
  host, and checks at every connection, before it sends anything, that the pipe is
  `server`'s ([windows.md](windows.md#the-local-pipe)). It is hyper-util's client, which
  reqwest is built on too, with a connector of Hoard's own, and shares the streamed body's
  code with `ReqwestHttpClient`. Plain HTTP/1.1, no redirects, and no retry but of a request
  never written. An idle connection is kept 20 seconds, under the server's 30. A pipe that
  is another's or is not there is `Connect`; one that stays busy for the 10-second connect
  limit is `Timeout`. Only the pipe itself needs Windows: the client is built on every
  system, over TCP for the contract suite. A server that was started again is another
  process, so its app makes a new client.
- **An upload's bytes have connections of their own**, in both desktop clients: each holds a
  second client, built the same way, with its own pool, and sends through it each request
  whose `content-type` is `application/offset+octet-stream`. The server refuses a chunk
  before it reads it, and closes. A pipe (found 2026-12-28) and Windows's TCP (found
  2026-12-29, CI) take a large write whole, so hyper holds a chunk that nobody read as sent
  and gives the connection its next request, which is lost. Kept apart, only another chunk
  can follow on that connection; one sent at once after a refused one may be lost, and the
  uploader waits first, and tries again. Uploads still use their connection again, so no
  system is slowed.
- **`MemoryHttpClient`**, behind the cargo feature `http-testing`, plays a scripted
  server's routes without a socket. A URL on `127.0.0.1`, `::1` or `localhost` reaches
  the scripted server on its port, nothing listening there is a refused connection,
  and any other host is a name that does not resolve. It passes every case, and the
  core's own tests use it. It is a model, not a network: a script's waits elapse only
  while it is being read, and a script that runs out without finishing ends its body.
- **`GatedClient`** and **`RequestGate`**, in the same module, are how the core's tests
  force an order. `GatedClient` wraps any client, logs each request as `METHOD path`,
  and holds the `send`s that match a rule (`hold(method, path_ends_with, At::Send |
  At::Answer)`, before the request goes or after its answer has come back) and, with
  `hold_opens`, the `open`s. Each rule returns a `RequestGate`: `reached(n)` waits for
  the `n`th request to arrive, `release()` lets the earliest held go, or the next to
  arrive, `open()` lets every one go,
  `passed(n)` waits for `n` to have gone. A wait that does not end in `HANG` (60 s)
  panics, on tokio's timer, so
  the gate is not for `start_paused` tests. They
  are not exported through the bindings.
- **`OkHttpHttpClient`**, in the Android app, is Android's. How it meets the contract,
  and what OkHttp needed beyond its settings, is in
  [android.md](android.md#the-http-trait-in-kotlin).
- The Android library the app ships is built with none of these features, so it links no
  reqwest and no hyper; it links tokio, which the core's runtime needs. Only the app's
  `httpTesting` build type, never shipped, enables `http-testing`.
- The core reads a body through its own wrapper, `Body`. Dropping the wrapper calls
  `release`, because dropping the last Rust reference to a Kotlin object frees its
  handle and tells the object nothing. The wrapper also releases after the end, after
  an error, and after a read it dropped, and then calls the platform no more.
- Bytes are copied each way (`Vec<u8>` is a Kotlin `ByteArray`). A 4 MiB request body
  answered by a 4 MiB response took 217 ms from the phone to the desktop and back over
  Tailscale, 1 MiB took 124 ms and 64 KiB took 19 ms, network included (the second of
  two runs of each size). The binding layer does not limit upload chunks of a few MiB.

#### The contract suite

One set of cases, written in Rust, checks any `HttpClient` against the contract, Kotlin
ones included. It is in `hoard-core` behind the cargo feature `http-testing`, which the
shipped app never enables.

- A case plays a **script** on a server: for each path, steps such as send the head,
  send a chunk, wait, wait for a gate the case opens, finish the body, drop the
  connection, hang. A head without `content-length` makes a chunked body. The server
  logs each request it received and when the client closed or abandoned the
  connection. `ScriptedServer` listens on `127.0.0.1` inside the library, and with
  `local-pipe` on Windows on a pipe named for its process and port too;
  `MemoryHttpClient` plays the same scripts without the socket, so the cases serve
  both. `Route`, `Step`, `RecordedRequest`, `ScriptedServer`, `MemoryHttpClient`,
  `GatedClient` and `RequestGate` are public, for the core's own tests.
- The cases cover [the contract](#the-contract) above, with these limits:
  - Nothing on loopback reliably provokes a connect that times out, or lets a case
    cancel while connecting or while the request is being written. Those are untested.
  - The server is one address, so a client that retries over another route is not
    caught.
  - `compressed_response_arrives_decoded` exercises decoding only in a client that asks
    for compression. No Rust client does; OkHttp does, and it was shown to bite
    there ([android.md](android.md#the-http-trait-in-kotlin)).
    `unrequested_encoding_is_passed_through` runs for all.
  - Every case that cancels or releases keeps the body alive until the server has seen
    the connection close: dropping a Kotlin object tells it nothing.
- A case shows that **no further request came**, such as a retry, with a sentinel:
  every case's server answers `/sentinel`, and once the requests it expects have
  arrived the case sends a sentinel request through the same client and fails unless
  exactly those came before it and it came last. That catches a client that retries
  before it answers the call that failed, as a retry inside the call does; a request a
  client sends after the call returned is not caught.
- A case waits for what the server records (a request, a gate reached, a close), or
  for what the client returns. Only the cases of a time limit measure time: the
  exchange limit of `send`, the head and idle limits of `open`, how soon a cancelled or
  released exchange's connection closes, and that `release` does not block. Where the
  client's state cannot be seen from the server, such as whether a cancelled `send` had
  read the head yet, the case's check holds whichever state it is in. A read it means
  to interrupt is started and polled once before the release or drop, which leaves a
  Rust client's read waiting; for OkHttp's it then waits for the `ReadProbe` (below).
- The suite is two functions, exported through the bindings (with `proof_answer`, what a
  paired library answers `POST /api/prove`, for a test's stand-in library):

  ```rust
  pub fn http_contract_cases() -> Vec<String>;
  pub async fn run_http_contract_case(name: String, client: Arc<dyn HttpClient>,
      probe: Option<Arc<ReadProbe>>)
      -> Result<(), HttpContractFailure>; // Failed { detail } or UnknownCase { name }
  ```

  Three cases release, cancel or drop while the client is blocked in a read. A Rust
  client's first poll takes the read to its wait. A client that reads on a thread the
  case cannot see into, as OkHttp does, is given a `ReadProbe`, one for each case, and its
  test build calls `reading()` as it begins to block in a read; those cases wait for
  that before they go on.

  A case starts its own scripted server, drives the client it was given, and reports
  what broke the contract. It runs on a tokio runtime of the testing module's own; the
  caller only awaits it. Every case finishes within 150 seconds, a bound on a hang; most take
  a few.
- **From Rust**, `hoard-core`'s tests (`tests/http_contract.rs`) run every case
  against `MemoryHttpClient`, `ReqwestHttpClient` and `LocalHttpClient` through these
  functions, one test per case and client, and check that the list of tests matches
  `http_contract_cases()`. `LocalHttpClient` runs them over TCP (`local_over_tcp`) and, on
  Windows, over the scripted server's pipe (`local_over_pipe`). Over the pipe
  `unresolvable_name_is_connect` is left out: the client resolves no name.
  `tests/local_pipe.rs` has what only a pipe can show: whose it is, one that is busy or not
  there, a request given up on while it is written, and a request made at once after an
  early answer to a large `PATCH`. The crate enables all three
  features for its own tests through a dev-dependency on itself.
  `tests/http_contract_breakers.rs` shows that the suite fails clients that each break one
  rule, for that reason.
- **From Kotlin**, the app's `httpTesting` build type builds `hoard-core` with
  `--features http-testing` and generates its bindings from that build, and a JUnit
  test calls `runHttpContractCase(name, client, probe)` with the OkHttp client for each name in
  `httpContractCases()`, failing on an `HttpContractFailure`
  ([android.md](android.md#the-contract-suite-from-kotlin)). Each call crosses the real
  binding layer, so cancelling goes the way it goes in the app: the Rust case drops
  the call and UniFFI cancels the Kotlin coroutine. It runs on the host's JVM in
  `cargo xtask check` and whenever CI's `android` job runs, and ran once on the owner's
  phone; every case passed in both,
  with the timing margins (two seconds for a connection to close, half a second for
  `release`) unchanged (2026-12-08).
- `run_http_contract_case` is awaited by an executor that is not tokio's, and makes its
  case's timer inside the task it spawns: made outside a runtime, a tokio timer panics.
  The first run from Kotlin found that; `tests/http_contract_outside_tokio.rs` awaits
  it from a plain thread.

### Async functions and the runtime

Every exported async function spawns its work on the core's runtime and awaits the task.
The future that Kotlin's coroutine machinery polls is only that wait, and dropping it
aborts the task:

```rust
#[uniffi::export]
impl Core {
    pub async fn fetch(&self, url: String) -> Result<Thing, ClientError> {
        let http = self.http.clone();
        // The work returns `Result<Thing, ClientError>`; a task that failed is
        // `TaskFailed`, which `ClientError` carries as `Internal`.
        self.run(async move { /* the work, on the core's runtime */ }).await?
    }
}

impl Core {
    fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> impl Future<Output = Result<T, TaskFailed>> + Send + 'static {
        AbortOnDrop(self.runtime().spawn(work)) // a JoinHandle that aborts when dropped
    }
}
```

- The work ran on the core's threads. The calling coroutine resumed on its own
  dispatcher, which was the main thread in the spike.
- `hoard_core::runtime::Core` has this shape: `run` spawns at once and returns the wait;
  a task's failure is `TaskFailed`, which `ClientError` carries as `Internal`;
  `block_on` is for Rust callers with no executor of their own, such as `hoard-dev`.
  The bindings do not export `Core`; their entry point is `HoardCore`.
- A task that panics gives its caller a typed error carrying the panic's message,
  `Internal` from the API client and `Failed` from the exported view-models, and the core
  goes on (owner's choice, 2026-12-09, over resuming the panic in
  the caller, which Kotlin would see as an unchecked `InternalException`). A task whose
  runtime stopped under it gives the same error.
- Cancelling the calling coroutine drops the Rust future; the task was gone 2 ms later.
  When the task was waiting on HTTP, the Kotlin implementation's coroutine was cancelled
  in turn and the OkHttp call with it, 14 ms after the cancel, and the server saw the
  connection close.
- UniFFI's `async_runtime = "tokio"` attribute, which lets the exported future use tokio
  directly, also worked. It is not used: the work then runs on whichever Kotlin thread
  polls it, which is what "the core owns its runtime" rules out.
- The core holds the runtime in an `Option` so that its `Drop` can take it and call
  `shutdown_background`: dropping a runtime on a thread that is inside one panics.
- For the crate's own tests, a test-only `Core::paused()` runs on tokio's paused clock
  (owner's choice, 2026-12-11, over letting `Core` run on the caller's runtime): a
  current-thread runtime, started paused, driven on a thread of its own, so `run`,
  `spawn` and `spawn_detached` work as on the real one. Once every task on it is idle
  the clock jumps to the next timer, so a backoff takes no time, and
  `core.run(tokio::time::sleep(d))` ends only after every timer due before `d` has
  fired: the sentinel for "no further attempt". A test that waits on a real socket
  stays on `Core::new()`, since the clock would jump past its client's timeouts.
- The generated code launches a Kotlin implementation of an async trait method on
  `GlobalScope`. The implementation moves blocking reads to `Dispatchers.IO`.

### Listeners

The event stream is consumed in Rust (owner's choice, 2026-12-09, with `core-events`),
by `hoard_core::events`: `EventStream::start(&core, client)` holds one stream per
library on the core's runtime, and dropping it closes the connection and stops the
task. It parses the server-sent events (`events::parser::SseParser`, the HTML standard's
rules for the `id` and `data` fields), resumes with `Last-Event-ID` after any drop, and
reconnects after 1 second, doubling to 30, each wait within ±20 % (`EventSettings`,
which a stream clamps where it starts: the first wait at least 10 ms, the longest at
least the first, neither more than an hour, so that no setting makes a tight loop or
overflows). The
wait goes back to 1 second only once a stream has stayed open for the longest wait, so a
server that accepts and drops at once is still backed off from (owner's choice,
2026-12-15, with `stream-hardening`). It stops only on a 401. Any other
4xx is retried with the usual backoff, a 408 or 429 (owner's choice, 2026-12-15) and the
rest alike: a proxy in front of the library may have answered (owner's choice,
2026-12-28, with `core-streams`). The shell shows the rest, though not a 408 or 429, as
`Ended { Refused }` until the stream opens. Over plain HTTP a paired library refused
so first has its address chosen again and is tried there at once, one time until a
stream opens, since another machine may have answered. A stream that ends or is lost, a 5xx, a refused
connection, an answer that is not `text/event-stream` and a body silent past the idle
limit are all retried.

The stream of a paired library follows [its address](#addresses). It is opened again at
once when another address is chosen, with no `Retrying` between, and a body silent past
the idle limit has an address chosen again. When no address passes at a choice, the
open stream is closed at once, and one still opening is never `Connected`: it is
`Retrying`, for the reason none passed (owner's choice, 2026-12-28, with
`core-streams`). A 401, or that the library no longer knows the device, is
`Connection::Unpaired`, which the shell shows as `Ended { DeviceRevoked }`:
the stream's task and its subscribers stay, and `HoardCore::network_changed()` has it
tried again. While the stream waits to retry, `network_changed()` ends the wait. A change
of network starts the backoff over, whatever the stream was at: the next failure is
followed by the first wait.

**An answer to any other request says that the server is reachable** (owner's choice,
2026-12-22). A client of a listed library tells its stream (`events::shared::Answers`)
of each answer below 500, a refusal included; a 5xx is not counted, since a proxy sends
one for a server that does not answer. While the stream is `Retrying` it becomes
`Connecting` at once, and its next attempt is made without waiting. An attempt that fails
after such an answer came during it is made again at once, and no `Retrying` is
published for it: it says nothing of the server as it is now. That is done once, and again
after a wait no answer cut short (`retry_now` ending it counts) or a stream that stayed
open for the longest wait. In between, an answer still clears `Retrying` until the next
attempt fails, and that attempt comes after the first wait (1 second) when the last did
not open, or was closed because no address passed, so a server that has gone again is
noticed soon. When the last stream opened and was dropped, the wait runs on, up to its 30
seconds: every reconnection reads everything again, so a server that answers requests and
drops the stream is still backed off from. The app sends
some requests of the core's making itself (thumbnails, a player's), and says so with
`HoardCore::answered(url, status)`, which finds the library by any of its addresses (a
scheme's own port written or not) and ignores any other. An answer from an address that
is not the one in use may be another machine's: it hurries the next attempt by the same
rule, and `Retrying` stays. A 401 never counts as an answer. From the one in use it has an
address chosen again, but only when that one passed more than 10 seconds ago: the app may
have sent the request without the token, while an address was being chosen, and the
library itself answers that with a 401.

While the stream waits after a refusal (a 4xx other than 401, 408 and 429), an answer
means nothing: the server was answering when it refused. It neither changes the state nor
shortens the wait, whether it came during the refused attempt or after it. `retry_now` and a change of network
still end that wait.

An event whose `data` is not a `ServerEvent` is skipped; its `id` still counts for
resuming. An `id` whose value holds a byte outside printable ASCII (0x20 to 0x7E) is
ignored, so the last ID stays what it was: the ID goes back in a header, and the HTML
standard, which takes any ID without NUL, would let a server stop every reconnect. The
parser holds a line of 1 MiB at most (`MAX_LINE`) and a block whose `data` is 8 MiB at
most (`MAX_DATA`); past either it frees what it held and the connection counts as lost,
retried with backoff and resumed from the last ID, so a server cannot make the core
buffer without end.
An event too large for the limits keeps the stream `Retrying`, each reconnect getting it
again, until the server's buffer has moved past it and it sends `reset`.

`EventStream::subscribe` gives a `Subscription`; its `next()` returns `Update`s: a
`ServerEvent`, or a `Connection` state, which is the shell's one connection fact
([interaction.md](interaction.md#the-shell)): `Connecting` (the first attempt, or reachable
with the stream not open yet), `Connected`, `Retrying`
(with the error, a refusal's included, and the wait), `Unpaired` (with the error, [above](#listeners)), `Ended`
(with the error). The first update is the
state when subscribing, and `next()` gives `None` once `Ended` was read, or once the
`EventStream` was dropped or its task stopped and every update was read. Updates travel
on a broadcast channel of 256. A subscriber that falls behind receives
`ServerEvent::Reset` in place of what it missed, then the latest connection state,
then the updates still held; if the stream ended meanwhile, it receives `Reset`, then
`Ended`, and then `None`. The
developer client shows them: `hoard-dev events` prints each as a JSON line (an
`item_refused` and a `converting` among them), and on
Ctrl-C drops the stream, prints `{"stopped":true}` and exits with status 0.

The stream's tests (`events/tests.rs`) run on a paused `Core::paused()`
([the runtime](#async-functions-and-the-runtime)) against a scripted platform client,
so the backoff takes no time; the one against a real socket runs on `Core::new()`.

The view-models of one library share one `EventStream` (`events::shared::Streams`, kept
by library id and device id with the libraries' shared state and holding each stream
weakly), started by the first that subscribes and dropped after the last, so a library
has one `GET /api/events` connection however many watch it. Each grid holds a
`Subscription` for its whole life, so a grid in the back stack still learns that it may
have changed (owner's choice, 2026-12-10, with `vm-library`). The viewer, and the upload
list while any of its rows waits for an item, subscribe to the same streams, and so does
the query editor while it keeps the fields list (it drops its share, and the stream with
it when nothing else holds it, at a switch or a forget of the active library). So do the
shell, while watched, for the active library (it drops its share at a switch and at the
last `unwatch`), and sharing, while watched, for the bundled library (its last `unwatch`
drops its share, and so does the end of its stream). A stream keeps the backoff it was
started with (`Streams::subscribe_with` takes the settings of a stream it starts). A
stream that has ended is not handed out again: those holding it keep it, and the next
subscriber gets a new one, which makes its own attempt.

What Kotlin receives is a view-model's state, through a listener. `vm-libraries`
exported the first, `LibrariesListener`, whose one method returns a `Result` (see
[A listener that throws](#a-listener-that-throws)):

```rust
#[uniffi::export(foreign)]
pub trait LibrariesListener: Send + Sync {
    fn on_change(&self, state: LibrariesState) -> Result<(), ListenerError>;
}
```

`hoard_core::listener` holds `ListenerError` (`Failed { detail }`, converted from
`UnexpectedUniFFICallbackError`) and `Listeners<L>`, which a view-model keeps: `add`,
`remove`, `len` and `notify(version, ..)`, which calls each listener not yet told that
version, with no lock held, and drops any that returned an error; `notify_all` calls
every listener, for an event told once (`SharingListener::on_device_added`). A
view-model counts its changes and wakes one notifier task on the core's runtime, started
when the core is made, or for a grid or a viewer when it is made, and stopped when it is
dropped. The task reads the latest state and calls the listeners: always on a core
thread, one call at a time, in order. The core coalesces: a listener may miss an
intermediate state, but never sees an older one after a newer. A listener just added is
told the current state through the same task. The listener of the shell is
`ShellListener`, with the same shape as `LibrariesListener` (`on_change(state:
ShellState)`); a Kotlin app wraps it as a Flow, conflating, since a view-model's state
is sent when it changes:

```kotlin
fun ShellModel.states(): Flow<ShellState> = callbackFlow {
    val id = watch(object : ShellListener {
        override fun onChange(state: ShellState) { trySend(state) }
    })
    awaitClose { unwatch(id) }
}.conflate()
```

- A listener's methods are synchronous and are called on a core runtime thread. They
  return at once: `trySend`, never a blocking send.
- **The core coalesces updates.** Each call into Kotlin from a core thread arrived on a
  new Java thread object: 1,000 callbacks came on 1,001 thread objects over 2 OS
  threads, and 100,000 callbacks took 5.3 seconds on the phone, about 18,800 a second.
  JNA attaching the native thread for each call is the likely cause; that was not
  confirmed. A view-model sends its state when it changes, never one callback per row
  of a large result. A grid's state is small and carries a counter that rises when any
  loaded tile changes; the app then reads the tiles it shows with a call of its own
  (owner's choice, 2026-12-10, with `vm-library`).
- 1,000 callbacks at 1 ms intervals arrived in order as a Flow. Collecting the event
  stream for 60 seconds delivered about four events a second, as the server sent them:
  the longest gap between two events was 411 ms. Cancelling the collection stopped the
  core's task and closed the connection.

### UniFFI 0.33.0: names and shapes to avoid

Found by compiling, 2026-12-06:

- An async method of a foreign-implemented trait cannot return `Arc<dyn Trait>`
  ("implementation of `FfiConverterArc` is not general enough"). Returned inside a
  record, as `OpenResponse` does, it compiles.
- A trait method named `close` or `destroy` collides with the `AutoCloseable` class
  generated for the trait in Kotlin. Hence `release`.
- An error variant's field named `message` shadows `Throwable.message` in Kotlin, which
  then reads `message=...`. Hence `detail`.

A Rust error named `HttpError` is the sealed class `HttpException` in Kotlin.

### What C# makes of the names

Seen on 2027-01-02, generated by `uniffi-bindgen-cs`'s unreleased upgrade
([windows.md](windows.md#what-the-bindings-spike-saw)); looked at again with its release.

- `HttpClient` and `HttpMethod` are also names of `System.Net.Http`, which a console
  program imports by itself. `Run` is a name of `Microsoft.UI.Xaml.Documents` too (not
  tried: nothing was built with WinUI).
- An error `XError` is the class `XException`, and each variant a class nested in it. Its
  fields keep lower case (`error.detail`, `error.heldBack`); a record's are `PascalCase`.
- A variant's field named like the variant gets `Value` added: `Tile.Item.ItemValue`,
  `Tile.Child.ChildValue`, `LinkRead.Addresses.AddressesValue`.
- An object `X` is the class `X` and an interface `IX`. A trait `X` is the interface `X`,
  without `Dispose`, and one made in Rust the class `XImpl` behind it, which has it.

### A listener that throws

Read in UniFFI 0.33.0's sources on 2026-12-09: the generated Kotlin for a
Kotlin-implemented trait method catches every `Throwable` and reports it to Rust as an
unexpected error. For a method returning `()` or a bare value, Rust then panics
("Callback interface failure") in whichever thread called it, which on the core's
runtime ends the task that called. For a method returning `Result<_, E>` where `E`
implements `From<UnexpectedUniFFICallbackError>`, it arrives as `Err`; an exception of
`E`'s own generated class arrives as that `E`. Async foreign methods catch only
`kotlin.Exception`.

So every listener method Kotlin implements returns `Result<(), ListenerError>`, and a
listener that returns an error, a Kotlin exception included, is dropped: the core stops
calling it and goes on (owner's choice, 2026-12-09, with `vm-libraries`). `LibrariesTest`,
in the app's host-JVM tests, shows it from Kotlin. C# behaves the same (seen 2027-01-02).

## Strings

User-facing text is not the core's: it lives in one catalog, and each platform's string
files are generated from it. See [strings.md](strings.md).
