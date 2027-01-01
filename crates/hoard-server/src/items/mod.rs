//! Items: what the library keeps, with their pages, versions, attachments, built-in
//! fields and state (docs/design/data-model.md). The queries run inside `Database::read`
//! and `Database::write`, as docs/design/server.md describes, and every one that reads or
//! changes an item applies the sensitive filter (docs/design/auth.md#sensitive-items).

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use hoard_api::{AttachmentRole, ErrorCode, ItemId, Kind, Place};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::accounts::now;
use crate::api::ApiFailure;
use crate::auth::Principal;
use crate::blobs::{self, BlobId};

pub mod grid;
pub mod order;
pub mod ready;
pub mod refuse;
pub mod selection;

/// Why a change to an item was refused, or failed.
#[derive(Debug)]
pub enum Error {
    /// No such item, or one the actor does not see.
    NotFound,
    /// The item is not in the Trash, where it must be to be deleted for good.
    NotTrashed,
    /// No such tag, for a tag's grid.
    NoSuchTag,
    /// No such collection, for a collection's grid.
    NoSuchCollection,
    /// The change is not valid, as the message says.
    Invalid(String),
    /// The operating system gave no random bytes for an ID.
    Random(getrandom::Error),
    Database(rusqlite::Error),
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Error::Database(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotFound => f.write_str("no such item"),
            Error::NotTrashed => f.write_str("the item is not in the Trash"),
            Error::NoSuchTag => f.write_str("no such tag"),
            Error::NoSuchCollection => f.write_str("no such collection"),
            Error::Invalid(why) => f.write_str(why),
            Error::Random(error) => write!(f, "no random bytes for an ID: {error}"),
            Error::Database(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<Error> for ApiFailure {
    fn from(error: Error) -> Self {
        match error {
            Error::NotFound | Error::NoSuchTag | Error::NoSuchCollection => {
                ApiFailure::new(ErrorCode::NotFound, error.to_string())
            }
            Error::NotTrashed => ApiFailure::new(ErrorCode::NotTrashed, error.to_string()),
            Error::Invalid(_) => ApiFailure::new(ErrorCode::InvalidRequest, error.to_string()),
            Error::Random(error) => {
                tracing::error!("the operating system gave no random bytes: {error}");
                ApiFailure::new(ErrorCode::Internal, "the server failed; its log says why")
            }
            Error::Database(error) => error.into(),
        }
    }
}

/// Who is acting, as far as items care.
#[derive(Clone, Copy, Debug)]
pub struct Actor {
    pub user: i64,
    /// Whether sensitive items are shown to this request ([`Principal::sees_sensitive`]).
    pub sees_sensitive: bool,
}

impl From<&Principal> for Actor {
    fn from(principal: &Principal) -> Self {
        Actor {
            user: principal.user.id,
            sees_sensitive: principal.sees_sensitive(),
        }
    }
}

/// An item to add: its pages in order, then its attachments.
#[derive(Clone, Debug)]
pub struct NewItem {
    pub pages: Vec<NewVersion>,
    pub attachments: Vec<NewAttachment>,
}

/// One per page, in page order; it is that page's default and only version.
#[derive(Clone, Debug)]
pub struct NewVersion {
    pub blob: blobs::Stored,
    pub file_name: Option<String>,
    pub media_type: Option<String>,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub struct NewAttachment {
    pub role: AttachmentRole,
    pub blob: blobs::Stored,
    pub file_name: Option<String>,
    pub media_type: Option<String>,
}

/// An item with everything that belongs to it.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    pub content_at: Option<i64>,
    pub inbox: bool,
    pub sensitive: bool,
    /// Whether it is still being processed: it is in no list until it is ready.
    pub processing: bool,
    /// When it went to the Trash; `None` if it is not there.
    pub trashed_at: Option<i64>,
    pub added_at: i64,
    /// `None` once that user is removed.
    pub added_by: Option<i64>,
    pub changed_at: i64,
    pub changed_by: Option<i64>,
    pub pages: Vec<Page>,
    pub attachments: Vec<Attachment>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// Never given to another page.
    pub id: i64,
    pub position: u32,
    /// The default first, then the others by ID, the original last.
    pub versions: Vec<Version>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub id: i64,
    pub blob: BlobId,
    pub size: u64,
    pub is_default: bool,
    pub file_name: Option<String>,
    pub media_type: Option<String>,
    pub kind: Kind,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
    /// The file as it was added, kept beside the conversion that is the default.
    pub original: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub id: i64,
    pub role: AttachmentRole,
    pub blob: BlobId,
    pub size: u64,
    pub file_name: Option<String>,
    pub media_type: Option<String>,
}

pub(crate) fn kind_column(kind: Kind) -> Result<&'static str, Error> {
    match kind {
        Kind::Image => Ok("image"),
        Kind::Animation => Ok("animation"),
        Kind::Video => Ok("video"),
        Kind::Audio => Ok("audio"),
        Kind::Unknown => Err(Error::Invalid("no such kind".into())),
    }
}

fn kind_from_column(kind: &str) -> Kind {
    match kind {
        "image" => Kind::Image,
        "animation" => Kind::Animation,
        "video" => Kind::Video,
        "audio" => Kind::Audio,
        // The column's CHECK allows only the four above.
        _ => Kind::Unknown,
    }
}

fn role_column(role: AttachmentRole) -> Result<&'static str, Error> {
    match role {
        AttachmentRole::Subtitles => Ok("subtitles"),
        AttachmentRole::Cover => Ok("cover"),
        AttachmentRole::Lyrics => Ok("lyrics"),
        AttachmentRole::Notes => Ok("notes"),
        AttachmentRole::Other => Ok("other"),
        AttachmentRole::Unknown => Err(Error::Invalid("no such attachment role".into())),
    }
}

fn role_from_column(role: &str) -> AttachmentRole {
    match role {
        "subtitles" => AttachmentRole::Subtitles,
        "cover" => AttachmentRole::Cover,
        "lyrics" => AttachmentRole::Lyrics,
        "notes" => AttachmentRole::Notes,
        "other" => AttachmentRole::Other,
        // The column's CHECK allows only the five above.
        _ => AttachmentRole::Unknown,
    }
}

/// A value the schema's CHECKs should have kept out of a column, as a read error.
fn corrupt(column: usize, why: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        column,
        rusqlite::types::Type::Text,
        why.to_owned().into(),
    )
}

