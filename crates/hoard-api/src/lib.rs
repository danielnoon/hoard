//! Request and response types shared by the Hoard server and core.
//!
//! Every type here derives `ToSchema`, from which the server builds the OpenAPI document
//! checked in beside this file as `openapi.json` (docs/design/server.md).

pub mod serve;

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

/// The version of the API this crate describes.
///
/// Raised only by a change that breaks existing clients; an addition does not raise it.
/// A client built for version N that meets a server reporting more than N asks the user
/// to update the app, and one reporting less, to update the server.
pub const API_VERSION: u32 = 1;

/// The version this build shows, from the `VERSION` file at the repository's root: a
/// release's `X.Y.Z`, `dev-<commit>` for CI's other builds, `dev` for a local one
/// (docs/design/tooling.md, "The version a build shows").
pub const VERSION: &str = include_str!("../../../VERSION").trim_ascii();

/// The label at the start of what a library's proof hashes (`POST /api/prove`), which
/// keeps the hash apart from any other made with the same key.
///
/// The proof is the BLAKE3 keyed hash whose key is the BLAKE3 hash of the device's token
/// (its 32 bytes, not their written form) and whose input is this label followed by the
/// challenge's 32 bytes. The server keeps the key and the device computes it, so the
/// token itself is not sent.
pub const PROOF_LABEL: &[u8] = b"hoard library proof v1";

/// What `GET /api/server-info` returns: which API and which build a server speaks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ServerInfo {
    /// The server's [`API_VERSION`].
    pub api_version: u32,
    /// The server's own version, for display and bug reports. Clients do not compare
    /// it.
    pub server_version: String,
    /// The library's name, for a person to recognise it by: the server's host name
    /// until the library can be renamed.
    pub library_name: String,
    /// The library's identity, 32 lowercase hex characters, the same whatever address it
    /// is reached at.
    pub library_id: String,
}

/// What `GET` and `PUT /api/sharing` return: whether the server's network listener is
/// open, and where it can be reached.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Sharing {
    /// Whether the network listener is open.
    pub on: bool,
    /// The base URLs the listener can be reached at, such as
    /// `http://100.101.102.103:4673`, a Tailscale address first. Empty when it is off.
    pub addresses: Vec<String>,
}

/// What `PUT /api/sharing` asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SharingChange {
    /// Open the network listener, or close it.
    pub on: bool,
}

/// A person's role: a bundle of [`Capability`]s. Operations check capabilities, never
/// roles (docs/design/auth.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Browses and views.
    Viewer,
    /// Also adds, tags, files and edits items.
    Editor,
    /// May do everything, including managing users and devices.
    Admin,
    /// A role this build does not know; a newer server sent it. Never sent by a server,
    /// and refused in a request.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// An item's ID: a version-7 UUID, time-ordered to the millisecond. Written as the
/// lowercase hyphenated UUID.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema,
)]
#[serde(transparent)]
pub struct ItemId(pub uuid::Uuid);

impl ItemId {
    /// A new ID for an item made at `unix_ms`, with `random` as its random bits (only
    /// the 74 the layout has room for are used).
    pub fn new_v7(unix_ms: u64, random: [u8; 10]) -> ItemId {
        ItemId(uuid::Builder::from_unix_timestamp_millis(unix_ms, &random).into_uuid())
    }

    /// The ID's 16 bytes, which sort in time order.
    pub fn as_bytes(&self) -> &[u8; 16] {
        self.0.as_bytes()
    }

    pub fn from_bytes(bytes: [u8; 16]) -> ItemId {
        ItemId(uuid::Uuid::from_bytes(bytes))
    }
}

impl fmt::Display for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.hyphenated().fmt(f)
    }
}

impl FromStr for ItemId {
    type Err = uuid::Error;

    fn from_str(text: &str) -> Result<ItemId, uuid::Error> {
        text.parse().map(ItemId)
    }
}

/// What a file is, for showing it: the kind of a version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Image,
    Animation,
    Video,
    Audio,
    /// A kind this build does not know; a newer server sent it. Never sent by a server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// What an attachment is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentRole {
    Subtitles,
    Cover,
    Lyrics,
    Notes,
    Other,
    /// A role this build does not know; a newer server sent it. Never sent by a server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// How a grid is sorted, written as text: `<key>:asc` or `<key>:desc` by any field,
/// built-in or custom (keys compared ignoring case); `random:<seed>`, a seed from 0 to
/// 4294967295; `collection`, a regular collection's own order; `trashed:asc` or
/// `trashed:desc`, when an item was trashed, in the Trash. Items with no value for the
/// key sort last either way, and ties are broken by the item's ID in the same direction.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Sort {
    /// By a field's value.
    Field { key: String, descending: bool },
    /// Shuffled: the same order for the same seed.
    Random { seed: u32 },
    /// A regular collection's own order.
    Collection,
    /// When an item was trashed: only in the Trash.
    Trashed { descending: bool },
}

impl Sort {
    /// The newest added first: the default of every place but a collection and the Trash.
    pub fn added_newest() -> Sort {
        Sort::Field {
            key: "added".into(),
            descending: true,
        }
    }
}

fn direction(descending: bool) -> &'static str {
    if descending { "desc" } else { "asc" }
}

impl fmt::Display for Sort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Sort::Field { key, descending } => write!(f, "{key}:{}", direction(*descending)),
            Sort::Random { seed } => write!(f, "random:{seed}"),
            Sort::Collection => f.write_str("collection"),
            Sort::Trashed { descending } => write!(f, "trashed:{}", direction(*descending)),
        }
    }
}

impl FromStr for Sort {
    type Err = String;

    fn from_str(text: &str) -> Result<Sort, String> {
        let descending = |word: &str| {
            if word.eq_ignore_ascii_case("asc") {
                Some(false)
            } else if word.eq_ignore_ascii_case("desc") {
                Some(true)
            } else {
                None
            }
        };
        let sort = match text.split_once(':') {
            None if text.eq_ignore_ascii_case("collection") => Some(Sort::Collection),
            None => None,
            Some((key, seed)) if key.eq_ignore_ascii_case("random") => (!seed.is_empty()
                && seed.bytes().all(|b| b.is_ascii_digit()))
            .then(|| seed.parse().ok())
            .flatten()
            .map(|seed| Sort::Random { seed }),
            Some((key, word)) if key.eq_ignore_ascii_case("trashed") => {
                descending(word).map(|descending| Sort::Trashed { descending })
            }
            Some((key, word)) if !key.is_empty() => {
                descending(word).map(|descending| Sort::Field {
                    key: key.to_owned(),
                    descending,
                })
            }
            Some(_) => None,
        };
        sort.ok_or_else(|| {
            format!(
                "{text:?} is no sort: <key>:asc, <key>:desc, random:<seed>, collection, \
                 trashed:asc or trashed:desc"
            )
        })
    }
}

impl TryFrom<String> for Sort {
    type Error = String;

    fn try_from(text: String) -> Result<Sort, String> {
        text.parse()
    }
}

impl From<Sort> for String {
    fn from(sort: Sort) -> String {
        sort.to_string()
    }
}

impl utoipa::PartialSchema for Sort {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        use utoipa::openapi::schema::{ObjectBuilder, SchemaType, Type};
        ObjectBuilder::new()
            .schema_type(SchemaType::Type(Type::String))
            .description(Some(
                "How a grid is sorted: `<key>:asc` or `<key>:desc` by any field, built-in or \
                 custom; `random:<seed>`, a seed from 0 to 4294967295; `collection`, a regular \
                 collection's own order; `trashed:asc` or `trashed:desc` in the Trash. Items \
                 with no value sort last either way.",
            ))
            .into()
    }
}

impl ToSchema for Sort {}

fn default_limit() -> u32 {
    100
}

/// What a request for a range of a grid asks for, in the query string.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct GridQuery {
    /// How many items to skip from the start of the order. Defaults to 0.
    #[serde(default)]
    pub offset: u32,
    /// How many items to return: 1 to 500, 100 when left out; with `only=ids`, 1 to
    /// 10,000, 1,000 when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// The sort, as a `Sort` writes it; the place's default (`default_sort`) when left
    /// out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
    /// The `until` of an earlier range of the same grid, which leaves out the items that
    /// arrived in the place after it. Leave it out on the first range and on a reload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    /// `ids` answers the range's item IDs alone ([`GridIds`]); left out, its items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[param(inline)]
    pub only: Option<GridOnly>,
}

/// A range of a place's grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct GridRange {
    /// How many items the place holds, as of `until`.
    pub total: u64,
    /// The position of the first of `items`.
    pub offset: u32,
    /// The sort the items are in, as a `Sort` writes it, its key as the library spells
    /// it.
    pub sort: String,
    /// The place's default sort: `added:desc`, or `collection` in a regular collection,
    /// a smart collection's saved sort, `trashed:desc` in the Trash. Every place also
    /// offers every field sort and random.
    pub default_sort: String,
    /// The snapshot: when the grid was first read, the newest added date in the place,
    /// or in a collection's own order the greatest position, or in the Trash, in every
    /// sort, the newest trashed date; or the one the request sent. Send it back with
    /// every later range of the same grid; a reload leaves it out. Null when the place
    /// was empty.
    pub until: Option<i64>,
    pub items: Vec<GridItem>,
    /// In the Trash, for a caller who may empty it: whether it holds a sensitive item,
    /// ready, that they do not see. Left out everywhere else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unseen: Option<bool>,
    /// A smart collection's query, by which its items were read; left out everywhere else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
}

/// What a range answers when it is asked for its IDs alone (`only=ids`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct GridIds {
    /// As [`GridRange::total`].
    pub total: u64,
    /// The position of the first of `ids`.
    pub offset: u32,
    /// As [`GridRange::until`].
    pub until: Option<i64>,
    pub ids: Vec<ItemId>,
}

/// The query's `only`: what part of each item a range answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum GridOnly {
    Ids,
}

/// The body a range answers: its items, or with `only=ids` their IDs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum GridAnswer {
    Range(GridRange),
    Ids(GridIds),
}

/// One item as a grid shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct GridItem {
    pub id: ItemId,
    /// The kind of the default version of the item's first page.
    pub kind: Kind,
    pub title: Option<String>,
    /// The file name of the default version of the first page.
    pub file_name: Option<String>,
    /// The duration of the default version of the first page.
    pub duration_ms: Option<u64>,
    /// The blob of the default version of the first page, as `b3:` and 64 hex digits: the
    /// one the item's thumbnail is made from. Null for an item with no page.
    pub file: Option<String>,
    pub page_count: u32,
    /// Whether the first page keeps the file as it was added beside its conversion.
    /// False from a server that answered before it was added.
    #[serde(default)]
    pub has_original: bool,
    /// Whether the item is sensitive. Only a caller who sees sensitive items is answered
    /// a true one. False from a server that answered before it was added.
    #[serde(default)]
    pub sensitive: bool,
    /// The item's value for the sort's key, as a field's value is written (a date in
    /// milliseconds, a choice's or a user's name, a kind's name), or in a collection's
    /// own order the item's position in it; null when it has none, and in random.
    pub sort_value: Option<FieldValue>,
}

/// One item, with everything known about it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Item {
    pub id: ItemId,
    /// The kind of the default version of the first page.
    pub kind: Kind,
    pub page_count: u32,
    pub title: Option<String>,
    pub description: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub source: Option<String>,
    /// 1 to 5.
    pub rating: Option<u8>,
    /// When the content was made, milliseconds since the Unix epoch, UTC, from
    /// 0001-01-02 to 9999-12-30.
    pub content_at: Option<i64>,
    /// Whether the item is in the Inbox.
    pub inbox: bool,
    pub sensitive: bool,
    /// Whether the item is still being processed: it is in no list until it is ready.
    pub processing: bool,
    /// When the item went to the Trash; null if it is not there.
    pub trashed_at: Option<i64>,
    /// Milliseconds since the Unix epoch, UTC.
    pub added_at: i64,
    /// The user who added it; null once that user is removed.
    pub added_by: Option<i64>,
    /// The name of `added_by`; null once that user is removed.
    pub added_by_name: Option<String>,
    /// Milliseconds since the Unix epoch, UTC.
    pub changed_at: i64,
    pub changed_by: Option<i64>,
    /// The name of `changed_by`; null once that user is removed.
    pub changed_by_name: Option<String>,
    /// The tags the item carries itself, not those they imply, ordered by lowercase name.
    pub tags: Vec<ItemTag>,
    /// The regular collections the item is in, ordered by lowercase name.
    pub collections: Vec<ItemCollection>,
    /// The custom fields the item has a value for, ordered by the field's lowercase name.
    pub fields: Vec<ItemField>,
    pub pages: Vec<Page>,
    pub attachments: Vec<Attachment>,
}

/// A tag an item carries, or every item of a selection, with where it is in the tree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ItemTag {
    pub id: TagId,
    pub name: String,
    /// Its ancestors from the root, nearest last; empty at the root. Absent from a server
    /// that answered before it was added.
    #[serde(default)]
    pub path: Vec<TagRef>,
}

/// A collection an item is in, with where it is in the tree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ItemCollection {
    pub id: CollectionId,
    pub name: String,
    /// Its ancestors from the top level, nearest last; empty at the top level. Absent from
    /// a server that answered before it was added.
    #[serde(default)]
    pub path: Vec<CollectionRef>,
}

/// One page of an item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Page {
    /// Never given to another page. 0 from a server that answered before it was added.
    #[serde(default)]
    pub id: i64,
    /// From 0.
    pub position: u32,
    /// The default first, the original last.
    pub versions: Vec<Version>,
}