fn blob_from_column(row: &Row<'_>, column: usize) -> rusqlite::Result<BlobId> {
    let text: String = row.get(column)?;
    text.parse().map_err(|_| corrupt(column, "not a blob ID"))
}

fn unsigned<T: TryFrom<i64>>(row: &Row<'_>, column: usize) -> rusqlite::Result<T> {
    let value: i64 = row.get(column)?;
    T::try_from(value).map_err(|_| corrupt(column, "out of range"))
}

fn optional_unsigned<T: TryFrom<i64>>(row: &Row<'_>, column: usize) -> rusqlite::Result<Option<T>> {
    row.get::<_, Option<i64>>(column)?
        .map(|value| T::try_from(value).map_err(|_| corrupt(column, "out of range")))
        .transpose()
}

/// The millisecond of the last id [`create`] made, in this process.
static LAST_ID_MILLISECOND: AtomicU64 = AtomicU64::new(0);

/// The millisecond a new item's id carries: `now`, or one after the last id's if that is
/// not earlier, so that ids made in this process strictly increase however fast they are
/// made (docs/design/server.md#item-ids). Under a burst an id's time runs ahead of
/// `added_at`.
fn next_id_millisecond(now: i64) -> u64 {
    let now = u64::try_from(now).unwrap_or(0);
    let mut last = LAST_ID_MILLISECOND.load(Ordering::Relaxed);
    loop {
        let next = now.max(last.saturating_add(1));
        match LAST_ID_MILLISECOND.compare_exchange_weak(
            last,
            next,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return next,
            Err(seen) => last = seen,
        }
    }
}

/// Adds an item of `new.pages`, each with its one version, and `new.attachments`, in the
/// Inbox, not sensitive and not trashed, added and changed by `by` now. It is processing
/// until [`make_ready`] makes it ready (docs/design/data-model.md#state).
///
/// Each blob is recorded in `blobs` if it is not there. An item without pages is
/// [`Error::Invalid`], and nothing is written.
pub fn create(tx: &Transaction<'_>, new: &NewItem, by: i64) -> Result<ItemId, Error> {
    if new.pages.is_empty() {
        return Err(Error::Invalid("an item has at least one page".into()));
    }
    // Everything that can be refused is checked before the first write.
    let kinds = new
        .pages
        .iter()
        .map(|page| kind_column(page.kind))
        .collect::<Result<Vec<_>, _>>()?;
    let roles = new
        .attachments
        .iter()
        .map(|attachment| role_column(attachment.role))
        .collect::<Result<Vec<_>, _>>()?;
    for blob in new
        .pages
        .iter()
        .map(|page| &page.blob)
        .chain(new.attachments.iter().map(|attachment| &attachment.blob))
    {
        blob_size(blob)?;
    }

    let at = now();
    let mut random = [0; 10];
    getrandom::fill(&mut random).map_err(Error::Random)?;
    let id = ItemId::new_v7(next_id_millisecond(at), random);

    tx.execute(
        "INSERT INTO items (id, added_at, added_by, changed_at, changed_by, processing) \
         VALUES (?1, ?2, ?3, ?2, ?3, 1)",
        params![id.as_bytes().as_slice(), at, by],
    )?;
    for (position, (page, kind)) in new.pages.iter().zip(kinds).enumerate() {
        tx.execute(
            "INSERT INTO pages (item_id, position) VALUES (?1, ?2)",
            params![id.as_bytes().as_slice(), position as i64],
        )?;
        add_version(tx, tx.last_insert_rowid(), page, kind, at)?;
    }
    for (attachment, role) in new.attachments.iter().zip(roles) {
        record_blob(tx, &attachment.blob)?;
        tx.execute(
            "INSERT INTO attachments (item_id, role, blob_id, file_name, media_type, added_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                id.as_bytes().as_slice(),
                role,
                attachment.blob.id.to_string(),
                attachment.file_name,
                attachment.media_type,
                at
            ],
        )?;
    }
    Ok(id)
}

/// Gives the new page `page` its default version, of `kind`, recording its blob.
fn add_version(
    tx: &Transaction<'_>,
    page: i64,
    version: &NewVersion,
    kind: &str,
    at: i64,
) -> Result<(), Error> {
    record_blob(tx, &version.blob)?;
    tx.execute(
        "INSERT INTO versions \
         (page_id, blob_id, is_default, file_name, media_type, kind, added_at) \
         VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6)",
        params![
            page,
            version.blob.id.to_string(),
            version.file_name,
            version.media_type,
            kind,
            at
        ],
    )?;
    Ok(())
}

/// Adds `new` to the item `id`, which exists, as pending pages after its last, in order,
/// added by the user `by` with `device`; answers their IDs. The item itself is not touched.
pub fn add_pending(
    tx: &Transaction<'_>,
    id: ItemId,
    new: &[NewVersion],
    by: i64,
    device: Option<i64>,
) -> Result<Vec<i64>, Error> {
    let first = page_ids(tx, id)?.len();
    let at = now();
    let mut pages = Vec::with_capacity(new.len());
    for (position, version) in (first..).zip(new) {
        let kind = kind_column(version.kind)?;
        tx.execute(
            "INSERT INTO pages (item_id, position, pending, pending_by, pending_device) \
             VALUES (?1, ?2, 1, ?3, ?4)",
            params![id.as_bytes().as_slice(), position as i64, by, device],
        )?;
        let page = tx.last_insert_rowid();
        add_version(tx, page, version, kind, at)?;
        pages.push(page);
    }
    Ok(pages)
}

/// A blob's size as the column holds it.
fn blob_size(blob: &blobs::Stored) -> Result<i64, Error> {
    i64::try_from(blob.size).map_err(|_| Error::Invalid("a blob is too large".into()))
}