/// What became of a page, as `GET /api/items/{id}/pages/{page}` answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PageState {
    /// Its item is still processing, or it was added to an item that exists and has not
    /// joined it yet.
    Pending,
    /// It is a page of its item, which is ready.
    Joined,
    /// A state this build does not know; a newer server sent it. Never sent by a server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// One file of a page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Version {
    pub id: i64,
    /// The stored bytes, as `b3:` and 64 lowercase hex digits.
    pub blob: String,
    /// In bytes.
    pub size: u64,
    pub is_default: bool,
    pub file_name: Option<String>,
    pub media_type: Option<String>,
    pub kind: Kind,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
    /// Whether it is the file as it was added, kept beside the conversion that is the
    /// page's default. False from a server that answered before it was added.
    #[serde(default)]
    pub original: bool,
}

/// A file that goes with an item as a whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Attachment {
    pub id: i64,
    pub role: AttachmentRole,
    /// The stored bytes, as `b3:` and 64 lowercase hex digits.
    pub blob: String,
    /// In bytes.
    pub size: u64,
    pub file_name: Option<String>,
    pub media_type: Option<String>,
}

/// What `PATCH /api/items/{id}` changes. Each field present is one change, and all are
/// applied or none; the others stay as they are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemStateChange {
    /// Put the item in the Inbox, or take it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbox: Option<bool>,
    /// Mark the item sensitive or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensitive: Option<bool>,
    /// Move the item to the Trash, or restore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashed: Option<bool>,
}

/// The most items a [`Selection`] names one by one, in `items` or in `except`.
pub const SELECTION_IDS: usize = 100_000;

/// The most pages an item holds.
pub const ITEM_PAGES: usize = 1_000;

/// The most bytes of JSON the values a [`FieldEdit`] replaced take in its answer
/// ([`ItemsChanged::was`]): a change that replaced more answers none, so that whatever it
/// answers can be sent back as a [`FieldRestore`].
pub const SELECTION_WAS: usize = 16 * 1024 * 1024;

/// The largest body a request that names a [`Selection`] may have: a [`FieldRestore`] of
/// [`SELECTION_WAS`] bytes as the library wrote it, with as much again for a client that
/// writes its JSON at more length, and room for the rest of the body. [`SELECTION_IDS`] IDs,
/// 39 bytes each, take less.
pub const SELECTION_BODY: usize = 2 * SELECTION_WAS + 64 * 1024;

/// How far from 0 a position given back may be, either way: near enough that none the
/// library makes later overflows, exact in the JSON of any client, and far enough that no
/// position the library made is refused, unless it was first given one near the bound.
pub const POSITIONS: i64 = 1 << 53;

/// The items a request acts on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Selection {
    /// These items, at most 100,000 ([`SELECTION_IDS`]).
    Items(Vec<ItemId>),
    /// Everything a grid holds, less some.
    All(Everything),
}

/// Everything a grid holds for the caller when the request is carried out, as the grid's
/// own range reads it, less `except`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Everything {
    /// Which grid.
    pub r#in: Within,
    /// The sort the grid was read with, which says what `until` bounds; the grid's
    /// default when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
    /// The `until` the grid's range was answered: what came after it is left out.
    pub until: i64,
    /// The items left out, at most 100,000 ([`SELECTION_IDS`]). One the grid does not hold is
    /// ignored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub except: Vec<ItemId>,
}

/// The grid an [`Everything`] is of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum Within {
    /// All, the Inbox or the Trash.
    Place { place: Place },
    /// The items carrying the tag itself.
    Tag { tag: TagId },
    /// A collection's items.
    Collection {
        collection: CollectionId,
        /// The query the grid of a smart collection was read by, required for one: when
        /// the collection's is another by now, nothing is changed and the answer is
        /// `result_changed`. A regular collection takes none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        query: Option<String>,
        /// For a smart collection, as [`CollectionItemsQuery::utc_offset`].
        #[serde(default)]
        utc_offset: i32,
    },
    /// A search's matches.
    Search { search: SearchWithin },
}

/// The search an [`Everything`] is of, each part as [`SearchQuery`] has it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchWithin {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub scope: SearchScope,
    #[serde(default)]
    pub utc_offset: i32,
}

/// What `PATCH /api/items` changes: `of`, the items, and exactly one change.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SelectionChange {
    /// The items; required with every change but `restore` and `refile`, which name their
    /// own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<Selection>,
    /// Put the items in the Inbox, or take them out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbox: Option<bool>,
    /// Mark the items sensitive or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensitive: Option<bool>,
    /// Move the items to the Trash, or restore them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashed: Option<bool>,
    /// Give the items a tag. A name no tag has makes a tag at the root, which also needs
    /// `create_tags_and_collections`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add_tag: Option<TagChoice>,
    /// Take a tag off the items that carry it themselves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remove_tag: Option<TagId>,
    /// Set or clear a field of the items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<FieldEdit>,
    /// Put back the values a `field` change replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore: Option<FieldRestore>,
    /// File the items in a collection, and take them out of another in the same write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<FileItems>,
    /// Take the items out of a collection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unfile: Option<UnfileItems>,
    /// Undo a `file`, an `unfile` or a reorder of a collection's items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refile: Option<Refile>,
}

/// Where to file the items of a selection. Those that are in `into` already stay where they
/// are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FileItems {
    /// The regular collection to add them to.
    pub into: CollectionId,
    /// Another regular collection, which every item of the selection is taken out of,
    /// whether or not it was added to `into`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out_of: Option<CollectionId>,
    /// The item of `into` to put them before; at its end when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<ItemId>,
    /// For a selection of `items`: the grid whose order they are added in, those it does not
    /// hold after the others, by ID. A grid that cannot be read holds none: its tag or
    /// collection is no more, its smart collection's query is another by now, its search or
    /// its sort is no longer valid. Refused all the same: a `sort` that is no sort's text,
    /// and the Trash without `triage`. Left out, they are added in the order given. `all`
    /// takes none: its own grid's order is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<GridOrder>,
}

/// A grid in a sort, for the order it has items in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GridOrder {
    /// Which grid, as [`Everything`] names one.
    pub r#in: Within,
    /// Its sort; the grid's default when left out. A random one promises no order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
}

/// Where to take the items of a selection out of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UnfileItems {
    /// The regular collection.
    pub out_of: CollectionId,
}

/// Puts items back in collections and takes items out of one: either part or both, which
/// name between them at most 100,000 distinct items ([`SELECTION_IDS`]). `take` goes first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Refile {
    /// The collections to put items back in, none of them named twice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub put: Vec<PutItems>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take: Option<TakeItems>,
}

/// Items to put at the positions they had in a collection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PutItems {
    /// The regular collection.
    pub collection: CollectionId,
    /// The items, none of them named twice. One that is in the collection moves to its
    /// position; one that is not is filed there.
    pub was: Vec<ItemPosition>,
}

/// Items to take out of a collection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TakeItems {
    /// The regular collection.
    pub collection: CollectionId,
    /// The items; one not there is passed over.
    pub items: Vec<ItemId>,
}

/// An item and the position it had in a collection, to be handed back as it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemPosition {
    pub item: ItemId,
    /// The collection's own number; no more than 2^53 from 0 ([`POSITIONS`]).
    pub position: i64,
}

/// A field to set, or clear, on every item of a selection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FieldEdit {
    /// A built-in key from [`EDITABLE_KEYS`] but `title` and `description`, or a custom
    /// field's.
    pub key: String,
    /// The value; null clears the field.
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required = true)]
    pub value: Option<FieldValue>,
}

/// What a [`FieldEdit`] answered it replaced, to put back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FieldRestore {
    /// The key the field was edited by.
    pub key: String,
    /// The values and the items to put each on: together at most 100,000 items
    /// ([`SELECTION_IDS`]), none of them named twice.
    pub was: Vec<FieldWas>,
}

/// A value of a field and the items that held it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FieldWas {
    /// The value; null for none.
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required = true)]
    pub value: Option<FieldValue>,
    pub items: Vec<ItemId>,
}

/// What a change over a selection did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ItemsChanged {
    /// How many items it changed: those that were not already as asked.
    pub count: u64,
    /// Those items, in no promised order, so that the opposite change over them undoes
    /// this one; null when they are more than 100,000 ([`SELECTION_IDS`]).
    pub changed: Option<Vec<ItemId>>,
    /// The tag `add_tag` gave; left out of the answer to any other change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<TagRef>,
    /// The values `field` replaced, one entry for each value that was held, naming between
    /// them exactly the items of `changed`, to be sent back as `restore`; null when they
    /// are too many or too long for that ([`SELECTION_WAS`]). Left out of the answer to any
    /// other change.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<Vec<FieldWas>>)]
    pub was: Option<Option<Vec<FieldWas>>>,
    /// The items `file` added to `into`, to be sent back as `take`; null when `changed` is.
    /// Left out of the answer to any other change.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<Vec<ItemId>>)]
    pub added: Option<Option<Vec<ItemId>>>,
    /// The items `unfile`, or `file` with `out_of`, took out of the collection, each with the
    /// position it had there, to be sent back in `put`; null when `changed` is. Left out of
    /// the answer to any other change.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<Vec<ItemPosition>>)]
    pub taken: Option<Option<Vec<ItemPosition>>>,
    /// The items already in `into` that `file` with `before` renumbered to make room, each
    /// with the position it had, to be sent back in `put`; most often none. They are not in
    /// `count` or `changed`. Null when they and `changed` are together more than 100,000
    /// items ([`SELECTION_IDS`]): undone without them, the order is as it was and the
    /// positions are not. Left out of the answer to any other change.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<Vec<ItemPosition>>)]
    pub moved: Option<Option<Vec<ItemPosition>>>,
}

/// What `POST /api/items/summary` asks about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SummaryRequest {
    pub of: Selection,
}

/// What the items of a selection have in common.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct SelectionSummary {
    /// How many items of the selection the caller sees.
    pub count: u64,
    /// The tags every one of them carries itself, by lowercase name.
    pub tags: Vec<ItemTag>,
    /// Every field an edit over a selection takes: `rating`, `artist`, `album`, `source`
    /// and `date`, then the custom fields in the order `GET /api/fields` gives.
    pub fields: Vec<SummaryField>,
}

/// What the items of a selection hold in one field.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct SummaryField {
    pub key: String,
    pub held: Held,
    /// The value every item holds; left out unless `held` is `same`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<FieldValue>,
}

/// Whether the items of a selection hold one value in a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Held {
    /// No item has a value.
    None,
    /// Every item has the same value.
    Same,
    /// The items differ, one that has no value from one that has.
    Mixed,
    /// An answer this build does not know; a newer server sent it. Never sent by a server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// A tag's ID. Never given again once the tag is gone.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema,
)]
#[serde(transparent)]
pub struct TagId(pub i64);

impl fmt::Display for TagId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A tag as an item carries it, or a step of a tag's path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TagRef {
    pub id: TagId,
    pub name: String,
}

/// One tag.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Tag {
    pub id: TagId,
    pub name: String,
    /// Other names the tag answers to, ordered by lowercase.
    pub aliases: Vec<String>,
    /// The tag it is under; null at the root.
    pub parent: Option<TagId>,
    /// Its ancestors from the root, nearest last; empty at the root.
    pub path: Vec<TagRef>,
    /// How many untrashed items the caller sees carry the tag or any tag beneath it,
    /// each counted once.
    pub item_count: u64,
    /// How many untrashed, ready items the caller sees carry the tag itself; 0 from a
    /// server that answered before it was added.
    #[serde(default)]
    pub own_item_count: u64,
    /// Whether any item at all carries the tag itself, trashed, processing and hidden
    /// ones included; false from a server that answered before it was added.
    #[serde(default)]
    pub in_use: bool,
    /// How many tags are directly beneath it; 0 from a server that answered before it
    /// was added.
    #[serde(default)]
    pub child_count: u64,
}

/// One tag as a list of children shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TagSummary {
    pub id: TagId,
    pub name: String,
    /// Other names the tag answers to, ordered by lowercase.
    pub aliases: Vec<String>,
    /// As `Tag::item_count`.
    pub item_count: u64,
    /// As `Tag::child_count`.
    #[serde(default)]
    pub child_count: u64,
    /// In a range by `text`, the tag's ancestors from the root, nearest last; left out at
    /// the root, and of a list of children.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<TagRef>,
    /// In a range by `text`, the best alias that matched, when the name did not; left out
    /// otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
}

/// What a request for a range of tags asks for, in the query string.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct TagsQuery {
    /// The tag whose children to list; the top-level tags when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<TagId>,
    /// Lists instead the tags, anywhere in the tree, with a name or alias that matches the
    /// text as suggestions match it. At most 128 characters; blank is an empty range. Not
    /// with `parent`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// How many tags to skip from the start of the order. Defaults to 0.
    #[serde(default)]
    pub offset: u32,
    /// How many tags to return, 1 to 500. Defaults to 100.
    #[serde(default = "default_limit")]
    pub limit: u32,
    /// The `until` of an earlier range of the same list, which leaves out the tags made
    /// after it. Leave it out on the first range and on a reload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
}

/// A range of a tag's children, of the top-level tags, or of those a text matches,
/// ordered by lowercase name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TagRange {
    /// How many tags the list holds, as of `until`.
    pub total: u64,
    /// The position of the first of `tags`.
    pub offset: u32,
    /// The snapshot: the greatest tag ID in the list when it was first read, or the one
    /// the request sent. Send it back with every later range of the same list. Null when
    /// the list was empty.
    pub until: Option<i64>,
    pub tags: Vec<TagSummary>,
}

fn default_suggestion_limit() -> u32 {
    8
}