pub(crate) fn record_blob(tx: &Transaction<'_>, blob: &blobs::Stored) -> Result<(), Error> {
    let size = blob_size(blob)?;
    tx.execute(
        "INSERT INTO blobs (id, size) VALUES (?1, ?2) ON CONFLICT (id) DO NOTHING",
        params![blob.id.to_string(), size],
    )?;
    Ok(())
}

/// The item, with its pages in order, the pending ones left out, or `None` if there is no
/// such item or it is sensitive and the actor does not see sensitive items. A trashed item is returned, with
/// `trashed_at` set; whether to show it is the caller's.
pub fn find(connection: &Connection, id: ItemId, actor: Actor) -> rusqlite::Result<Option<Item>> {
    let key = id.as_bytes().as_slice();
    let row = connection
        .query_row(
            "SELECT title, description, artist, source, rating, content_at, inbox, \
                    sensitive, trashed_at, added_at, added_by, changed_at, changed_by, \
                    processing, album \
             FROM items WHERE id = ?1 AND (?2 OR NOT sensitive)",
            params![key, actor.sees_sensitive],
            |row| {
                Ok(Item {
                    id,
                    // Set from the first page once the pages are read.
                    kind: Kind::Image,
                    page_count: 0,
                    title: row.get(0)?,
                    description: row.get(1)?,
                    artist: row.get(2)?,
                    album: row.get(14)?,
                    source: row.get(3)?,
                    rating: optional_unsigned(row, 4)?,
                    content_at: row.get(5)?,
                    inbox: row.get(6)?,
                    sensitive: row.get(7)?,
                    trashed_at: row.get(8)?,
                    added_at: row.get(9)?,
                    added_by: row.get(10)?,
                    changed_at: row.get(11)?,
                    changed_by: row.get(12)?,
                    processing: row.get(13)?,
                    pages: Vec::new(),
                    attachments: Vec::new(),
                })
            },
        )
        .optional()?;
    let Some(mut item) = row else {
        return Ok(None);
    };

    item.pages = pages(
        connection,
        "pages.item_id = ?1 AND pages.pending = 0",
        [key],
    )?;
    item.page_count = u32::try_from(item.pages.len()).unwrap_or(u32::MAX);
    item.kind = item
        .pages
        .first()
        .and_then(|page| page.versions.first())
        .map_or(Kind::Image, |version| version.kind);

    let mut attachments = connection.prepare(
        "SELECT attachments.id, attachments.role, attachments.blob_id, blobs.size, \
                attachments.file_name, attachments.media_type \
         FROM attachments JOIN blobs ON blobs.id = attachments.blob_id \
         WHERE attachments.item_id = ?1 ORDER BY attachments.id",
    )?;
    let mut rows = attachments.query([key])?;
    while let Some(row) = rows.next()? {
        let role: String = row.get(1)?;
        item.attachments.push(Attachment {
            id: row.get(0)?,
            role: role_from_column(&role),
            blob: blob_from_column(row, 2)?,
            size: unsigned(row, 3)?,
            file_name: row.get(4)?,
            media_type: row.get(5)?,
        });
    }
    Ok(Some(item))
}

/// The pages that `condition`, on `?1`, holds for, in order, each with its versions.
fn pages(
    connection: &Connection,
    condition: &str,
    parameters: impl rusqlite::Params,
) -> rusqlite::Result<Vec<Page>> {
    let mut versions = connection.prepare(&format!(
        "SELECT pages.position, versions.id, versions.blob_id, blobs.size, versions.is_default, \
                versions.file_name, versions.media_type, versions.kind, versions.width, \
                versions.height, versions.duration_ms, versions.is_original, pages.id \
         FROM pages \
         JOIN versions ON versions.page_id = pages.id \
         JOIN blobs ON blobs.id = versions.blob_id \
         WHERE {condition} \
         ORDER BY pages.position, versions.is_default DESC, versions.is_original, versions.id",
    ))?;
    let mut pages: Vec<Page> = Vec::new();
    let mut rows = versions.query(parameters)?;
    while let Some(row) = rows.next()? {
        let position: u32 = unsigned(row, 0)?;
        let kind: String = row.get(7)?;
        let version = Version {
            id: row.get(1)?,
            blob: blob_from_column(row, 2)?,
            size: unsigned(row, 3)?,
            is_default: row.get(4)?,
            file_name: row.get(5)?,
            media_type: row.get(6)?,
            kind: kind_from_column(&kind),
            width: optional_unsigned(row, 8)?,
            height: optional_unsigned(row, 9)?,
            duration_ms: optional_unsigned(row, 10)?,
            original: row.get(11)?,
        };
        match pages.last_mut() {
            Some(page) if page.position == position => page.versions.push(version),
            _ => pages.push(Page {
                id: row.get(12)?,
                position,
                versions: vec![version],
            }),
        }
    }
    Ok(pages)
}

/// The page `page` of `item`, pending or not; `None` when the item has no such page.
pub fn find_page(
    connection: &Connection,
    item: ItemId,
    page: i64,
) -> rusqlite::Result<Option<Page>> {
    let key = item.as_bytes().as_slice();
    let condition = "pages.item_id = ?1 AND pages.id = ?2";
    Ok(pages(connection, condition, params![key, page])?.pop())
}

/// The IDs of the item's pages, in order, the pending ones included, which come last; none
/// when there is no such item.
pub fn page_ids(connection: &Connection, id: ItemId) -> rusqlite::Result<Vec<i64>> {
    connection
        .prepare_cached("SELECT id FROM pages WHERE item_id = ?1 ORDER BY position")?
        .query_map([id.as_bytes().as_slice()], |row| row.get(0))?
        .collect()
}

/// Puts the item in the Inbox or takes it out.
pub fn set_inbox(tx: &Transaction<'_>, id: ItemId, inbox: bool, actor: Actor) -> Result<(), Error> {
    change(
        tx,
        id,
        actor,
        |state| state.inbox != inbox,
        "inbox = ?2, ",
        inbox.into(),
        now(),
    )
}