/// What a request for tag suggestions asks for, in the query string.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct TagSuggestionsQuery {
    /// The text typed: a tag matches when its name or an alias, or any word in one,
    /// starts with it, ignoring case. At most 128 characters; blank answers nothing.
    pub text: String,
    /// How many tags to return, 1 to 50. Defaults to 8.
    #[serde(default = "default_suggestion_limit")]
    pub limit: u32,
}

/// A run of bytes in a tag's name or alias.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct MatchedRun {
    /// Where it starts: a byte offset into the UTF-8 text.
    pub start: u32,
    /// Where it ends, a byte offset.
    pub end: u32,
}

/// A tag that matches the text typed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TagSuggestion {
    pub id: TagId,
    pub name: String,
    /// The alias that matched, when the match was on an alias rather than the name.
    pub alias: Option<String>,
    /// The tag it is under; null at the root.
    pub parent: Option<TagRef>,
    /// As `Tag::item_count`.
    pub item_count: u64,
    /// The run the text matched: in `alias` when one matched, else in `name`.
    pub matched: MatchedRun,
}

/// What `POST /api/tags` makes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewTag {
    /// At most 128 characters, no control characters; not any tag's name or alias.
    pub name: String,
    /// The tag to put it under; the root when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<TagId>,
}

/// Tells a field that is absent from one that is null.
fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// What `PATCH /api/tags/{id}` changes. Each field present is one change, and all are
/// applied or none: aliases are removed, then the name changes, then aliases are added,
/// then the tag moves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TagChange {
    /// The new name. One of the tag's own aliases makes that alias the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Absent: the tag stays. Null: it moves to the root. An ID: it moves under that tag.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<TagId>)]
    pub parent: Option<Option<TagId>>,
    /// Aliases to add; one the tag has already changes nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add_aliases: Vec<String>,
    /// Aliases to remove; one the tag does not have changes nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove_aliases: Vec<String>,
}

/// What `PATCH /api/tags` does: it moves several tags, with `tags` and `parent`, or puts
/// them back where they were, with `restore` alone. All or none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TagsMove {
    /// The tags to move, at most 100,000 ([`SELECTION_IDS`]); one named twice is moved
    /// once, and one beneath another named moves with that one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<TagId>>,
    /// The tag to put them under; null for the root. Required with `tags`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<TagId>)]
    pub parent: Option<Option<TagId>>,
    /// The `was` of an earlier move: each tag goes back under its parent. Alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore: Option<Vec<TagPlace>>,
}

/// Where a tag is in the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TagPlace {
    pub id: TagId,
    /// The tag it is under; null at the root.
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required = true)]
    pub parent: Option<TagId>,
}

/// What a move of several tags did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TagsMoved {
    /// Every tag whose parent the write changed, with the one it had. Sent back as
    /// `restore` of a [`TagsMove`], they undo it.
    pub was: Vec<TagPlace>,
}

/// What `POST /api/tags/delete` deletes: each tag named, whose children go to its nearest
/// ancestor that is not deleted.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TagsDelete {
    /// At most 100,000 ([`SELECTION_IDS`]). One that is no tag is passed over.
    pub tags: Vec<TagId>,
    /// Delete nothing when an item carries one of them, or one holds a tag not named.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub if_unused: bool,
}

/// What `POST /api/tags/merge` merges: each tag named into another, which its items then
/// carry, and which takes its name and aliases as aliases and its children.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TagsMerge {
    /// At most 100,000 ([`SELECTION_IDS`]); one named twice is merged once.
    pub tags: Vec<TagId>,
    /// The tag they are merged into: none of them, nor beneath one.
    pub into: TagId,
}

/// The tag that has a refused name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TakenBy {
    pub id: TagId,
    pub name: String,
    /// The alias of its that the name is; null when it is its name.
    pub alias: Option<String>,
    /// Its ancestors from the root, nearest last; empty at the root.
    pub path: Vec<TagRef>,
}

/// What keeps tags from being deleted as unused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TagsInUse {
    /// The distinct untrashed, ready items the caller sees that carry one of them itself.
    pub items: u64,
    /// Whether other items carry one: trashed, processing or hidden.
    pub more: bool,
    /// The tags directly beneath them that are not named.
    pub children: u64,
}

/// A tag named by its ID (a JSON number), or by a name or alias (a JSON string).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum TagChoice {
    Id(TagId),
    Name(String),
}

/// What `PATCH /api/items/{id}/tags` changes: `add` is applied, then `remove`, and both
/// or neither.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemTagsChange {
    /// Tags to add, by ID or by name or alias, ignoring case. A name no tag has makes a
    /// tag at the root, which also needs `create_tags_and_collections`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add: Vec<TagChoice>,
    /// Tags to remove, by ID.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<TagId>,
}

/// What `POST /api/items` commits: finished uploads of the caller's, which become one
/// item in the Inbox, or are applied to the item that already holds the file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CommitRequest {
    /// The uploads' IDs, at least one, none twice, at most 1,000 ([`ITEM_PAGES`], else
    /// `too_many_pages`). Several are the pages of one new item, in the order given; one
    /// whose bytes already back a page of an item is applied to that item instead.
    pub uploads: Vec<String>,
    /// Tags to put on the item, by ID or by name or alias, ignoring case. A name no tag
    /// has makes a tag at the root, which also needs `create_tags_and_collections`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<TagChoice>,
    /// Regular collections to put the item in, at the end of each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collections: Vec<CollectionId>,
    /// The IANA name of the zone the client is in, such as `Europe/Berlin`. A photo's
    /// date that carries no zone is read in it, as of the date itself. Without it, such a
    /// date is read as UTC. A name the server does not know is `invalid_request`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
}

/// What a commit did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommitOutcome {
    /// A new item was made, in the Inbox.
    Added,
    /// An item the caller sees already held the file; the tags and collections were
    /// applied to it.
    Existing,
    /// The same, and the item was in the Trash; it is out of it now.
    Restored,
    /// An item the caller does not see holds the file. Nothing was applied.
    Hidden,
    /// An outcome this build does not know; a newer server sent it. Never sent by a
    /// server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// The answer to a commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Committed {
    pub outcome: CommitOutcome,
    /// The item made or found; none for `hidden`.
    pub item: Option<ItemId>,
    /// For `added` the pages made, in the order of the uploads; for `existing` and
    /// `restored` the one page that holds the file; none for `hidden`, nor from a server
    /// that answered before it was added.
    #[serde(default)]
    pub pages: Vec<i64>,
}

/// What `POST /api/items/{id}/pages` adds to an item that exists: finished uploads of the
/// caller's, as pages at its end.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AddPages {
    /// The uploads' IDs, at least one, none twice, in the order of the pages. With the pages
    /// the item has, pending ones counted, at most 1,000 ([`ITEM_PAGES`], else
    /// `too_many_pages`).
    pub uploads: Vec<String>,
    /// The IANA name of the zone the client is in, as in [`CommitRequest`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
}

/// The answer to adding pages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PagesAdded {
    /// The pages made, in the order of the uploads, each pending until it joins the item or
    /// is refused.
    pub pages: Vec<i64>,
}

/// What `POST /api/trash/delete` deletes: `of`, the items.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemsDeletion {
    pub of: Selection,
}

/// The answer to emptying the Trash and to deleting a selection of it: the `purge` job
/// that does it, whose progress the event stream carries as `job` events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TrashEmptying {
    /// The job's ID, as its `job` events name it.
    pub job: i64,
}

/// How many items are still processing, as `GET /api/items/processing` answers: all of
/// them, trashed or not, sensitive or not. A count only, so that it shows no item the
/// caller may not see.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ProcessingItems {
    /// The items whose files are still being read, whichever place they are in.
    pub count: u64,
}

/// A collection's ID. Never given again once the collection is gone.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema,
)]
#[serde(transparent)]
pub struct CollectionId(pub i64);

impl fmt::Display for CollectionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Whether a collection holds items in a manual order or stores a query.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CollectionKind {
    /// Holds items in a manual order and may hold collections.
    Regular,
    /// Stores a query and a sort, and holds no collections.
    Smart,
    /// A kind this build does not know; a newer server sent it. Never sent by a server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// A collection as an item is in it, or a step of a collection's path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CollectionRef {
    pub id: CollectionId,
    pub name: String,
}

/// One collection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Collection {
    pub id: CollectionId,
    pub name: String,
    pub kind: CollectionKind,
    /// The collection it is in; null at the top level.
    pub parent: Option<CollectionId>,
    /// Its ancestors from the top level, nearest last; empty at the top level.
    pub path: Vec<CollectionRef>,
    /// How many untrashed items the caller sees are in the collection or any collection
    /// beneath it, each counted once; for a smart collection, how many its query matches
    /// (dates read in UTC), null while the query has mistakes.
    pub item_count: Option<u64>,
    /// How many collections are beneath it, at every depth; 0 for a smart one, and from
    /// a server that answered before it was added.
    #[serde(default)]
    pub collection_count: u64,
    /// A smart collection's query, as it was given; null for a regular one.
    pub query: Option<String>,
    /// A smart collection's sort, in the library's spelling; null for the default and for a
    /// regular collection.
    pub sort: Option<String>,
}

/// One collection as a list of children shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CollectionSummary {
    pub id: CollectionId,
    pub name: String,
    pub kind: CollectionKind,
    /// As `Collection::item_count`.
    pub item_count: Option<u64>,
}

/// What a request for a range of collections asks for, in the query string.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct CollectionsQuery {
    /// The collection whose children to list; the top-level collections when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<CollectionId>,
    /// How many collections to skip from the start of the order. Defaults to 0.
    #[serde(default)]
    pub offset: u32,
    /// How many collections to return, 1 to 500. Defaults to 100.
    #[serde(default = "default_limit")]
    pub limit: u32,
    /// The `until` of an earlier range of the same list, which leaves out the collections
    /// made after it. Leave it out on the first range and on a reload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
}

/// A range of a collection's children, or of the top-level collections, in their manual
/// order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CollectionRange {
    /// How many collections the list holds, as of `until`.
    pub total: u64,
    /// The position of the first of `collections`.
    pub offset: u32,
    /// The snapshot: the greatest collection ID in the list when it was first read, or the
    /// one the request sent. Send it back with every later range of the same list. Null
    /// when the list was empty.
    pub until: Option<i64>,
    pub collections: Vec<CollectionSummary>,
}

/// A smart collection's stored query and sort. The query is checked against the library
/// when it is given (`invalid_query` lists its mistakes); the sort is checked when given
/// too: it parses, names a field the library has, and is one a search offers (not
/// `collection` or `trashed`), and it is stored in the library's spelling.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SmartQuery {
    /// The query, as given. An empty one is allowed.
    pub query: String,
    /// The sort, the default when left out; kept in the library's spelling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
}

/// What `POST /api/collections` makes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewCollection {
    /// At most 128 characters, no control characters and no `/`; not the name of a
    /// collection in the same parent, ignoring case.
    pub name: String,
    /// The regular collection to put it in; the top level when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<CollectionId>,
    /// Makes a smart collection holding this query and sort; a regular one when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smart: Option<SmartQuery>,
}

/// What `PATCH /api/collections/{id}` changes. Each field present is one change, and all
/// are applied or none: the name, then the move and the order, then the query and sort.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CollectionChange {
    /// The new name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Absent: the collection stays. Null: it moves to the top level. An ID: it moves into
    /// that regular collection, to the end unless `before` says where.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<CollectionId>)]
    pub parent: Option<Option<CollectionId>>,
    /// Absent: the collection keeps its place (or goes to the end, when moved). An ID: it
    /// goes before that sibling. Null: it goes to the end of its siblings.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<CollectionId>)]
    pub before: Option<Option<CollectionId>>,
    /// A smart collection's new query, checked against the library.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// A smart collection's new sort; null for the default.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>)]
    pub sort: Option<Option<String>>,
}

/// What `PATCH /api/collections` does: it moves several collections, with `collections`
/// and `parent`, or puts them back where they were, with `restore` alone. All or none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CollectionsMove {
    /// The collections to move, at most 100,000 ([`SELECTION_IDS`]); one named twice is
    /// moved once. Without `keep` they take the order given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collections: Option<Vec<CollectionId>>,
    /// The regular collection to put them in; null for the top level. Required with
    /// `collections`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<CollectionId>)]
    pub parent: Option<Option<CollectionId>>,
    /// The sibling to put them before, as the move leaves the siblings; null, or left out,
    /// puts them at the end. It is not among `collections`, but with `keep` it may be, when
    /// it is in `parent` already, and then means the first sibling after it that is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<CollectionId>,
    /// They take the order they have: those of one parent in their order there, the
    /// parents in the order `collections` first names one of theirs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
    /// Where to, in place of `before`; only with `keep`, for collections that are in
    /// `parent` already.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<MoveTo>,
    /// The `was` of an earlier move: each collection goes back under its parent, at its
    /// position. Alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore: Option<Vec<CollectionPlace>>,
}

/// Where a collection is in the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CollectionPlace {
    pub id: CollectionId,
    /// The collection it is in; null at the top level.
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required = true)]
    pub parent: Option<CollectionId>,
    /// Its place among its siblings: a number handed back as it was given, no more than
    /// 2^53 from 0 ([`POSITIONS`]).
    pub position: i64,
}

/// What a move of several collections did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CollectionsMoved {
    /// Every collection whose parent or position the write changed, those renumbered to
    /// make room included, with the parent and position it had. Sent back as `restore` of
    /// a [`CollectionsMove`], they undo it.
    pub was: Vec<CollectionPlace>,
}

/// What `POST /api/collections/delete` deletes: each collection named, with every
/// collection beneath it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CollectionsDelete {
    /// At most 100,000 ([`SELECTION_IDS`]). One that is no collection is passed over.
    pub collections: Vec<CollectionId>,
}

/// Items to move within a regular collection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemsMove {
    /// The items, at most 100,000 ([`SELECTION_IDS`]). Without `keep` they are all in the
    /// collection and take the order given.
    pub items: Vec<ItemId>,
    /// The item of the collection to put them before; null, or left out, puts them at the
    /// end. It is not among `items`, but with `keep` it may be, and then means the first
    /// item after it that is not.
    #[serde(default)]
    pub before: Option<ItemId>,
    /// The items end side by side in the order they have in the collection, whatever order
    /// `items` names them in, and one that is not in it is passed over.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
    /// Where to, in place of `before`; only with `keep`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<MoveTo>,
}

/// Where to move a selection within an order. A step goes past what the caller's grid does
/// not show, and one with nowhere to go changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MoveTo {
    Start,
    End,
    /// Before the one that precedes the first of them.
    Earlier,
    /// After the one that follows the last of them.
    Later,
}

/// What a change to a collection's items did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CollectionItemsChanged {
    /// The items added, in their order.
    pub added: Vec<ItemId>,
    /// The items taken out, each with the position it had.
    pub removed: Vec<ItemPosition>,
    /// Every item whose position the move changed, with the position it had: those renumbered
    /// to make room are among them, those this request added are not. Sent back as `put` of a
    /// [`Refile`], they undo it. Null when they are more than 100,000 ([`SELECTION_IDS`]).
    pub moved: Option<Vec<ItemPosition>>,
}

/// What `PATCH /api/collections/{id}/items` changes: `remove` is applied, then `add`, then
/// `move`, and all or none. Each names at most 100,000 items ([`SELECTION_IDS`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CollectionItemsChange {
    /// Items to add at the end, in the order given; one already there changes nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add: Vec<ItemId>,
    /// Items to remove; one not there changes nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<ItemId>,
    /// Items to move before another item, or to the end.
    #[serde(default, rename = "move", skip_serializing_if = "Option::is_none")]
    pub move_items: Option<ItemsMove>,
}

/// The keys of the built-in fields (docs/design/data-model.md), in the order the design
/// lists them. A custom field's key is none of these.
pub const BUILT_IN_KEYS: &[&str] = &[
    "title",
    "description",
    "artist",
    "album",
    "source",
    "rating",
    "date",
    "added",
    "added_by",
    "changed",
    "changed_by",
    "kind",
    "type",
    "size",
    "width",
    "height",
    "duration",
    "pages",
];

/// The built-in keys an operation may set or clear.
pub const EDITABLE_KEYS: &[&str] = &[
    "title",
    "description",
    "artist",
    "album",
    "source",
    "rating",
    "date",
];

/// Keys the query language keeps for itself. A custom field's key is none of these.
pub const QUERY_KEYWORDS: &[&str] = &["is", "in", "text"];

/// A custom field's ID. Never given again once the field is gone.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema,
)]
#[serde(transparent)]
pub struct FieldId(pub i64);

/// A choice's ID, unique across fields. Never given again once the choice is gone.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema,
)]
#[serde(transparent)]
pub struct ChoiceId(pub i64);

/// What a custom field's values are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FieldType {
    /// A string.
    Text,
    /// A finite decimal number.
    Number,
    /// A moment: an integer of milliseconds since the Unix epoch, UTC, from 0001-01-02 to
    /// 9999-12-30, both days whole.
    Date,
    /// An absolute URL.
    Url,
    /// One of the field's choices.
    Choice,
    /// A boolean.
    YesNo,
    /// A type this build does not know; a newer server sent it. Never sent by a server,
    /// and refused in a request.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// One choice of a single-choice field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Choice {
    pub id: ChoiceId,
    pub name: String,
}

/// A custom field an admin defined.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Field {
    pub id: FieldId,
    /// What a query writes to name the field; unique ignoring case.
    pub key: String,
    /// What people read; unique ignoring case.
    pub name: String,
    pub r#type: FieldType,
    /// In the order given; empty unless the field is a single choice.
    pub choices: Vec<Choice>,
}

/// What `POST /api/fields` defines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewField {
    /// At most 64 characters; one the query language can write as a key; not a built-in
    /// key or a query keyword, and not another field's key, ignoring case.
    pub key: String,
    /// At most 128 characters, no control characters; not another field's name.
    pub name: String,
    pub r#type: FieldType,
    /// The choices of a single-choice field, at least one, each a name unique within the
    /// field. Left out for any other type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

/// What `PATCH /api/fields/{id}` changes. All are applied or none: choices are removed,
/// renamed, then added, then the name, the key and the type change.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FieldChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A type that differs is refused (`in_use`) while any item has a value for the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#type: Option<FieldType>,
    /// Choices to add, after those the field has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add_choices: Vec<String>,
    /// Choices to rename, by ID; every item using one reads the new name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rename_choices: Vec<ChoiceRename>,
    /// Choices to remove; refused (`in_use`) while an item uses one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove_choices: Vec<ChoiceId>,
}

/// A field's value in JSON: a string (text, a URL, a choice's name), a number, an
/// integer (a date's milliseconds, the rating) or a boolean (yes/no).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FieldValue {
    Bool(bool),
    Integer(i64),
    Number(f64),
    Text(String),
}

/// Written by hand: derived, an untagged enum is a `oneOf`, which an integer satisfies
/// twice (as an integer and as a number), so a validating client would refuse it.
impl utoipa::PartialSchema for FieldValue {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        use utoipa::openapi::schema::{
            AnyOfBuilder, KnownFormat, ObjectBuilder, SchemaFormat, SchemaType, Type,
        };
        let branch = |kind, format| {
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(kind))
                .format(format)
        };
        AnyOfBuilder::new()
            .description(Some(
                "A field's value in JSON: a string (text, a URL, a choice's name), a number, \
                 an integer (a date's milliseconds, the rating) or a boolean (yes/no).",
            ))
            .item(branch(Type::Boolean, None))
            .item(branch(
                Type::Integer,
                Some(SchemaFormat::KnownFormat(KnownFormat::Int64)),
            ))
            .item(branch(
                Type::Number,
                Some(SchemaFormat::KnownFormat(KnownFormat::Double)),
            ))
            .item(branch(Type::String, None))
            .into()
    }
}

impl ToSchema for FieldValue {}

/// A choice to rename in a `FieldChange`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChoiceRename {
    pub id: ChoiceId,
    pub name: String,
}

/// A value to set in an `ItemFieldsChange`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemFieldSet {
    pub key: String,
    pub value: FieldValue,
}

/// A field of an item, named by its key, with the item's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ItemField {
    pub key: String,
    pub value: FieldValue,
}

/// What `PATCH /api/items/{id}/fields` changes: `clear` is applied, then `set`, and both
/// or neither.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemFieldsChange {
    /// Values to set, by key: a built-in key from `EDITABLE_KEYS` or a custom field's.
    /// A key at most once in `set` and `clear` together.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub set: Vec<ItemFieldSet>,
    /// Keys whose values are emptied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clear: Vec<String>,
}

/// What an operation requires of whoever asks. Every operation of the API declares one
/// (or none, when it is public), and the OpenAPI document lists it as the operation's
/// security requirement.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Browse, search, view, play slideshows.
    View,
    /// Add items; tag; file into collections; edit fields.
    EditItems,
    /// Create tags and collections.
    CreateTagsAndCollections,
    /// Mark triaged; mark sensitive; move to the Trash; restore, which needs seeing it.
    Triage,
    /// Combine and split items; rotate and crop.
    Reshape,
    /// Rename, move, merge or delete tags.
    ManageTags,
    /// Rename, move, reorder and delete collections; change a smart collection's query.
    ArrangeCollections,
    /// Define custom fields.
    DefineFields,
    /// Empty the Trash.
    EmptyTrash,
    /// Export and import.
    ExportImport,
    /// Manage users, invites and devices; server settings.
    Administer,
    /// What everyone may do with their own account: see who they are, list and revoke
    /// their own devices, add a device, and set this device's name and sensitive opt-in.
    OwnAccount,
    /// A capability this build does not know; a newer server sent it. Never sent by a
    /// server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// A person who uses the library.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct User {
    pub id: i64,
    /// Unique in the library, ignoring ASCII case.
    pub name: String,
    pub role: Role,
    /// Whether an admin has granted this user the right to see sensitive items. They see
    /// them only on a device where they have also turned them on.
    pub sensitive_granted: bool,
    /// Whether this is the library's owner: the user of the computer the server runs on.
    /// The owner is an admin and cannot be removed or demoted.
    pub owner: bool,
    /// Milliseconds since the Unix epoch, UTC.
    pub created_at: i64,
}

/// One client installation, belonging to a user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Device {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    /// Whether this is the computer the server runs on, reached over its local socket.
    /// It holds no token and cannot be revoked.
    pub local: bool,
    /// Whether its user has turned sensitive items on for this device.
    pub shows_sensitive: bool,
    /// Milliseconds since the Unix epoch, UTC.
    pub created_at: i64,
    /// When the device last made a request, to the minute; milliseconds since the Unix
    /// epoch, UTC. Null if it never has.
    pub last_seen_at: Option<i64>,
}

/// What `GET /api/me` returns: who is asking, from which device, and what they may do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Me {
    pub user: User,
    pub device: Device,
    /// Every capability the user's role carries, so that a client leaves out the
    /// controls for what it may not do.
    pub capabilities: Vec<Capability>,
    /// Whether sensitive items are shown to this device: the user's grant and the
    /// device's opt-in are both on.
    pub sees_sensitive: bool,
    /// The base URLs the server's network listener can be reached at now, such as
    /// `http://100.101.102.103:4673`, a Tailscale address first. Empty when it is off.
    pub addresses: Vec<String>,
}

/// What `POST /api/prove` asks for: a proof that the server is the library a device is
/// paired with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProveRequest {
    /// The asking device's id.
    pub device: i64,
    /// 32 random bytes the device makes for this one request, as 64 hex characters.
    pub challenge: String,
}

/// What `POST /api/prove` returns. A device the library does not know gets one of the
/// same shape, whose proof matches for no one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Proof {
    /// The library's identity, 32 lowercase hex characters. The proof does not cover it.
    pub library_id: String,
    /// 64 lowercase hex characters: the BLAKE3 keyed hash of the text
    /// `hoard library proof v1` followed by the challenge's 32 bytes, its key the BLAKE3
    /// hash of the 32 bytes of the device's token.
    pub proof: String,
}

/// What `PATCH /api/users/{id}` changes. Each field present is one change; the others
/// stay as they are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UserChange {
    /// A new name, unique in the library ignoring ASCII case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A new role. The owner's cannot change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// Grant or withdraw the right to see sensitive items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensitive_granted: Option<bool>,
}

/// What `PATCH /api/me/device` changes on the device making the request.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DeviceChange {
    /// A new name for this device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Turn sensitive items on or off for this device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shows_sensitive: Option<bool>,
}

/// What `POST /api/invites` asks for: an invite for a new user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct InviteRequest {
    /// The new user's name, unique in the library ignoring ASCII case.
    pub name: String,
    /// The new user's role.
    pub role: Role,
}

/// A pairing code just made, which `POST /api/invites` and `POST /api/me/codes` return.
/// This is the only time the code is shown.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CodeMade {
    /// The code's id, for asking its state or withdrawing it.
    pub id: i64,
    /// The code: 32 lowercase hex characters.
    pub code: String,
    /// What a QR code holds and a person opens:
    /// `hoard://pair?to=<address, percent-encoded>&to=<another>&code=<code>`, with one
    /// `to` for each address `GET /api/sharing` reports, in its order.
    pub link: String,
    /// Milliseconds since the Unix epoch, UTC.
    pub expires_at: i64,
}

impl fmt::Debug for CodeMade {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CodeMade")
            .field("id", &self.id)
            .field("code", &"..")
            .field("link", &"..")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// What `POST /api/codes/read` and `POST /api/codes/use` take to name a code.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeRequest {
    /// The code: 32 hex characters.
    pub code: String,
}

impl fmt::Debug for CodeRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CodeRequest").field("code", &"..").finish()
    }
}

/// What a pairing code is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CodeKind {
    /// Makes a new user and pairs the device to them.
    Invite,
    /// Pairs the device to the user who made the code.
    Device,
    /// A kind this build does not know; a newer server sent it. Never sent by a server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// What a pairing code carries, which `POST /api/codes/read` returns without using the
/// code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CodeContents {
    pub kind: CodeKind,
    /// The library's name.
    pub library_name: String,
    /// The user the device will belong to: the invitee's name for an invite, the maker's
    /// for a device code.
    pub user_name: String,
    /// That user's role.
    pub role: Role,
    /// Milliseconds since the Unix epoch, UTC.
    pub expires_at: i64,
}

/// What `POST /api/codes/use` asks for.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UseCode {
    /// The code: 32 hex characters.
    pub code: String,
    /// A name for the new device.
    pub device_name: String,
}

impl fmt::Debug for UseCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UseCode")
            .field("code", &"..")
            .field("device_name", &self.device_name)
            .finish()
    }
}

/// What `POST /api/codes/use` returns: the new device and its token, shown once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PairedDevice {
    /// The device's bearer credential.
    pub token: String,
    pub user: User,
    pub device: Device,
    /// The library's name.
    pub library_name: String,
}