/// Marks the item sensitive or not.
pub fn set_sensitive(
    tx: &Transaction<'_>,
    id: ItemId,
    sensitive: bool,
    actor: Actor,
) -> Result<(), Error> {
    change(
        tx,
        id,
        actor,
        |state| state.sensitive != sensitive,
        "sensitive = ?2, ",
        sensitive.into(),
        now(),
    )
}

/// Moves the item to the Trash, recording when. Its other state stays.
pub fn trash(tx: &Transaction<'_>, id: ItemId, actor: Actor) -> Result<(), Error> {
    trash_at(tx, id, actor, now())
}

/// [`trash`] at the moment `at`: it is both `trashed_at` and `changed_at`.
fn trash_at(tx: &Transaction<'_>, id: ItemId, actor: Actor, at: i64) -> Result<(), Error> {
    change(
        tx,
        id,
        actor,
        |state| state.trashed_at.is_none(),
        "trashed_at = ?2, ",
        at.into(),
        at,
    )
}

/// Takes the item out of the Trash.
pub fn restore(tx: &Transaction<'_>, id: ItemId, actor: Actor) -> Result<(), Error> {
    change(
        tx,
        id,
        actor,
        |state| state.trashed_at.is_some(),
        "trashed_at = ?2, ",
        rusqlite::types::Value::Null,
        now(),
    )
}

/// What decides which places an item is in and who sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub inbox: bool,
    pub sensitive: bool,
    /// When it went to the Trash; `None` if it is not there.
    pub trashed_at: Option<i64>,
    /// Whether it is still being processed; no notice names a processing item.
    pub processing: bool,
}

impl State {
    /// The places an item in this state is in: All when it is not trashed, the Inbox too
    /// when it is in it, the Trash when it is trashed.
    pub fn places(&self) -> Vec<Place> {
        match (self.trashed_at, self.inbox) {
            (Some(_), _) => vec![Place::Trash],
            (None, true) => vec![Place::All, Place::Inbox],
            (None, false) => vec![Place::All],
        }
    }
}

/// The places an item was in before a change or is in after it, each once, in the order
/// All, the Inbox, the Trash.
pub fn places_of(before: &State, after: &State) -> Vec<Place> {
    let (before, after) = (before.places(), after.places());
    [Place::All, Place::Inbox, Place::Trash]
        .into_iter()
        .filter(|place| before.contains(place) || after.contains(place))
        .collect()
}

/// The state of the item with `id`, if there is one the actor sees.
pub fn state(connection: &Connection, id: ItemId, actor: Actor) -> rusqlite::Result<Option<State>> {
    connection
        .prepare_cached(
            "SELECT inbox, sensitive, trashed_at, processing FROM items \
             WHERE id = ?1 AND (?2 OR NOT sensitive)",
        )?
        .query_row(
            params![id.as_bytes().as_slice(), actor.sees_sensitive],
            |row| {
                Ok(State {
                    inbox: row.get(0)?,
                    sensitive: row.get(1)?,
                    trashed_at: row.get(2)?,
                    processing: row.get(3)?,
                })
            },
        )
        .optional()
}

/// Makes the processing item `id` ready, and answers its state when it did; `None` when
/// it was ready already or is gone. Becoming ready is not an edit: `changed_at` and
/// `changed_by` stay.
pub fn make_ready(tx: &Transaction<'_>, id: ItemId) -> rusqlite::Result<Option<State>> {
    tx.query_row(
        "UPDATE items SET processing = 0 WHERE id = ?1 AND processing = 1 \
         RETURNING inbox, sensitive, trashed_at",
        [id.as_bytes().as_slice()],
        |row| {
            Ok(State {
                inbox: row.get(0)?,
                sensitive: row.get(1)?,
                trashed_at: row.get(2)?,
                processing: false,
            })
        },
    )
    .optional()
}

/// What serving one of an item's files needs to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemFile {
    /// Whether the item is in the Trash; whether to show it is the caller's.
    pub trashed: bool,
    /// The media type of the first version that names the blob, else of the first
    /// attachment that does.
    pub media_type: Option<String>,
}

/// The item's file `blob`, or `None` if there is no such item, it is sensitive and the
/// actor does not see sensitive items, or none of its pages' versions and none of its
/// attachments refer to the blob.
pub fn file(
    connection: &Connection,
    id: ItemId,
    blob: &BlobId,
    actor: Actor,
) -> rusqlite::Result<Option<ItemFile>> {
    connection
        .query_row(
            "SELECT items.trashed_at IS NOT NULL, refs.media_type \
             FROM items JOIN ( \
                 SELECT pages.item_id AS item_id, versions.media_type AS media_type, \
                        0 AS source, versions.id AS ordinal \
                 FROM versions JOIN pages ON pages.id = versions.page_id \
                 WHERE versions.blob_id = ?2 \
                 UNION ALL \
                 SELECT item_id, media_type, 1, id FROM attachments WHERE blob_id = ?2 \
             ) AS refs ON refs.item_id = items.id \
             WHERE items.id = ?1 AND (?3 OR NOT items.sensitive) \
             ORDER BY refs.source, refs.ordinal LIMIT 1",
            params![
                id.as_bytes().as_slice(),
                blob.to_string(),
                actor.sees_sensitive
            ],
            |row| {
                Ok(ItemFile {
                    trashed: row.get(0)?,
                    media_type: row.get(1)?,
                })
            },
        )
        .optional()
}