/// Where a pairing code stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CodeStatus {
    /// Not used and not expired.
    Waiting,
    /// Used by a device.
    Used,
    /// Not used in time.
    Expired,
    /// A state this build does not know; a newer server sent it. Never sent by a server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// What `GET /api/codes/{id}` returns to the code's maker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CodeState {
    pub id: i64,
    pub kind: CodeKind,
    /// Milliseconds since the Unix epoch, UTC.
    pub expires_at: i64,
    pub state: CodeStatus,
    /// When it was used, if it was; milliseconds since the Unix epoch, UTC.
    pub used_at: Option<i64>,
    /// The name the device that used it was given, if it was used.
    pub used_by: Option<String>,
}

/// The body of every response whose status is not a success.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ApiError {
    /// What went wrong, as a stable code. Clients decide what to show from this.
    pub code: ErrorCode,
    /// A description in English for developers and logs. Never shown to users, and not
    /// stable.
    pub message: String,
    /// For `invalid_query`, every mistake in the query, in order of position; left out
    /// otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mistakes: Vec<QueryMistake>,
    /// For `name_taken` from a move of several collections, one of those the request moved
    /// to where the name is taken; left out otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<CollectionId>,
    /// For `name_taken` of a tag's name or alias, the tag that has it; left out otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken_by: Option<TakenBy>,
    /// With `taken_by`, the name or alias refused, as the request gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// For `tags_in_use`, what uses the tags; left out otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_use: Option<TagsInUse>,
}

/// A mistake in a query, and where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct QueryMistake {
    /// Where it starts: a byte offset into the query's UTF-8 text.
    pub start: u32,
    /// Where it ends, a byte offset; equal to `start` where something missing was
    /// expected.
    pub end: u32,
    pub reason: MistakeReason,
    /// The query is unfinished here rather than wrong: typing on at its end could clear
    /// the mistake. An app waits on an unfinished mistake and marks a wrong one. Only a
    /// syntax error is ever unfinished.
    pub unfinished: bool,
}

/// Why part of a query is a mistake. Typed codes only: what the user is shown is in the
/// strings catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MistakeReason {
    /// A `"` with no closing quote.
    UnterminatedString,
    /// No operand after `-`, on either side of `or`, or inside `()`.
    MissingOperand,
    /// `:value` with no key.
    MissingKey,
    /// `key:` or `key:>` with no value.
    MissingValue,
    /// A `(` with no `)`.
    UnclosedGroup,
    /// A `)` with no `(`.
    UnexpectedCloseParen,
    /// Groups and negations nest too deep.
    TooDeep,
    /// No field has the key, and it is no keyword.
    UnknownKey,
    /// No tag has the name or alias.
    NoSuchTag,
    /// No collection has the path an `in:` names.
    NoSuchCollection,
    /// An `in:` names a smart collection.
    SmartCollection,
    /// No user has the name.
    NoSuchUser,
    /// The field has no choice of the name.
    NoSuchChoice,
    /// The value does not read for the key's type, or is not one of its words.
    NotAValue,
    /// A comparison or a range on a key with no order, or a comparison with a range or
    /// list.
    OperatorNotAllowed,
    /// A list where the key takes one value (`text:`).
    ListNotAllowed,
    /// An empty value where the key needs one (`text:""`, `is:""`, `in:""`).
    EmptyNotAllowed,
    /// A reason this build does not know; a newer server sent it. Never sent by a
    /// server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// Where a search looks: the whole library, the Inbox, or a tag or regular collection and
/// everything beneath it. Written `all`, `inbox`, `tag:{id}` or `collection:{id}`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum SearchScope {
    /// Every item not in the Trash.
    #[default]
    All,
    /// The Inbox.
    Inbox,
    /// The items carrying the tag or any tag beneath it.
    Tag(TagId),
    /// The items in the regular collection or any collection beneath it.
    Collection(CollectionId),
}

impl fmt::Display for SearchScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SearchScope::All => f.write_str("all"),
            SearchScope::Inbox => f.write_str("inbox"),
            SearchScope::Tag(tag) => write!(f, "tag:{tag}"),
            SearchScope::Collection(collection) => write!(f, "collection:{collection}"),
        }
    }
}

impl FromStr for SearchScope {
    type Err = String;

    fn from_str(text: &str) -> Result<SearchScope, String> {
        let id = |digits: &str| {
            (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
                .then(|| digits.parse::<i64>().ok())
                .flatten()
        };
        let scope = match text.split_once(':') {
            None if text == "all" => Some(SearchScope::All),
            None if text == "inbox" => Some(SearchScope::Inbox),
            Some(("tag", digits)) => id(digits).map(|id| SearchScope::Tag(TagId(id))),
            Some(("collection", digits)) => {
                id(digits).map(|id| SearchScope::Collection(CollectionId(id)))
            }
            _ => None,
        };
        scope.ok_or_else(|| {
            format!("{text:?} is no scope: all, inbox, tag:{{id}} or collection:{{id}}")
        })
    }
}

impl TryFrom<String> for SearchScope {
    type Error = String;

    fn try_from(text: String) -> Result<SearchScope, String> {
        text.parse()
    }
}

impl From<SearchScope> for String {
    fn from(scope: SearchScope) -> String {
        scope.to_string()
    }
}

impl utoipa::PartialSchema for SearchScope {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        use utoipa::openapi::schema::{ObjectBuilder, SchemaType, Type};
        ObjectBuilder::new()
            .schema_type(SchemaType::Type(Type::String))
            .pattern(Some("^(all|inbox|tag:[0-9]+|collection:[0-9]+)$"))
            .description(Some(
                "Where a search looks: `all`, the whole library; `inbox`; `tag:{id}`, the \
                 items carrying the tag or any tag beneath it; `collection:{id}`, the items \
                 in the regular collection or any collection beneath it.",
            ))
            .into()
    }
}

impl ToSchema for SearchScope {}

/// What `GET /api/search` asks for, in the query string.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct SearchQuery {
    /// The query, at most 4096 bytes. Empty, the default, matches every item in the
    /// scope.
    #[serde(default)]
    pub q: String,
    /// Where to look; `all` when left out.
    #[serde(default)]
    pub scope: SearchScope,
    /// The client's offset from UTC in minutes, −1080 to 1080, in which dates in the
    /// query are read. Defaults to 0, UTC.
    #[serde(default)]
    pub utc_offset: i32,
    /// The sort, as a `Sort` writes it: any field sort or random; `added:desc` when left
    /// out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
    /// How many items to skip from the start of the order. Defaults to 0.
    #[serde(default)]
    pub offset: u32,
    /// How many items to return: 1 to 500, 100 when left out; with `only=ids`, 1 to
    /// 10,000, 1,000 when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// The `until` of an earlier range of the same search, which leaves out the items
    /// added after it. Leave it out on the first range and on a reload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    /// `ids` answers the range's item IDs alone ([`GridIds`]); left out, its items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[param(inline)]
    pub only: Option<GridOnly>,
}

/// What a request for a range of a collection's items asks for, in the query string.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct CollectionItemsQuery {
    /// How many items to skip from the start of the order. Defaults to 0.
    #[serde(default)]
    pub offset: u32,
    /// How many items to return: 1 to 500, 100 when left out; with `only=ids`, 1 to
    /// 10,000, 1,000 when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// The sort, as a `Sort` writes it; the collection's default (`default_sort`) when
    /// left out: `collection` in a regular one, the saved sort in a smart one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
    /// The `until` of an earlier range of the same grid, which leaves out the items that
    /// arrived after it. Leave it out on the first range and on a reload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    /// For a smart collection, the client's offset from UTC in minutes, −1080 to 1080, in
    /// which dates in its query are read. Defaults to 0, UTC.
    #[serde(default)]
    pub utc_offset: i32,
    /// `ids` answers the range's item IDs alone ([`GridIds`]); left out, its items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[param(inline)]
    pub only: Option<GridOnly>,
}

/// Something the server tells a client over its event stream, `GET /api/events`: the
/// `data` of one server-sent event. Each event's `id` is `<instance>-<sequence>`, which a
/// client that reconnects sends back as `Last-Event-ID`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerEvent {
    /// Items changed. A grid of one of `places` may have changed; an item on screen
    /// among `items` should be fetched again.
    ItemsChanged {
        /// The items; empty when `many`.
        items: Vec<ItemId>,
        /// Whether the change is of too many items to name: every grid of `places` may
        /// have changed, and any item on screen. Left out when false.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        many: bool,
        /// The places the items were in before the change or are in after it.
        places: Vec<Place>,
        /// The device that made the change, or null for the server's own work.
        device: Option<i64>,
    },
    /// The tag tree changed: a tag was made, renamed, moved, merged or deleted. What shows
    /// tags should be fetched again.
    TagsChanged {
        /// The device that made the change, or null for the server's own work.
        device: Option<i64>,
    },
    /// A collection itself was made, changed or deleted (not the items in it). What
    /// shows collections should be fetched again.
    CollectionsChanged {
        /// The device that made the change, or null for the server's own work.
        device: Option<i64>,
    },
    /// A field definition was made, changed or deleted. What shows fields, their sort
    /// keys or a query over them should be fetched again.
    FieldsChanged {
        /// The device that made the change, or null for the server's own work.
        device: Option<i64>,
    },
    /// The user's own account changed: their role, name, sensitive access, or a device's
    /// `shows_sensitive`. Sent only to the event streams of that user.
    MeChanged {
        /// The device that made the change, or null for the server's own work.
        device: Option<i64>,
    },
    /// The network listener was opened or closed (`PUT /api/sharing`). What shows it
    /// should read `GET /api/sharing` again.
    SharingChanged {
        /// The device that made the change, or null for the server's own work.
        device: Option<i64>,
    },
    /// Something happened to a background job.
    Job {
        job: i64,
        /// The job's kind.
        kind: String,
        happened: JobHappened,
    },
    /// A code the user made was used, by a new device. Sent only to the event streams
    /// of the user who made the code.
    CodeUsed {
        /// The code's id, as `POST /api/me/codes` answered.
        code: i64,
        /// The new device's name.
        used_by: String,
    },
    /// A processing item was refused and deleted: it never becomes ready. Sent to the
    /// streams that would have been told of it becoming ready; `GET /api/items/{id}`
    /// answers 410 with the reason as its code for 30 days.
    ItemRefused {
        item: ItemId,
        reason: RefusalReason,
        /// The device that committed the item, or that added the page refused last; null when
        /// no device did.
        device: Option<i64>,
    },
    /// One page of an item was refused by itself and deleted; the item goes on without it.
    /// Sent to the streams an `item_refused` of the item would reach; `GET
    /// /api/items/{id}/pages/{page}` answers 410 with the reason as its code for 30 days.
    /// An item whose every page is refused is announced by `item_refused` instead.
    PageRefused {
        item: ItemId,
        page: i64,
        reason: RefusalReason,
        /// The device that added the file, or null when no device did.
        device: Option<i64>,
    },
    /// A processing item's video or sound is being converted: `done` milliseconds of its
    /// `total`, published at most once a second while it converts. Sent to the streams
    /// that will be told of it becoming ready.
    Converting {
        item: ItemId,
        /// The page being converted. 0 from a server that sent it before it was added.
        #[serde(default)]
        page: i64,
        /// Milliseconds converted.
        done: u64,
        /// The item's whole length in milliseconds.
        total: u64,
    },
    /// Events were missed, or the stream could not resume from the `Last-Event-ID`
    /// sent: what is shown must be fetched again. Its `id` is the latest event's, which
    /// the stream may have carried already, so a client does not drop an event for an
    /// ID it has seen.
    Reset,
    /// An event this build does not know; a newer server sent it. Never sent by a
    /// server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// Why an item or a page was refused, in an `item_refused` or a `page_refused` event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RefusalReason {
    /// The file is not media Hoard takes: `ffprobe` refused it, it holds no picture or
    /// sound, or it is an SVG.
    NotMedia,
    /// The library could not read or convert the file.
    NotConvertible,
    /// A reason this build does not know; a newer server sent it. Never sent by a server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// A place a change notice names: a grid that may have changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Every item not in the Trash.
    All,
    /// Every untrashed item not yet triaged.
    Inbox,
    /// Every trashed item.
    Trash,
    /// A place this build does not know; a newer server sent it. Never sent by a server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// What happened to a background job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum JobHappened {
    /// An attempt began; the first is 1.
    Started { attempt: u32 },
    /// The job has done `done` of `total`, in units of its kind's choosing.
    Progress { done: u64, total: u64 },
    /// It succeeded.
    Succeeded,
    /// It failed and will be tried again, not before `at`.
    Retrying { at: i64, error: String },
    /// It failed for good.
    Failed { error: String },
    /// The server stopped while it ran; it is back in the queue.
    Requeued,
    /// A state this build does not know; a newer server sent it. Never sent by a server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// The stable, machine-readable reason a request failed.