/// Sets one column (`assignment`, taking `value` as `?2`) and `changed_*`, the date being
/// `at`, if `differs` says the item's state is not already as asked. Writes nothing
/// otherwise.
fn change(
    tx: &Transaction<'_>,
    id: ItemId,
    actor: Actor,
    differs: impl FnOnce(&State) -> bool,
    assignment: &str,
    value: rusqlite::types::Value,
    at: i64,
) -> Result<(), Error> {
    let state = state(tx, id, actor)?.ok_or(Error::NotFound)?;
    if differs(&state) {
        tx.execute(
            &format!("UPDATE items SET {assignment}changed_at = ?3, changed_by = ?4 WHERE id = ?1"),
            params![id.as_bytes().as_slice(), value, at, actor.user],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use hoard_api::Role;
    use rusqlite::ErrorCode as SqlCode;

    use super::*;
    use crate::accounts::{new_database, users};

    fn blob(seed: u8) -> blobs::Stored {
        blobs::Stored {
            id: BlobId::of(&[seed]),
            size: 100 + u64::from(seed),
        }
    }

    fn page(seed: u8, kind: Kind) -> NewVersion {
        NewVersion {
            blob: blob(seed),
            file_name: Some(format!("{seed}.bin")),
            media_type: Some("application/x-test".into()),
            kind,
        }
    }

    fn one_page() -> NewItem {
        NewItem {
            pages: vec![page(1, Kind::Image)],
            attachments: vec![],
        }
    }

    const OWNER: Actor = Actor {
        user: 1,
        sees_sensitive: false,
    };
    const SEEING: Actor = Actor {
        user: 1,
        sees_sensitive: true,
    };

    fn made(connection: &mut Connection, new: &NewItem) -> ItemId {
        let tx = connection.transaction().unwrap();
        let id = create(&tx, new, 1).unwrap();
        tx.commit().unwrap();
        id
    }

    fn sql_code(error: rusqlite::Error) -> SqlCode {
        match error {
            rusqlite::Error::SqliteFailure(error, _) => error.code,
            other => panic!("{other:?}"),
        }
    }

    fn changed_at(connection: &Connection, id: ItemId) -> (i64, Option<i64>) {
        let item = find(connection, id, SEEING).unwrap().unwrap();
        (item.changed_at, item.changed_by)
    }

    /// Sets `changed_at` far in the past, so that a write shows.
    fn age(connection: &Connection, id: ItemId) {
        connection
            .execute(
                "UPDATE items SET changed_at = 5, changed_by = NULL WHERE id = ?1",
                [id.as_bytes().as_slice()],
            )
            .unwrap();
    }

    #[test]
    fn creating_makes_an_inbox_item_that_is_not_sensitive_or_trashed() {
        let mut connection = new_database();
        let new = NewItem {
            pages: vec![page(1, Kind::Video), page(2, Kind::Image)],
            attachments: vec![NewAttachment {
                role: AttachmentRole::Subtitles,
                blob: blob(3),
                file_name: Some("en.srt".into()),
                media_type: None,
            }],
        };
        let before = now();
        let id = made(&mut connection, &new);
        let item = find(&connection, id, OWNER).unwrap().unwrap();
        assert!(item.inbox && !item.sensitive && item.trashed_at.is_none());
        assert_eq!((item.added_by, item.changed_by), (Some(1), Some(1)));
        assert!(item.added_at >= before && item.added_at <= now());
        assert_eq!(item.added_at, item.changed_at);
        let blobs: i64 = connection
            .query_row("SELECT count(*) FROM blobs", [], |row| row.get(0))
            .unwrap();
        assert_eq!(blobs, 3);
    }

    #[test]
    fn finding_returns_pages_versions_attachments_kind_and_count() {
        let mut connection = new_database();
        let id = made(
            &mut connection,
            &NewItem {
                pages: vec![page(1, Kind::Video), page(2, Kind::Image)],
                attachments: vec![NewAttachment {
                    role: AttachmentRole::Cover,
                    blob: blob(3),
                    file_name: None,
                    media_type: Some("image/png".into()),
                }],
            },
        );
        // A second version on page 0, added after the default.
        connection
            .execute(
                "INSERT INTO versions (page_id, blob_id, is_default, kind, added_at) \
                 SELECT id, ?1, 0, 'audio', 0 FROM pages WHERE position = 0",
                [blob(1).id.to_string()],
            )
            .unwrap();
        let item = find(&connection, id, OWNER).unwrap().unwrap();
        assert_eq!(item.id, id);
        assert_eq!((item.kind, item.page_count), (Kind::Video, 2));
        assert_eq!(item.pages.len(), 2);
        assert_eq!(item.pages[0].position, 0);
        assert_eq!(item.pages[1].position, 1);
        let first = &item.pages[0].versions;
        assert_eq!(first.len(), 2);
        assert!(first[0].is_default && !first[1].is_default);
        assert_eq!(first[0].kind, Kind::Video);
        assert_eq!(first[0].blob, blob(1).id);
        assert_eq!(first[0].size, 101);
        assert_eq!(first[0].file_name.as_deref(), Some("1.bin"));
        assert_eq!(item.pages[1].versions[0].kind, Kind::Image);
        assert_eq!(item.attachments.len(), 1);
        assert_eq!(item.attachments[0].role, AttachmentRole::Cover);
        assert_eq!(item.attachments[0].size, 103);
        assert_eq!(item.attachments[0].media_type.as_deref(), Some("image/png"));
        assert_eq!(
            (
                item.title,
                item.description,
                item.artist,
                item.album,
                item.source
            ),
            (None, None, None, None, None)
        );
        assert_eq!((item.rating, item.content_at), (None, None));
        assert!(
            find(&connection, ItemId::new_v7(1, [0; 10]), OWNER)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_blob_used_twice_is_recorded_once() {
        let mut connection = new_database();
        made(&mut connection, &one_page());
        made(&mut connection, &one_page());
        let blobs: i64 = connection
            .query_row("SELECT count(*) FROM blobs", [], |row| row.get(0))
            .unwrap();
        assert_eq!(blobs, 1);
    }

    #[test]
    fn an_id_is_a_version_7_uuid_of_the_creation_millisecond() {
        let low = ItemId::new_v7(1_700_000_000_000, [0xff; 10]);
        let high = ItemId::new_v7(1_700_000_000_001, [0; 10]);
        assert_eq!(low.0.get_version_num(), 7);
        assert_eq!(low.0.get_timestamp().unwrap().to_unix().0, 1_700_000_000);
        assert!(low < high && low.as_bytes() < high.as_bytes());

        let mut connection = new_database();
        let first = made(&mut connection, &one_page());
        let second = made(&mut connection, &one_page());
        assert_eq!(first.0.get_version_num(), 7);
        assert!(first < second && first.as_bytes() < second.as_bytes());
        let stored: Vec<u8> = connection
            .query_row("SELECT id FROM items ORDER BY id LIMIT 1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(stored, first.as_bytes());
    }

    #[test]
    fn ids_made_in_a_row_strictly_increase() {
        let mut connection = new_database();
        let ids: Vec<ItemId> = (0..100)
            .map(|_| made(&mut connection, &one_page()))
            .collect();
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(
            ids.windows(2)
                .all(|pair| pair[0].as_bytes() < pair[1].as_bytes())
        );
    }

    #[test]
    fn a_sensitive_item_is_hidden_from_an_actor_who_does_not_see_them() {
        let mut connection = new_database();
        let id = made(&mut connection, &one_page());
        let tx = connection.transaction().unwrap();
        set_sensitive(&tx, id, true, OWNER).unwrap();
        tx.commit().unwrap();

        assert!(find(&connection, id, OWNER).unwrap().is_none());
        assert!(find(&connection, id, SEEING).unwrap().unwrap().sensitive);
        let tx = connection.transaction().unwrap();
        assert!(matches!(
            set_inbox(&tx, id, false, OWNER),
            Err(Error::NotFound)
        ));
        assert!(matches!(
            set_sensitive(&tx, id, false, OWNER),
            Err(Error::NotFound)
        ));
        assert!(matches!(trash(&tx, id, OWNER), Err(Error::NotFound)));
        assert!(matches!(restore(&tx, id, OWNER), Err(Error::NotFound)));
        trash(&tx, id, SEEING).unwrap();
        set_inbox(&tx, id, false, SEEING).unwrap();
        tx.commit().unwrap();
        let item = find(&connection, id, SEEING).unwrap().unwrap();
        assert!(item.trashed_at.is_some() && !item.inbox);
    }

    #[test]
    fn an_operation_on_no_item_is_not_found() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let id = ItemId::new_v7(1, [0; 10]);
        assert!(matches!(trash(&tx, id, OWNER), Err(Error::NotFound)));
    }

    #[test]
    fn state_operations_change_the_state_and_who_and_when() {
        let mut connection = new_database();
        let id = made(&mut connection, &one_page());
        let user = {
            let tx = connection.transaction().unwrap();
            let user = users::create(&tx, "Sam", Role::Editor).unwrap();
            tx.commit().unwrap();
            user.id
        };
        let sam = Actor {
            user,
            sees_sensitive: false,
        };

        age(&connection, id);
        let tx = connection.transaction().unwrap();
        set_inbox(&tx, id, false, sam).unwrap();
        tx.commit().unwrap();
        let item = find(&connection, id, sam).unwrap().unwrap();
        assert!(!item.inbox);
        assert!(item.changed_at > 5);
        assert_eq!(item.changed_by, Some(user));

        age(&connection, id);
        let tx = connection.transaction().unwrap();
        set_sensitive(&tx, id, true, sam).unwrap();
        tx.commit().unwrap();
        assert!(find(&connection, id, SEEING).unwrap().unwrap().sensitive);
        assert!(changed_at(&connection, id).0 > 5);

        age(&connection, id);
        let tx = connection.transaction().unwrap();
        trash(&tx, id, SEEING).unwrap();
        tx.commit().unwrap();
        let item = find(&connection, id, SEEING).unwrap().unwrap();
        assert!(item.trashed_at.is_some());
        // The Trash leaves the other state alone.
        assert!(!item.inbox && item.sensitive);
        assert!(item.changed_at > 5);

        age(&connection, id);
        let tx = connection.transaction().unwrap();
        restore(&tx, id, SEEING).unwrap();
        tx.commit().unwrap();
        let item = find(&connection, id, SEEING).unwrap().unwrap();
        assert_eq!(item.trashed_at, None);
        assert!(item.changed_at > 5);
    }

    #[test]
    fn a_new_item_is_processing_until_made_ready_once() {
        let mut connection = new_database();
        let id = made(&mut connection, &one_page());
        assert!(find(&connection, id, OWNER).unwrap().unwrap().processing);
        age(&connection, id);
        let tx = connection.transaction().unwrap();
        tx.execute(
            "UPDATE items SET inbox = 0, sensitive = 1 WHERE id = ?1",
            [id.as_bytes().as_slice()],
        )
        .unwrap();
        assert_eq!(
            make_ready(&tx, id).unwrap(),
            Some(State {
                inbox: false,
                sensitive: true,
                trashed_at: None,
                processing: false,
            })
        );
        // Ready already, then gone: nothing changes.
        assert_eq!(make_ready(&tx, id).unwrap(), None);
        assert_eq!(make_ready(&tx, ItemId::new_v7(1, [0; 10])).unwrap(), None);
        tx.commit().unwrap();
        let item = find(&connection, id, SEEING).unwrap().unwrap();
        assert!(!item.processing);
        // Becoming ready is not an edit.
        assert_eq!((item.changed_at, item.changed_by), (5, None));
    }

    #[test]
    fn an_items_state_says_which_places_it_is_in() {
        let state = |inbox, trashed_at| State {
            inbox,
            sensitive: false,
            trashed_at,
            processing: false,
        };
        assert_eq!(state(false, None).places(), vec![Place::All]);
        assert_eq!(state(true, None).places(), vec![Place::All, Place::Inbox]);
        assert_eq!(state(true, Some(5)).places(), vec![Place::Trash]);
        assert_eq!(state(false, Some(5)).places(), vec![Place::Trash]);
    }

    #[test]
    fn an_items_state_is_read_through_the_sensitive_filter() {
        let mut connection = new_database();
        let id = made(&mut connection, &one_page());
        assert_eq!(
            state(&connection, id, OWNER).unwrap(),
            Some(State {
                inbox: true,
                sensitive: false,
                trashed_at: None,
                processing: true,
            })
        );
        let tx = connection.transaction().unwrap();
        set_sensitive(&tx, id, true, OWNER).unwrap();
        trash(&tx, id, SEEING).unwrap();
        tx.commit().unwrap();
        assert_eq!(state(&connection, id, OWNER).unwrap(), None);
        let seen = state(&connection, id, SEEING).unwrap().unwrap();
        assert!(seen.sensitive && seen.trashed_at.is_some());
        let none = ItemId::new_v7(1, [0; 10]);
        assert_eq!(state(&connection, none, SEEING).unwrap(), None);
    }

    #[test]
    fn an_operation_that_changes_nothing_writes_nothing() {
        let mut connection = new_database();
        let id = made(&mut connection, &one_page());
        // In the Inbox, not sensitive, not trashed: each of these asks for what is so.
        age(&connection, id);
        let tx = connection.transaction().unwrap();
        set_inbox(&tx, id, true, OWNER).unwrap();
        set_sensitive(&tx, id, false, OWNER).unwrap();
        restore(&tx, id, OWNER).unwrap();
        tx.commit().unwrap();
        assert_eq!(changed_at(&connection, id), (5, None));

        let tx = connection.transaction().unwrap();
        trash(&tx, id, OWNER).unwrap();
        tx.commit().unwrap();
        let trashed = find(&connection, id, OWNER).unwrap().unwrap().trashed_at;
        age(&connection, id);
        let tx = connection.transaction().unwrap();
        trash(&tx, id, OWNER).unwrap();
        tx.commit().unwrap();
        assert_eq!(changed_at(&connection, id), (5, None));
        assert_eq!(
            find(&connection, id, OWNER).unwrap().unwrap().trashed_at,
            trashed
        );
    }

    #[test]
    fn an_item_without_pages_is_invalid_and_writes_nothing() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let new = NewItem {
            pages: vec![],
            attachments: vec![NewAttachment {
                role: AttachmentRole::Notes,
                blob: blob(9),
                file_name: None,
                media_type: None,
            }],
        };
        assert!(matches!(create(&tx, &new, 1), Err(Error::Invalid(_))));
        tx.commit().unwrap();
        for table in ["items", "pages", "versions", "attachments", "blobs"] {
            let count: i64 = connection
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(count, 0, "{table}");
        }
    }

    fn counts(connection: &Connection) -> Vec<i64> {
        ["items", "pages", "versions", "attachments", "blobs"]
            .iter()
            .map(|table| {
                connection
                    .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                        row.get(0)
                    })
                    .unwrap()
            })
            .collect()
    }

    #[test]
    fn an_unknown_kind_or_role_is_invalid_and_writes_nothing() {
        let mut connection = new_database();
        let unknown_kind = NewItem {
            pages: vec![page(1, Kind::Image), page(2, Kind::Unknown)],
            attachments: vec![],
        };
        let unknown_role = NewItem {
            pages: vec![page(1, Kind::Image)],
            attachments: vec![NewAttachment {
                role: AttachmentRole::Unknown,
                blob: blob(9),
                file_name: None,
                media_type: None,
            }],
        };
        for new in [unknown_kind, unknown_role] {
            let tx = connection.transaction().unwrap();
            assert!(matches!(create(&tx, &new, 1), Err(Error::Invalid(_))));
            tx.commit().unwrap();
            assert_eq!(counts(&connection), [0; 5]);
        }
    }

    #[test]
    fn trashing_sets_both_dates_to_the_one_moment() {
        let mut connection = new_database();
        let id = made(&mut connection, &one_page());
        let tx = connection.transaction().unwrap();
        trash_at(&tx, id, SEEING, 12_345).unwrap();
        tx.commit().unwrap();
        let item = find(&connection, id, SEEING).unwrap().unwrap();
        assert_eq!((item.trashed_at, item.changed_at), (Some(12_345), 12_345));
    }

    #[test]
    fn a_blob_too_large_for_the_column_is_invalid_and_writes_nothing() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let mut huge = blob(2);
        huge.size = u64::MAX;
        let new = NewItem {
            pages: vec![page(1, Kind::Image)],
            attachments: vec![NewAttachment {
                role: AttachmentRole::Notes,
                blob: huge,
                file_name: None,
                media_type: None,
            }],
        };
        assert!(matches!(create(&tx, &new, 1), Err(Error::Invalid(_))));
        tx.commit().unwrap();
        for table in ["items", "pages", "versions", "attachments", "blobs"] {
            let count: i64 = connection
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(count, 0, "{table}");
        }
    }

    fn insert_item(
        connection: &Connection,
        id: &[u8],
        rating: Option<i64>,
    ) -> rusqlite::Result<usize> {
        connection.execute(
            "INSERT INTO items (id, rating, added_at, changed_at) VALUES (?1, ?2, 0, 0)",
            params![id, rating],
        )
    }

    #[test]
    fn the_schema_refuses_what_the_design_forbids() {
        let mut connection = new_database();
        let id = made(&mut connection, &one_page());
        let key = id.as_bytes().as_slice();

        // A second default version on a page.
        let page_id: i64 = connection
            .query_row("SELECT id FROM pages", [], |row| row.get(0))
            .unwrap();
        let second_default = connection.execute(
            "INSERT INTO versions (page_id, blob_id, is_default, kind, added_at) \
             VALUES (?1, ?2, 1, 'image', 0)",
            params![page_id, blob(1).id.to_string()],
        );
        assert_eq!(
            sql_code(second_default.unwrap_err()),
            SqlCode::ConstraintViolation
        );

        // A rating outside 1 to 5.
        for bad in [0, 6] {
            let error = insert_item(&connection, &[7; 16], Some(bad)).unwrap_err();
            assert_eq!(sql_code(error), SqlCode::ConstraintViolation, "{bad}");
        }
        insert_item(&connection, &[7; 16], Some(5)).unwrap();

        // A blob ID not of the form `b3:` and 64 lowercase hex digits.
        let good = "b3:".to_owned() + &"a".repeat(64);
        connection
            .execute("INSERT INTO blobs (id, size) VALUES (?1, 0)", [&good])
            .unwrap();
        for bad in [
            "b3:".to_owned() + &"a".repeat(63),
            "b3:".to_owned() + &"a".repeat(65),
            "b2:".to_owned() + &"a".repeat(64),
            "b3:".to_owned() + &"A".repeat(64),
            "b3:".to_owned() + &"g".repeat(64),
            "b3:".to_owned() + &"a".repeat(63) + "\n",
            // length() and GLOB stop at a NUL; the bytes stored do not.
            "b3:".to_owned() + &"a".repeat(64) + "\0junk",
        ] {
            let error = connection
                .execute("INSERT INTO blobs (id, size) VALUES (?1, 0)", [&bad])
                .unwrap_err();
            assert_eq!(sql_code(error), SqlCode::ConstraintViolation, "{bad:?}");
        }

        // An item ID not 16 bytes.
        for bad in [&[1u8; 15][..], &[1u8; 17][..]] {
            let error = insert_item(&connection, bad, None).unwrap_err();
            assert_eq!(sql_code(error), SqlCode::ConstraintViolation);
        }

        // Two pages at one position.
        let error = connection
            .execute(
                "INSERT INTO pages (item_id, position) VALUES (?1, 0)",
                [key],
            )
            .unwrap_err();
        assert_eq!(sql_code(error), SqlCode::ConstraintViolation);

        // A role outside the five.
        let error = connection
            .execute(
                "INSERT INTO attachments (item_id, role, blob_id, added_at) VALUES (?1, 'poster', ?2, 0)",
                params![key, good],
            )
            .unwrap_err();
        assert_eq!(sql_code(error), SqlCode::ConstraintViolation);
    }

    #[test]
    fn removing_a_user_clears_who_added_and_changed_but_keeps_the_items() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let user = users::create(&tx, "Sam", Role::Editor).unwrap().id;
        let id = create(&tx, &one_page(), user).unwrap();
        set_inbox(
            &tx,
            id,
            false,
            Actor {
                user,
                sees_sensitive: false,
            },
        )
        .unwrap();
        users::remove(&tx, user).unwrap();
        tx.commit().unwrap();
        let item = find(&connection, id, OWNER).unwrap().unwrap();
        assert_eq!((item.added_by, item.changed_by), (None, None));
    }

    #[test]
    fn deleting_an_item_deletes_its_parts_and_a_referenced_blob_cannot_be_deleted() {
        let mut connection = new_database();
        let id = made(
            &mut connection,
            &NewItem {
                pages: vec![page(1, Kind::Image)],
                attachments: vec![NewAttachment {
                    role: AttachmentRole::Notes,
                    blob: blob(2),
                    file_name: None,
                    media_type: None,
                }],
            },
        );
        let error = connection
            .execute("DELETE FROM blobs WHERE id = ?1", [blob(1).id.to_string()])
            .unwrap_err();
        assert_eq!(sql_code(error), SqlCode::ConstraintViolation);
        let error = connection
            .execute("DELETE FROM blobs WHERE id = ?1", [blob(2).id.to_string()])
            .unwrap_err();
        assert_eq!(sql_code(error), SqlCode::ConstraintViolation);

        connection
            .execute(
                "DELETE FROM items WHERE id = ?1",
                [id.as_bytes().as_slice()],
            )
            .unwrap();
        for table in ["pages", "versions", "attachments"] {
            let count: i64 = connection
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(count, 0, "{table}");
        }
        assert_eq!(connection.execute("DELETE FROM blobs", []).unwrap(), 2);
    }

    #[test]
    fn an_actor_sees_sensitive_items_as_its_principal_does() {
        use hoard_api::{Device, User};
        let principal = Principal {
            user: User {
                id: 4,
                name: "Sam".into(),
                role: Role::Viewer,
                sensitive_granted: true,
                owner: false,
                created_at: 0,
            },
            device: Device {
                id: 5,
                user_id: 4,
                name: "Phone".into(),
                local: false,
                shows_sensitive: true,
                created_at: 0,
                last_seen_at: None,
            },
        };
        let actor = Actor::from(&principal);
        assert_eq!((actor.user, actor.sees_sensitive), (4, true));
    }

    #[test]
    fn an_items_file_is_a_blob_of_its_versions_or_attachments() {
        let mut db = new_database();
        let id = made(
            &mut db,
            &NewItem {
                pages: vec![page(1, Kind::Image)],
                attachments: vec![
                    NewAttachment {
                        role: AttachmentRole::Notes,
                        blob: blob(2),
                        file_name: None,
                        media_type: Some("text/plain".into()),
                    },
                    // The same blob as the page, with another media type: the version's wins.
                    NewAttachment {
                        role: AttachmentRole::Cover,
                        blob: blob(1),
                        file_name: None,
                        media_type: Some("image/other".into()),
                    },
                ],
            },
        );
        let other = made(
            &mut db,
            &NewItem {
                pages: vec![page(3, Kind::Image)],
                attachments: vec![],
            },
        );
        let named = |item, seed: u8, actor| file(&db, item, &BlobId::of(&[seed]), actor).unwrap();
        let file_of = |media_type: &str| {
            Some(ItemFile {
                trashed: false,
                media_type: Some(media_type.into()),
            })
        };
        assert_eq!(named(id, 1, OWNER), file_of("application/x-test"));
        assert_eq!(named(id, 2, OWNER), file_of("text/plain"));
        // Another item's blob, and one nothing refers to.
        assert_eq!(named(id, 3, OWNER), None);
        assert_eq!(named(id, 9, OWNER), None);
        assert_eq!(named(other, 1, OWNER), None);
        let missing = ItemId::from_bytes([7; 16]);
        assert_eq!(named(missing, 1, OWNER), None);
    }

    #[test]
    fn an_items_file_follows_the_sensitive_filter_and_says_when_trashed() {
        let mut db = new_database();
        let id = made(&mut db, &one_page());
        db.execute("UPDATE items SET sensitive = 1", []).unwrap();
        let blob = BlobId::of(&[1]);
        assert_eq!(file(&db, id, &blob, OWNER).unwrap(), None);
        assert!(file(&db, id, &blob, SEEING).unwrap().is_some());
        db.execute("UPDATE items SET trashed_at = 5", []).unwrap();
        assert!(file(&db, id, &blob, SEEING).unwrap().unwrap().trashed);
    }
}