///
/// A code is never renamed or reused. A new one may be added without raising
/// [`API_VERSION`], so a client reads a code it does not know as [`ErrorCode::Unknown`]
/// and falls back on the status.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Nothing is found at the path.
    NotFound,
    /// The path exists but does not take the request's method.
    MethodNotAllowed,
    /// The server failed in a way the request could not have caused.
    Internal,
    /// The request carries no credential the server accepts: no token, one that is not
    /// a token, or one that matches no device, as when the device was revoked.
    Unauthenticated,
    /// Whoever asked lacks the capability the operation requires.
    Forbidden,
    /// The request's body, path or query does not parse or is not valid.
    InvalidRequest,
    /// Another user has the name; another tag has the name or alias; another collection in
    /// the same parent has the name; another field has the key or name; or a field has
    /// another choice of the name.
    NameTaken,
    /// The change would remove or demote the library's owner, or revoke the local
    /// device, neither of which can be.
    Permanent,
    /// The network listener's port is taken by another program.
    PortInUse,
    /// The pairing code was used already.
    CodeUsed,
    /// The pairing code is past its time.
    CodeExpired,
    /// The network listener is closed, or open with no address to report, so a pairing
    /// link would have no address to carry.
    NotSharing,
    /// An upload's offset is not the one the request names.
    OffsetMismatch,
    /// The upload is past its time and is being deleted.
    UploadExpired,
    /// The field's type cannot change, or the choice cannot be removed, while items use
    /// it.
    InUse,
    /// The upload is longer than the free space on the library's disk.
    UploadTooLarge,
    /// An upload named by a commit has not received all its bytes.
    UploadIncomplete,
    /// Tags asked to be deleted only if unused are in use; `in_use` says how.
    TagsInUse,
    /// The request's content type is not the one the operation takes.
    UnsupportedMediaType,
    /// The request does not name a tus version the server speaks.
    UnsupportedVersion,
    /// The query has mistakes, which the error's `mistakes` list.
    InvalidQuery,
    /// A byte range lies outside the file.
    RangeNotSatisfiable,
    /// The server is stopping, and does not start what the request asks for.
    Stopping,
    /// The item, or the page, was refused: its file is not media Hoard takes.
    NotMedia,
    /// The item, or the page, was refused: the library could not read or convert its file.
    NotConvertible,
    /// The item is not in the Trash, and only an item there can be deleted for good.
    NotTrashed,
    /// The smart collection a selection names has another query by now, so what it holds
    /// is not what was selected.
    ResultChanged,
    /// An item would have more pages than an item holds ([`ITEM_PAGES`]).
    TooManyPages,
    /// A code this build does not know; a newer server sent it. Never sent by a server,
    /// and left out of the OpenAPI document.
    #[serde(other, skip_serializing)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn a_tag_from_an_older_server_has_no_counts_of_its_own() {
        let tag: Tag = serde_json::from_value(json!({
            "id": 1, "name": "a", "aliases": [], "parent": null, "path": [], "item_count": 2,
        }))
        .unwrap();
        assert_eq!(
            (tag.own_item_count, tag.in_use, tag.child_count),
            (0, false, 0)
        );
        let summary: TagSummary = serde_json::from_value(json!({
            "id": 1, "name": "a", "aliases": [], "item_count": 2,
        }))
        .unwrap();
        assert_eq!(
            (summary.child_count, summary.path, summary.alias),
            (0, vec![], None)
        );
    }

    /// A date is an integer, and an integer is also a decimal: a validating client must
    /// accept it by one branch at least, which a `oneOf` of both would refuse.
    #[test]
    fn a_field_values_schema_is_any_of_its_branches() {
        use utoipa::PartialSchema;
        let schema = serde_json::to_value(FieldValue::schema()).unwrap();
        assert!(schema.get("oneOf").is_none(), "{schema}");
        let types: Vec<&str> = schema["anyOf"]
            .as_array()
            .unwrap()
            .iter()
            .map(|branch| branch["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, ["boolean", "integer", "number", "string"]);
    }

    #[test]
    fn a_grid_item_from_an_older_server_has_no_original() {
        let item: GridItem = serde_json::from_value(json!({
            "id": "00000000000000000000000000000000",
            "kind": "image",
            "title": null,
            "file_name": null,
            "duration_ms": null,
            "file": null,
            "page_count": 1,
            "sort_value": null,
        }))
        .unwrap();
        assert!(!item.has_original);
    }

    #[test]
    fn server_info_wire_form() {
        let info = ServerInfo {
            api_version: 1,
            server_version: "0.1.0".to_owned(),
            library_name: "lounge".to_owned(),
            library_id: "ab".repeat(16),
        };
        assert_eq!(
            serde_json::to_value(&info).unwrap(),
            json!({
                "api_version": 1,
                "server_version": "0.1.0",
                "library_name": "lounge",
                "library_id": "abababababababababababababababab",
            })
        );
    }

    #[test]
    fn prove_wire_forms() {
        let challenge = "11".repeat(32);
        let request: ProveRequest =
            serde_json::from_value(json!({"device": 7, "challenge": challenge})).unwrap();
        assert_eq!(
            request,
            ProveRequest {
                device: 7,
                challenge: challenge.clone(),
            }
        );
        for bad in [
            json!({"device": 7}),
            json!({"challenge": challenge}),
            json!({"device": 7, "challenge": challenge, "token": "x"}),
        ] {
            assert!(
                serde_json::from_value::<ProveRequest>(bad.clone()).is_err(),
                "{bad}"
            );
        }
        let proof = Proof {
            library_id: "ab".into(),
            proof: "cd".into(),
        };
        assert_eq!(
            serde_json::to_value(&proof).unwrap(),
            json!({"library_id": "ab", "proof": "cd"})
        );
    }

    #[test]
    fn sharing_wire_forms() {
        let sharing = Sharing {
            on: true,
            addresses: vec!["http://100.101.102.103:4673".to_owned()],
        };
        assert_eq!(
            serde_json::to_value(&sharing).unwrap(),
            json!({"on": true, "addresses": ["http://100.101.102.103:4673"]})
        );
        let change: SharingChange = serde_json::from_value(json!({"on": false})).unwrap();
        assert_eq!(change, SharingChange { on: false });
        assert!(serde_json::from_value::<SharingChange>(json!({"on": true, "port": 1})).is_err());
        assert!(serde_json::from_value::<SharingChange>(json!({})).is_err());
    }

    #[test]
    fn error_wire_form() {
        let error = ApiError {
            code: ErrorCode::MethodNotAllowed,
            message: "no".to_owned(),
            mistakes: vec![],
            collection: None,
            taken_by: None,
            refused: None,
            in_use: None,
        };
        assert_eq!(
            serde_json::to_value(&error).unwrap(),
            json!({"code": "method_not_allowed", "message": "no"})
        );
    }

    #[test]
    fn an_error_carries_mistakes_only_when_it_has_some() {
        let error = ApiError {
            code: ErrorCode::InvalidQuery,
            message: "the query has mistakes".to_owned(),
            mistakes: vec![QueryMistake {
                start: 4,
                end: 9,
                reason: MistakeReason::NoSuchTag,
                unfinished: false,
            }],
            collection: None,
            taken_by: None,
            refused: None,
            in_use: None,
        };
        let json = json!({
            "code": "invalid_query",
            "message": "the query has mistakes",
            "mistakes": [{"start": 4, "end": 9, "reason": "no_such_tag", "unfinished": false}],
        });
        assert_eq!(serde_json::to_value(&error).unwrap(), json);
        assert_eq!(serde_json::from_value::<ApiError>(json).unwrap(), error);
        let plain: ApiError =
            serde_json::from_value(json!({"code": "not_found", "message": "gone"})).unwrap();
        assert!(plain.mistakes.is_empty());
        let reason: MistakeReason = serde_json::from_value(json!("too_vague")).unwrap();
        assert_eq!(reason, MistakeReason::Unknown);
        assert!(serde_json::to_string(&MistakeReason::Unknown).is_err());
    }

    #[test]
    fn a_search_scope_is_written_as_a_string() {
        for (scope, text) in [
            (SearchScope::All, "all"),
            (SearchScope::Inbox, "inbox"),
            (SearchScope::Tag(TagId(7)), "tag:7"),
            (SearchScope::Collection(CollectionId(12)), "collection:12"),
        ] {
            assert_eq!(serde_json::to_value(scope).unwrap(), json!(text));
            assert_eq!(
                serde_json::from_value::<SearchScope>(json!(text)).unwrap(),
                scope
            );
        }
        for bad in [
            "",
            "trash",
            "tag:",
            "tag:x",
            "collection:-",
            "tag:1:2",
            "All",
        ] {
            assert!(
                serde_json::from_value::<SearchScope>(json!(bad)).is_err(),
                "{bad}"
            );
        }
        let query: SearchQuery = serde_json::from_value(json!({})).unwrap();
        assert_eq!(
            query,
            SearchQuery {
                q: String::new(),
                scope: SearchScope::All,
                utc_offset: 0,
                sort: None,
                offset: 0,
                limit: None,
                until: None,
                only: None,
            }
        );
        assert!(serde_json::from_value::<SearchQuery>(json!({"order": "x"})).is_err());
    }

    #[test]
    fn codes_read_back_as_written() {
        for code in [
            ErrorCode::NotFound,
            ErrorCode::MethodNotAllowed,
            ErrorCode::Internal,
            ErrorCode::Unauthenticated,
            ErrorCode::Forbidden,
            ErrorCode::InvalidRequest,
            ErrorCode::NameTaken,
            ErrorCode::Permanent,
            ErrorCode::PortInUse,
            ErrorCode::CodeUsed,
            ErrorCode::CodeExpired,
            ErrorCode::NotSharing,
            ErrorCode::Stopping,
            ErrorCode::NotMedia,
            ErrorCode::NotConvertible,
            ErrorCode::NotTrashed,
            ErrorCode::ResultChanged,
            ErrorCode::TooManyPages,
        ] {
            let text = serde_json::to_string(&code).unwrap();
            assert_eq!(serde_json::from_str::<ErrorCode>(&text).unwrap(), code);
        }
    }

    #[test]
    fn a_code_from_a_newer_server_reads_as_unknown() {
        let error: ApiError =
            serde_json::from_value(json!({"code": "teapot", "message": "short and stout"}))
                .unwrap();
        assert_eq!(error.code, ErrorCode::Unknown);
    }

    #[test]
    fn capability_and_role_wire_forms() {
        assert_eq!(
            serde_json::to_value(Capability::CreateTagsAndCollections).unwrap(),
            json!("create_tags_and_collections")
        );
        assert_eq!(serde_json::to_value(Role::Admin).unwrap(), json!("admin"));
        let capability: Capability = serde_json::from_value(json!("time_travel")).unwrap();
        assert_eq!(capability, Capability::Unknown);
        let role: Role = serde_json::from_value(json!("curator")).unwrap();
        assert_eq!(role, Role::Unknown);
        assert!(serde_json::to_string(&Capability::Unknown).is_err());
        assert!(serde_json::to_string(&Role::Unknown).is_err());
    }

    #[test]
    fn a_change_leaves_out_what_it_does_not_change_and_refuses_what_it_does_not_know() {
        let change = UserChange {
            role: Some(Role::Editor),
            ..UserChange::default()
        };
        assert_eq!(
            serde_json::to_value(&change).unwrap(),
            json!({"role": "editor"})
        );
        let empty: UserChange = serde_json::from_value(json!({})).unwrap();
        assert_eq!(empty, UserChange::default());
        assert!(serde_json::from_value::<UserChange>(json!({"rol": "editor"})).is_err());
        assert!(serde_json::from_value::<DeviceChange>(json!({"token": "x"})).is_err());
    }

    #[test]
    fn unknown_is_not_a_code_servers_send() {
        assert!(serde_json::to_string(&ErrorCode::Unknown).is_err());
    }

    #[test]
    fn an_item_id_is_a_version_7_uuid_written_hyphenated() {
        let id = ItemId::new_v7(0x0123_4567_89ab, [0xff; 10]);
        assert_eq!(id.0.get_version_num(), 7);
        let text = id.to_string();
        assert!(text.starts_with("01234567-89ab-7"), "{text}");
        assert_eq!(serde_json::to_value(id).unwrap(), json!(text));
        let back: ItemId = serde_json::from_value(json!(text)).unwrap();
        assert_eq!(back, id);
        assert_eq!(text.parse::<ItemId>().unwrap(), id);
        assert_eq!(ItemId::from_bytes(*id.as_bytes()), id);
        assert!(serde_json::from_value::<ItemId>(json!("nope")).is_err());
    }

    #[test]
    fn item_ids_of_later_milliseconds_sort_later() {
        let early = ItemId::new_v7(1_000, [0xff; 10]);
        let late = ItemId::new_v7(1_001, [0; 10]);
        assert!(early < late);
        assert!(early.as_bytes() < late.as_bytes());
    }

    #[test]
    fn kind_and_attachment_role_wire_forms() {
        assert_eq!(
            serde_json::to_value(Kind::Animation).unwrap(),
            json!("animation")
        );
        assert_eq!(
            serde_json::to_value(AttachmentRole::Subtitles).unwrap(),
            json!("subtitles")
        );
        let kind: Kind = serde_json::from_value(json!("hologram")).unwrap();
        assert_eq!(kind, Kind::Unknown);
        let role: AttachmentRole = serde_json::from_value(json!("poster")).unwrap();
        assert_eq!(role, AttachmentRole::Unknown);
        assert!(serde_json::to_string(&Kind::Unknown).is_err());
        assert!(serde_json::to_string(&AttachmentRole::Unknown).is_err());
    }

    #[test]
    fn a_commit_has_defaults_and_refuses_what_it_does_not_know() {
        let request: CommitRequest = serde_json::from_value(json!({"uploads": ["a"]})).unwrap();
        assert_eq!(
            request,
            CommitRequest {
                uploads: vec!["a".into()],
                ..CommitRequest::default()
            }
        );
        assert!(serde_json::from_value::<CommitRequest>(json!({"uploads": [], "x": 1})).is_err());
        assert!(serde_json::from_value::<CommitRequest>(json!({})).is_err());
        let hidden = Committed {
            outcome: CommitOutcome::Hidden,
            item: None,
            pages: vec![],
        };
        assert_eq!(
            serde_json::to_value(&hidden).unwrap(),
            json!({"outcome": "hidden", "item": null, "pages": []})
        );
        // An older server's answer names no pages.
        assert_eq!(
            serde_json::from_value::<Committed>(json!({"outcome": "hidden", "item": null}))
                .unwrap(),
            hidden
        );
        let outcome: CommitOutcome = serde_json::from_value(json!("merged")).unwrap();
        assert_eq!(outcome, CommitOutcome::Unknown);
        assert!(serde_json::to_string(&CommitOutcome::Unknown).is_err());
    }

    #[test]
    fn a_grid_query_has_defaults_and_refuses_what_it_does_not_know() {
        let query: GridQuery = serde_json::from_value(json!({})).unwrap();
        assert_eq!(
            query,
            GridQuery {
                offset: 0,
                limit: None,
                sort: None,
                until: None,
                only: None
            }
        );
        let query: GridQuery =
            serde_json::from_value(json!({"sort": "trashed:asc", "until": 5})).unwrap();
        assert_eq!(
            (query.sort.as_deref(), query.until),
            (Some("trashed:asc"), Some(5))
        );
        assert!(serde_json::from_value::<GridQuery>(json!({"order": "x"})).is_err());
    }

    #[test]
    fn a_sort_reads_back_as_written() {
        for (text, sort) in [
            (
                "title:asc",
                Sort::Field {
                    key: "title".into(),
                    descending: false,
                },
            ),
            (
                "rating:desc",
                Sort::Field {
                    key: "rating".into(),
                    descending: true,
                },
            ),
            ("random:0", Sort::Random { seed: 0 }),
            ("random:4294967295", Sort::Random { seed: u32::MAX }),
            ("collection", Sort::Collection),
            ("trashed:asc", Sort::Trashed { descending: false }),
            ("trashed:desc", Sort::Trashed { descending: true }),
        ] {
            assert_eq!(text.parse::<Sort>(), Ok(sort.clone()), "{text}");
            assert_eq!(sort.to_string(), text);
            assert_eq!(serde_json::to_value(&sort).unwrap(), json!(text));
            assert_eq!(serde_json::from_value::<Sort>(json!(text)).unwrap(), sort);
        }
        assert_eq!(Sort::added_newest().to_string(), "added:desc");
    }

    #[test]
    fn a_sorts_words_ignore_case_and_its_key_is_kept_as_written() {
        assert_eq!(
            "Title:ASC".parse::<Sort>(),
            Ok(Sort::Field {
                key: "Title".into(),
                descending: false
            })
        );
        assert_eq!("COLLECTION".parse::<Sort>(), Ok(Sort::Collection));
        assert_eq!("Random:7".parse::<Sort>(), Ok(Sort::Random { seed: 7 }));
        assert_eq!(
            "Trashed:Desc".parse::<Sort>(),
            Ok(Sort::Trashed { descending: true })
        );
    }

    #[test]
    fn a_sort_that_does_not_parse_is_refused() {
        for bad in [
            "",
            "title",
            "title:",
            ":asc",
            "title:up",
            "title:asc:desc",
            "random",
            "random:",
            "random:x",
            "random:-1",
            "random:+1",
            "random:4294967296",
            "random:asc",
            "trashed",
            "trashed:7",
            "added_newest",
        ] {
            assert!(bad.parse::<Sort>().is_err(), "{bad}");
            assert!(serde_json::from_value::<Sort>(json!(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_item_state_change_refuses_what_it_does_not_know() {
        let change: ItemStateChange = serde_json::from_value(json!({"trashed": true})).unwrap();
        assert_eq!(
            change,
            ItemStateChange {
                trashed: Some(true),
                ..ItemStateChange::default()
            }
        );
        assert!(serde_json::from_value::<ItemStateChange>(json!({"title": "x"})).is_err());
    }

    #[test]
    fn a_selection_change_wire_forms() {
        let id = ItemId::new_v7(1_000, [0; 10]);
        let change = |of| SelectionChange {
            of: Some(of),
            inbox: Some(false),
            ..SelectionChange::default()
        };
        let everything = |within| {
            change(Selection::All(Everything {
                r#in: within,
                sort: None,
                until: 5,
                except: vec![],
            }))
        };
        for (value, json) in [
            (
                change(Selection::Items(vec![id])),
                json!({"of": {"items": [id.to_string()]}, "inbox": false}),
            ),
            (
                everything(Within::Place {
                    place: Place::Trash,
                }),
                json!({"of": {"all": {"in": {"place": "trash"}, "until": 5}}, "inbox": false}),
            ),
            (
                everything(Within::Tag { tag: TagId(3) }),
                json!({"of": {"all": {"in": {"tag": 3}, "until": 5}}, "inbox": false}),
            ),
            (
                everything(Within::Collection {
                    collection: CollectionId(4),
                    query: Some("cat".into()),
                    utc_offset: 60,
                }),
                json!({"of": {"all": {
                    "in": {"collection": 4, "query": "cat", "utc_offset": 60}, "until": 5,
                }}, "inbox": false}),
            ),
            (
                everything(Within::Search {
                    search: SearchWithin {
                        q: "cat".into(),
                        scope: SearchScope::Tag(TagId(1)),
                        utc_offset: 0,
                    },
                }),
                json!({"of": {"all": {
                    "in": {"search": {"q": "cat", "scope": "tag:1", "utc_offset": 0}}, "until": 5,
                }}, "inbox": false}),
            ),
        ] {
            assert_eq!(serde_json::to_value(&value).unwrap(), json);
            assert_eq!(
                serde_json::from_value::<SelectionChange>(json).unwrap(),
                value
            );
        }
    }

    #[test]
    fn a_selection_change_refuses_what_it_does_not_know_at_any_level() {
        let all = |within: Value| json!({"of": {"all": {"in": within, "until": 5}}, "inbox": true});
        for good in [
            all(json!({"place": "all"})),
            all(json!({"collection": 1})),
            all(json!({"search": {}})),
        ] {
            assert!(
                serde_json::from_value::<SelectionChange>(good.clone()).is_ok(),
                "{good}"
            );
        }
        for bad in [
            json!({"of": {"items": []}, "title": "x"}),
            json!({"of": {"items": []}, "field": {"key": "rating"}}),
            json!({"of": {"items": []}, "field": {"value": 1}}),
            json!({"of": {"items": []}, "field": {"key": "rating", "value": [1]}}),
            json!({"of": {"items": []}, "field": {"key": "rating", "value": 1, "x": 1}}),
            json!({"restore": {"key": "rating"}}),
            json!({"restore": {"key": "rating", "was": [{"items": []}]}}),
            json!({"restore": {"key": "rating", "was": [{"value": 1}]}}),
            json!({"restore": {"key": "rating", "was": [], "x": 1}}),
            json!({"restore": {"key": "rating", "was": [{"value": 1, "items": [], "x": 1}]}}),
            json!({"of": {}, "inbox": true}),
            json!({"of": {"some": []}, "inbox": true}),
            json!({"of": {"items": [], "x": 1}, "inbox": true}),
            json!({"of": {"items": [], "all": {"in": {"place": "all"}, "until": 5}}}),
            json!({"of": {"all": {"in": {"place": "all"}}}, "inbox": true}),
            json!({"of": {"all": {"until": 5}}, "inbox": true}),
            json!({"of": {"all": {"in": {"place": "all"}, "until": 5, "x": 1}}}),
            all(json!({})),
            all(json!({"place": "all", "x": 1})),
            all(json!({"place": "all", "tag": 1})),
            all(json!({"tag": 1, "query": "cat"})),
            all(json!({"collection": 1, "place": "all"})),
            all(json!({"collection": 1, "x": 1})),
            all(json!({"search": {"q": "", "x": 1}})),
            all(json!({"search": {"q": "", "sort": "added:asc"}})),
            all(json!({"search": {}, "place": "all"})),
        ] {
            assert!(
                serde_json::from_value::<SelectionChange>(bad.clone()).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn an_edit_over_a_selection_wire_forms() {
        let id = ItemId::new_v7(1_000, [0; 10]);
        let of = || Some(Selection::Items(vec![id]));
        let was = || {
            vec![
                FieldWas {
                    value: None,
                    items: vec![id],
                },
                FieldWas {
                    value: Some(FieldValue::Number(3.0)),
                    items: vec![],
                },
            ]
        };
        let was_json = json!([{"value": null, "items": [id]}, {"value": 3.0, "items": []}]);
        for (value, json) in [
            (
                SelectionChange {
                    of: of(),
                    add_tag: Some(TagChoice::Name("cat".into())),
                    ..SelectionChange::default()
                },
                json!({"of": {"items": [id]}, "add_tag": "cat"}),
            ),
            (
                SelectionChange {
                    of: of(),
                    remove_tag: Some(TagId(3)),
                    ..SelectionChange::default()
                },
                json!({"of": {"items": [id]}, "remove_tag": 3}),
            ),
            (
                SelectionChange {
                    of: of(),
                    field: Some(FieldEdit {
                        key: "rating".into(),
                        value: None,
                    }),
                    ..SelectionChange::default()
                },
                json!({"of": {"items": [id]}, "field": {"key": "rating", "value": null}}),
            ),
            (
                SelectionChange {
                    restore: Some(FieldRestore {
                        key: "n".into(),
                        was: was(),
                    }),
                    ..SelectionChange::default()
                },
                json!({"restore": {"key": "n", "was": was_json}}),
            ),
        ] {
            assert_eq!(serde_json::to_value(&value).unwrap(), json);
            assert_eq!(
                serde_json::from_value::<SelectionChange>(json).unwrap(),
                value
            );
        }
        // Values that were not sent back are null, and those of no field are not there.
        for (was, json) in [
            (None, json!({"count": 0, "changed": []})),
            (Some(None), json!({"count": 0, "changed": [], "was": null})),
            (
                Some(Some(was())),
                json!({"count": 0, "changed": [], "was": was_json}),
            ),
        ] {
            let answer = ItemsChanged {
                count: 0,
                changed: Some(vec![]),
                tag: None,
                was,
                added: None,
                taken: None,
                moved: None,
            };
            assert_eq!(serde_json::to_value(&answer).unwrap(), json);
            assert_eq!(
                serde_json::from_value::<ItemsChanged>(json).unwrap(),
                answer
            );
        }
    }

    #[test]
    fn a_filing_wire_forms() {
        let id = ItemId::new_v7(1_000, [0; 10]);
        let at = |position| ItemPosition { item: id, position };
        for (value, json) in [
            (
                SelectionChange {
                    file: Some(FileItems {
                        into: CollectionId(1),
                        out_of: Some(CollectionId(2)),
                        before: Some(id),
                        order: Some(GridOrder {
                            r#in: Within::Place { place: Place::All },
                            sort: Some("title:asc".into()),
                        }),
                    }),
                    ..SelectionChange::default()
                },
                json!({"file": {"into": 1, "out_of": 2, "before": id,
                    "order": {"in": {"place": "all"}, "sort": "title:asc"}}}),
            ),
            (
                SelectionChange {
                    unfile: Some(UnfileItems {
                        out_of: CollectionId(2),
                    }),
                    ..SelectionChange::default()
                },
                json!({"unfile": {"out_of": 2}}),
            ),
            (
                SelectionChange {
                    refile: Some(Refile {
                        put: vec![PutItems {
                            collection: CollectionId(2),
                            was: vec![at(-1024)],
                        }],
                        take: Some(TakeItems {
                            collection: CollectionId(1),
                            items: vec![id],
                        }),
                    }),
                    ..SelectionChange::default()
                },
                json!({"refile": {"put": [{"collection": 2, "was": [{"item": id, "position": -1024}]}],
                    "take": {"collection": 1, "items": [id]}}}),
            ),
        ] {
            assert_eq!(serde_json::to_value(&value).unwrap(), json);
            assert_eq!(
                serde_json::from_value::<SelectionChange>(json).unwrap(),
                value
            );
        }
        for bad in [
            json!({"file": {}}),
            json!({"file": {"into": 1, "x": 1}}),
            json!({"file": {"into": 1, "order": {"in": {"place": "all"}, "until": 1}}}),
            json!({"unfile": {}}),
            json!({"unfile": {"out_of": 1, "x": 1}}),
            json!({"refile": {"x": 1}}),
            json!({"refile": {"put": [{"collection": 1, "was": [], "x": 1}]}}),
            json!({"refile": {"put": [{"collection": 1, "was": [{"item": id}]}]}}),
            json!({"refile": {"put": [{"collection": 1, "was": [{"item": id, "position": 1.5}]}]}}),
            json!({"refile": {"take": {"collection": 1, "items": [], "x": 1}}}),
        ] {
            assert!(
                serde_json::from_value::<SelectionChange>(bad.clone()).is_err(),
                "{bad}"
            );
        }
        for (added, taken, moved, json) in [
            (
                Some(None),
                Some(None),
                Some(None),
                json!({"count": 1, "changed": null, "added": null, "taken": null,
                    "moved": null}),
            ),
            (
                Some(None),
                None,
                Some(Some(vec![at(7)])),
                json!({"count": 1, "changed": null, "added": null,
                    "moved": [{"item": id, "position": 7}]}),
            ),
            (
                None,
                Some(Some(vec![at(7)])),
                None,
                json!({"count": 1, "changed": null, "taken": [{"item": id, "position": 7}]}),
            ),
        ] {
            let answer = ItemsChanged {
                count: 1,
                changed: None,
                tag: None,
                was: None,
                added,
                taken,
                moved,
            };
            assert_eq!(serde_json::to_value(&answer).unwrap(), json);
            assert_eq!(
                serde_json::from_value::<ItemsChanged>(json).unwrap(),
                answer
            );
        }
        let step = ItemsMove {
            items: vec![id],
            keep: true,
            to: Some(MoveTo::Earlier),
            ..ItemsMove::default()
        };
        let json = json!({"items": [id], "before": null, "keep": true, "to": "earlier"});
        assert_eq!(serde_json::to_value(&step).unwrap(), json);
        assert_eq!(serde_json::from_value::<ItemsMove>(json).unwrap(), step);
        assert!(serde_json::from_value::<ItemsMove>(json!({"items": [], "to": "up"})).is_err());
    }

    /// An undo sends back the number it was answered, so reading one may not move it.
    #[test]
    fn a_number_reads_back_exactly() {
        let mut bits = 0x9e37_79b9_7f4a_7c15_u64;
        for _ in 0..10_000 {
            bits = bits.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
            let number = f64::from_bits(bits);
            if !number.is_finite() {
                continue;
            }
            let written = serde_json::to_string(&FieldValue::Number(number)).unwrap();
            let read = serde_json::from_str(&written).unwrap();
            assert_eq!(FieldValue::Number(number), read, "{written}");
        }
    }

    #[test]
    fn a_change_of_more_items_than_an_answer_names_says_null() {
        let id = ItemId::new_v7(1_000, [0; 10]);
        for (changed, json) in [
            (None, json!({"count": 100_001, "changed": null})),
            (
                Some(vec![id]),
                json!({"count": 100_001, "changed": [id.to_string()]}),
            ),
        ] {
            let answer = ItemsChanged {
                count: 100_001,
                changed,
                tag: None,
                was: None,
                added: None,
                taken: None,
                moved: None,
            };
            assert_eq!(serde_json::to_value(&answer).unwrap(), json);
            assert_eq!(
                serde_json::from_value::<ItemsChanged>(json).unwrap(),
                answer
            );
        }
    }

    #[test]
    fn a_notice_says_many_only_when_it_is() {
        let many = ServerEvent::ItemsChanged {
            items: vec![],
            many: true,
            places: vec![Place::All],
            device: None,
        };
        let json = json!({
            "type": "items_changed", "items": [], "many": true, "places": ["all"], "device": null,
        });
        assert_eq!(serde_json::to_value(&many).unwrap(), json);
        assert_eq!(serde_json::from_value::<ServerEvent>(json).unwrap(), many);
    }

    #[test]
    fn server_event_wire_forms() {
        let id = ItemId::new_v7(1_000, [0; 10]);
        let changed = ServerEvent::ItemsChanged {
            items: vec![id],
            many: false,
            places: vec![Place::All, Place::Inbox],
            device: Some(3),
        };
        let json = json!({
            "type": "items_changed",
            "items": [id.to_string()],
            "places": ["all", "inbox"],
            "device": 3,
        });
        assert_eq!(serde_json::to_value(&changed).unwrap(), json);
        assert_eq!(
            serde_json::from_value::<ServerEvent>(json).unwrap(),
            changed
        );
        let by_server = ServerEvent::ItemsChanged {
            items: vec![id],
            many: false,
            places: vec![Place::Trash],
            device: None,
        };
        assert_eq!(
            serde_json::to_value(&by_server).unwrap()["device"],
            Value::Null
        );
        assert_eq!(
            serde_json::to_value(ServerEvent::Reset).unwrap(),
            json!({"type": "reset"})
        );
        let job = ServerEvent::Job {
            job: 7,
            kind: "probe".into(),
            happened: JobHappened::Retrying {
                at: 12,
                error: "busy".into(),
            },
        };
        let json = json!({
            "type": "job",
            "job": 7,
            "kind": "probe",
            "happened": {"state": "retrying", "at": 12, "error": "busy"},
        });
        assert_eq!(serde_json::to_value(&job).unwrap(), json);
        assert_eq!(serde_json::from_value::<ServerEvent>(json).unwrap(), job);
        let used = ServerEvent::CodeUsed {
            code: 4,
            used_by: "Phone".into(),
        };
        let json = json!({"type": "code_used", "code": 4, "used_by": "Phone"});
        assert_eq!(serde_json::to_value(&used).unwrap(), json);
        assert_eq!(serde_json::from_value::<ServerEvent>(json).unwrap(), used);
    }

    #[test]
    fn a_refusal_carries_its_item_reason_and_device() {
        let id = ItemId::new_v7(1_000, [0; 10]);
        for (reason, text) in [
            (RefusalReason::NotMedia, "not_media"),
            (RefusalReason::NotConvertible, "not_convertible"),
        ] {
            let refused = ServerEvent::ItemRefused {
                item: id,
                reason,
                device: Some(3),
            };
            let json = json!({
                "type": "item_refused",
                "item": id.to_string(),
                "reason": text,
                "device": 3,
            });
            assert_eq!(serde_json::to_value(&refused).unwrap(), json);
            assert_eq!(
                serde_json::from_value::<ServerEvent>(json).unwrap(),
                refused
            );
        }
        let newer: RefusalReason = serde_json::from_value(json!("too_large")).unwrap();
        assert_eq!(newer, RefusalReason::Unknown);
        assert!(serde_json::to_string(&RefusalReason::Unknown).is_err());
        assert_eq!(
            serde_json::from_value::<OlderEvent>(
                serde_json::to_value(ServerEvent::ItemRefused {
                    item: id,
                    reason: RefusalReason::NotMedia,
                    device: None,
                })
                .unwrap()
            )
            .unwrap(),
            OlderEvent::Unknown
        );
    }

    #[test]
    fn a_pages_refusal_carries_its_item_page_reason_and_device() {
        let id = ItemId::new_v7(1_000, [0; 10]);
        let refused = ServerEvent::PageRefused {
            item: id,
            page: 7,
            reason: RefusalReason::NotMedia,
            device: Some(3),
        };
        let json = json!({
            "type": "page_refused",
            "item": id.to_string(),
            "page": 7,
            "reason": "not_media",
            "device": 3,
        });
        assert_eq!(serde_json::to_value(&refused).unwrap(), json);
        assert_eq!(
            serde_json::from_value::<ServerEvent>(json.clone()).unwrap(),
            refused
        );
        assert_eq!(
            serde_json::from_value::<OlderEvent>(json).unwrap(),
            OlderEvent::Unknown
        );
    }

    #[test]
    fn a_pages_state_is_tagged_and_an_unknown_one_reads_as_unknown() {
        for (state, text) in [
            (PageState::Pending, "pending"),
            (PageState::Joined, "joined"),
        ] {
            let json = json!({"state": text});
            assert_eq!(serde_json::to_value(state).unwrap(), json);
            assert_eq!(serde_json::from_value::<PageState>(json).unwrap(), state);
        }
        let newer: PageState = serde_json::from_value(json!({"state": "waiting"})).unwrap();
        assert_eq!(newer, PageState::Unknown);
        assert!(serde_json::to_string(&PageState::Unknown).is_err());
    }

    #[test]
    fn a_conversions_progress_carries_its_item_page_and_milliseconds() {
        let id = ItemId::new_v7(1_000, [0; 10]);
        let converting = ServerEvent::Converting {
            item: id,
            page: 7,
            done: 1_500,
            total: 60_000,
        };
        let json = json!({
            "type": "converting",
            "item": id.to_string(),
            "page": 7,
            "done": 1_500,
            "total": 60_000,
        });
        assert_eq!(serde_json::to_value(&converting).unwrap(), json);
        assert_eq!(
            serde_json::from_value::<ServerEvent>(json.clone()).unwrap(),
            converting
        );
        assert_eq!(
            serde_json::from_value::<OlderEvent>(json).unwrap(),
            OlderEvent::Unknown
        );
    }

    #[test]
    fn the_change_notices_carry_their_device() {
        for (event, kind) in [
            (ServerEvent::TagsChanged { device: Some(2) }, "tags_changed"),
            (
                ServerEvent::CollectionsChanged { device: Some(2) },
                "collections_changed",
            ),
            (
                ServerEvent::FieldsChanged { device: Some(2) },
                "fields_changed",
            ),
            (ServerEvent::MeChanged { device: Some(2) }, "me_changed"),
            (
                ServerEvent::SharingChanged { device: Some(2) },
                "sharing_changed",
            ),
        ] {
            let json = json!({"type": kind, "device": 2});
            assert_eq!(serde_json::to_value(&event).unwrap(), json);
            assert_eq!(serde_json::from_value::<ServerEvent>(json).unwrap(), event);
        }
        assert_eq!(
            serde_json::to_value(ServerEvent::MeChanged { device: None }).unwrap(),
            json!({"type": "me_changed", "device": null})
        );
    }

    /// A build whose `ServerEvent` has no `code_used`: what a client older than the
    /// event reads it as.
    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum OlderEvent {
        Reset,
        #[serde(other)]
        Unknown,
    }

    #[test]
    fn a_build_without_code_used_reads_it_as_unknown() {
        let used = serde_json::to_value(ServerEvent::CodeUsed {
            code: 4,
            used_by: "Phone".into(),
        })
        .unwrap();
        assert_eq!(
            serde_json::from_value::<OlderEvent>(used).unwrap(),
            OlderEvent::Unknown
        );
        assert_eq!(
            serde_json::from_value::<OlderEvent>(json!({"type": "reset"})).unwrap(),
            OlderEvent::Reset
        );
    }

    #[test]
    fn every_job_happening_has_its_state() {
        for (happened, json) in [
            (
                JobHappened::Started { attempt: 2 },
                json!({"state": "started", "attempt": 2}),
            ),
            (
                JobHappened::Progress { done: 3, total: 9 },
                json!({"state": "progress", "done": 3, "total": 9}),
            ),
            (JobHappened::Succeeded, json!({"state": "succeeded"})),
            (
                JobHappened::Failed { error: "no".into() },
                json!({"state": "failed", "error": "no"}),
            ),
            (JobHappened::Requeued, json!({"state": "requeued"})),
        ] {
            assert_eq!(serde_json::to_value(&happened).unwrap(), json);
            assert_eq!(
                serde_json::from_value::<JobHappened>(json).unwrap(),
                happened
            );
        }
    }

    #[test]
    fn what_a_newer_server_sends_reads_as_unknown_and_unknown_is_never_sent() {
        let event: ServerEvent =
            serde_json::from_value(json!({"type": "shelves_changed", "shelves": [1]})).unwrap();
        assert_eq!(event, ServerEvent::Unknown);
        for kind in [
            "tags_changed",
            "collections_changed",
            "fields_changed",
            "me_changed",
            "sharing_changed",
        ] {
            let known: ServerEvent =
                serde_json::from_value(json!({"type": kind, "device": 1})).unwrap();
            assert_ne!(known, ServerEvent::Unknown);
        }
        let happened: JobHappened =
            serde_json::from_value(json!({"state": "paused", "until": 5})).unwrap();
        assert_eq!(happened, JobHappened::Unknown);
        let place: Place = serde_json::from_value(json!("shelf")).unwrap();
        assert_eq!(place, Place::Unknown);
        let job: ServerEvent = serde_json::from_value(json!({
            "type": "job", "job": 1, "kind": "x", "happened": {"state": "paused"},
        }))
        .unwrap();
        assert!(matches!(
            job,
            ServerEvent::Job {
                happened: JobHappened::Unknown,
                ..
            }
        ));
        assert!(serde_json::to_string(&ServerEvent::Unknown).is_err());
        assert!(serde_json::to_string(&JobHappened::Unknown).is_err());
        assert!(serde_json::to_string(&Place::Unknown).is_err());
    }

    #[test]
    fn pairing_wire_forms() {
        let made = CodeMade {
            id: 1,
            code: "0".repeat(32),
            link: "hoard://pair?to=x&code=y".into(),
            expires_at: 5,
        };
        let value = serde_json::to_value(&made).unwrap();
        assert_eq!(serde_json::from_value::<CodeMade>(value).unwrap(), made);
        assert_eq!(
            serde_json::to_value(CodeKind::Invite).unwrap(),
            json!("invite")
        );
        assert_eq!(
            serde_json::to_value(CodeStatus::Waiting).unwrap(),
            json!("waiting")
        );
        assert!(
            serde_json::from_value::<InviteRequest>(json!({"name": "a", "role": "viewer", "x": 1}))
                .is_err()
        );
        assert!(
            serde_json::from_value::<UseCode>(json!({"code": "a", "device_name": "b", "x": 1}))
                .is_err()
        );
        assert!(serde_json::from_value::<CodeRequest>(json!({"code": "a", "x": 1})).is_err());
    }

    #[test]
    fn pairing_code_dtos_redact_secrets_in_debug() {
        let secret = "0123456789abcdef0123456789abcdef";
        let link = format!("hoard://pair?to=http%3A%2F%2F127.0.0.1%3A4673&code={secret}");

        let made = CodeMade {
            id: 42,
            code: secret.to_owned(),
            link: link.clone(),
            expires_at: 987_654,
        };
        let made_debug = format!("{made:?}");
        assert!(!made_debug.contains(secret), "{made_debug}");
        assert!(!made_debug.contains("hoard://pair"), "{made_debug}");
        assert!(made_debug.contains("42"), "{made_debug}");
        assert!(made_debug.contains("987654"), "{made_debug}");
        assert!(made_debug.contains(".."), "{made_debug}");

        let request = CodeRequest {
            code: secret.to_owned(),
        };
        let request_debug = format!("{request:?}");
        assert!(!request_debug.contains(secret), "{request_debug}");
        assert!(request_debug.contains(".."), "{request_debug}");

        let use_code = UseCode {
            code: secret.to_owned(),
            device_name: "Pixel".to_owned(),
        };
        let use_debug = format!("{use_code:?}");
        assert!(!use_debug.contains(secret), "{use_debug}");
        assert!(use_debug.contains("Pixel"), "{use_debug}");
        assert!(use_debug.contains(".."), "{use_debug}");
    }
}
