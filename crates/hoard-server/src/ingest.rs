//! Ingest: what committing finished uploads does to the library
//! (docs/design/server.md#ingest). The request's side, claiming the uploads and moving
//! their bytes into the blob store, is `api::items`; this is the one write that follows.

use std::fmt;

use hoard_api::{
    CollectionId, CollectionItemsChange, CommitOutcome, Committed, ItemId, ItemTagsChange, Kind,
    TagChoice,
};
use rusqlite::{Connection, Transaction, params};

use crate::api::ApiFailure;
use crate::api::tus::decode_base64;
use crate::blobs::BlobId;
use crate::items::{self, Actor, NewItem, NewVersion, State};
use crate::jobs;
use crate::names::valid_name;
use crate::probe::Probe;
use crate::uploads::{UploadId, rows};
use crate::{collections, tags};

/// Why a commit was refused, or failed.
#[derive(Debug)]
pub enum Error {
    Items(items::Error),
    Tags(tags::Error),
    Collections(collections::Error),
    /// The request is not valid, as the message says.
    Invalid(String),
    Database(rusqlite::Error),
}

impl From<items::Error> for Error {
    fn from(error: items::Error) -> Self {
        Error::Items(error)
    }
}

impl From<tags::Error> for Error {
    fn from(error: tags::Error) -> Self {
        Error::Tags(error)
    }
}

impl From<collections::Error> for Error {
    fn from(error: collections::Error) -> Self {
        Error::Collections(error)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Error::Database(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Items(error) => error.fmt(f),
            Error::Tags(error) => error.fmt(f),
            Error::Collections(error) => error.fmt(f),
            Error::Invalid(why) => f.write_str(why),
            Error::Database(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<Error> for ApiFailure {
    fn from(error: Error) -> Self {
        match error {
            Error::Items(error) => error.into(),
            Error::Tags(error) => error.into(),
            Error::Collections(error) => error.into(),
            Error::Invalid(why) => ApiFailure::new(hoard_api::ErrorCode::InvalidRequest, why),
            Error::Database(error) => error.into(),
        }
    }
}

/// The kind a file is taken for at the commit: the declared media type's top level, else
/// the file name's extension, else `Image`. Nothing reads the guess: the probe sets the
/// kind, or refuses the file.
pub fn kind_of(file_type: Option<&str>, file_name: Option<&str>) -> Kind {
    if let Some(file_type) = file_type {
        let top = file_type.split('/').next().unwrap_or_default();
        if file_type.contains('/') {
            for (name, kind) in [
                ("image", Kind::Image),
                ("video", Kind::Video),
                ("audio", Kind::Audio),
            ] {
                if top.eq_ignore_ascii_case(name) {
                    return kind;
                }
            }
        }
    }
    let extension = file_name
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, extension)| extension.to_ascii_lowercase());
    match extension.as_deref() {
        Some(
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "avif" | "heic" | "heif" | "jxl" | "bmp"
            | "tif" | "tiff",
        ) => Kind::Image,
        Some("mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi") => Kind::Video,
        Some("mp3" | "flac" | "ogg" | "oga" | "opus" | "m4a" | "wav" | "aac") => Kind::Audio,
        _ => Kind::Image,
    }
}

/// What an upload's `Upload-Metadata` says of its file: the `filename` and the
/// `filetype`. A value that is not base64 of UTF-8, or is empty, is none.
pub fn file_of(metadata: &str) -> (Option<String>, Option<String>) {
    let (mut name, mut media_type) = (None, None);
    for pair in metadata.split(',') {
        let Some((key, value)) = pair.split_once(' ') else {
            continue;
        };
        let value = decode_base64(value)
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .filter(|value| !value.is_empty());
        match key {
            "filename" => name = value,
            "filetype" => media_type = value,
            _ => {}
        }
    }
    (name, media_type)
}

/// Whether the commit's tags and collections can be applied, before anything moves: each
/// tag ID exists, a name no tag has needs `may_create_tags`, and each collection exists
/// and is regular.
pub fn check(
    connection: &Connection,
    tags: &[TagChoice],
    collections: &[CollectionId],
    may_create_tags: bool,
) -> Result<(), Error> {
    for choice in tags {
        match choice {
            TagChoice::Id(id) => {
                if !tags::exists(connection, *id)? {
                    return Err(tags::Error::Invalid(format!("no tag {id}")).into());
                }
            }
            TagChoice::Name(name) => {
                let name = valid_name(name).map_err(tags::Error::from)?;
                if tags::resolve(connection, &name)?.is_none() && !may_create_tags {
                    return Err(tags::Error::Forbidden(
                        "making a tag needs the capability to create tags",
                    )
                    .into());
                }
            }
        }
    }
    for id in collections {
        match collections::row(connection, *id)? {
            None => return Err(Error::Invalid(format!("no collection {}", id.0))),
            Some((true, _)) => {
                return Err(Error::Invalid(format!(
                    "collection {} is a smart one; its items come from its query",
                    id.0
                )));
            }
            Some((false, _)) => {}
        }
    }
    Ok(())
}

/// The item already holding some bytes, as far as the actor is concerned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    None,
    /// The item to apply the commit to, in this state, and its page that holds them.
    Item(ItemId, State, i64),
    /// Only an item the actor does not see holds them.
    Hidden,
}

/// The item holding `blob` as a version of one of its pages (an attachment is no match).
/// Of several, a visible one not in the Trash is chosen before a trashed one, and the
/// oldest, the lowest ID, among equals; one the actor does not see only when no other
/// holds it. Of its pages that do, the first.
pub fn matching(connection: &Connection, blob: &BlobId, actor: Actor) -> rusqlite::Result<Match> {
    let found = connection
        .prepare(
            "SELECT items.id, items.inbox, items.sensitive, items.trashed_at, \
                    (?2 OR NOT items.sensitive) AS visible, items.processing, pages.id \
             FROM versions \
             JOIN pages ON pages.id = versions.page_id \
             JOIN items ON items.id = pages.item_id \
             WHERE versions.blob_id = ?1 \
             ORDER BY visible DESC, items.trashed_at IS NOT NULL, items.id, pages.position \
             LIMIT 1",
        )?
        .query_map(params![blob.to_string(), actor.sees_sensitive], |row| {
            let id: Vec<u8> = row.get(0)?;
            let id = ItemId::from_bytes(id.try_into().expect("an item's ID is 16 bytes"));
            let state = State {
                inbox: row.get(1)?,
                sensitive: row.get(2)?,
                trashed_at: row.get(3)?,
                processing: row.get(5)?,
            };
            Ok((id, state, row.get::<_, bool>(4)?, row.get(6)?))
        })?
        .next()
        .transpose()?;
    Ok(match found {
        None => Match::None,
        Some((_, _, false, _)) => Match::Hidden,
        Some((id, state, true, page)) => Match::Item(id, state, page),
    })
}

/// What a commit's one write is given.
#[derive(Debug)]
pub struct Commit<'a> {
    /// The files, one per upload, in the order given.
    pub pages: Vec<NewVersion>,
    /// The uploads they came from, whose rows are deleted.
    pub uploads: &'a [UploadId],
    pub tags: &'a [TagChoice],
    pub collections: &'a [CollectionId],
    /// Whether the caller may make a tag for a name no tag has.
    pub may_create_tags: bool,
    /// The IANA name of the zone the uploading client is in, already checked with
    /// [`check_time_zone`]; the probe reads a photo's zoneless date in it.
    pub time_zone: Option<&'a str>,
    /// The device committing, which the notice that the item is ready names.
    pub device: Option<i64>,
}

/// What a commit did, and what to tell the event streams.
#[derive(Debug)]
pub struct Done {
    pub committed: Committed,
    pub change: Option<Change>,
    /// The commit made a tag, so the tag tree changed.
    pub made_tag: bool,
}

/// An item changed by a commit.
#[derive(Debug)]
pub struct Change {
    pub item: ItemId,
    /// Its state before; none for an item the commit made.
    pub before: Option<State>,
    pub after: State,
}

/// The one write of a commit. With one page, an item that holds its bytes already is
/// found first: a trashed one is restored, then the tags and collections are applied to
/// it; with none, an item is made. In every outcome the uploads' rows are deleted. The
/// caller's transaction makes it all or none.
pub fn commit(tx: &Transaction<'_>, commit: Commit<'_>, actor: Actor) -> Result<Done, Error> {
    let found = match commit.pages.as_slice() {
        [page] => matching(tx, &page.blob.id, actor)?,
        _ => Match::None,
    };
    let done = match found {
        Match::Hidden => Done {
            committed: Committed {
                outcome: CommitOutcome::Hidden,
                item: None,
                pages: Vec::new(),
            },
            change: None,
            made_tag: false,
        },
        Match::Item(item, before, page) => {
            let restored = before.trashed_at.is_some();
            if restored {
                items::restore(tx, item, actor)?;
            }
            let (changed, made_tag) = apply(tx, item, &commit, actor)?;
            let after = items::state(tx, item, actor)?.expect("the item was there a moment ago");
            Done {
                committed: Committed {
                    outcome: if restored {
                        CommitOutcome::Restored
                    } else {
                        CommitOutcome::Existing
                    },
                    item: Some(item),
                    pages: vec![page],
                },
                change: (restored || changed).then_some(Change {
                    item,
                    before: Some(before),
                    after,
                }),
                made_tag,
            }
        }
        Match::None => {
            let item = items::create(
                tx,
                &NewItem {
                    pages: commit.pages.clone(),
                    attachments: Vec::new(),
                },
                actor.user,
            )?;
            let (_, made_tag) = apply(tx, item, &commit, actor)?;
            enqueue_jobs(tx, item, commit.time_zone, commit.device)?;
            let after = items::state(tx, item, actor)?.expect("the item was just made");
            Done {
                committed: Committed {
                    outcome: CommitOutcome::Added,
                    item: Some(item),
                    pages: items::page_ids(tx, item)?,
                },
                change: Some(Change {
                    item,
                    before: None,
                    after,
                }),
                made_tag,
            }
        }
    };
    for id in commit.uploads {
        rows::delete(tx, actor.user, id)?;
    }
    Ok(done)
}

/// Puts the commit's tags and collections on the item; whether anything changed, and
/// whether a tag was made.
fn apply(
    tx: &Transaction<'_>,
    item: ItemId,
    commit: &Commit<'_>,
    actor: Actor,
) -> Result<(bool, bool), Error> {
    let mut changed = false;
    let mut made = false;
    if !commit.tags.is_empty() {
        let change = ItemTagsChange {
            add: commit.tags.to_vec(),
            remove: Vec::new(),
        };
        let (tags_changed, made_tag) =
            tags::change_item_noting(tx, item, &change, actor, commit.may_create_tags)?;
        changed |= tags_changed;
        made |= made_tag;
    }
    for collection in commit.collections {
        let change = CollectionItemsChange {
            add: vec![item],
            ..CollectionItemsChange::default()
        };
        // The item is out of the Trash by now, so triage does not come into it.
        let done =
            collections::change_items(tx, *collection, &change, actor, false).map_err(|error| {
                match error {
                    collections::Error::NotFound => Error::Invalid("no such collection".into()),
                    error => error.into(),
                }
            })?;
        changed |= !done.added.is_empty();
    }
    Ok((changed, made))
}

/// Queues the background jobs of a new item, each a line, in the write that makes the
/// item: the probe, which reads its files and judges them, and whose ending write queues
/// what its findings call for (the thumbnails of every page). The item is ready once
/// those have ended, and its notice names `device`, the one that committed the item.
pub fn enqueue_jobs(
    tx: &Transaction<'_>,
    item: ItemId,
    time_zone: Option<&str>,
    device: Option<i64>,
) -> Result<(), rusqlite::Error> {
    jobs::enqueue(
        tx,
        &Probe {
            item,
            time_zone: time_zone.map(str::to_owned),
            device,
        },
    )?;
    Ok(())
}

/// Whether `name` is a time zone the server knows, as the commit's `time_zone` must be.
pub fn check_time_zone(name: &str) -> Result<(), Error> {
    jiff::tz::TimeZone::get(name).map(drop).map_err(|_| {
        Error::Invalid(format!(
            "`{name}` is not a time zone name this server knows"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::new_database;
    use crate::blobs::{self, BlobId};

    #[test]
    fn the_kind_is_the_declared_type_then_the_extension_then_image() {
        for (file_type, file_name, kind) in [
            (Some("image/png"), None, Kind::Image),
            (Some("IMAGE/x-whatever"), Some("a.mp3"), Kind::Image),
            (Some("video/mp4"), None, Kind::Video),
            (Some("audio/flac"), Some("a.png"), Kind::Audio),
            // A type of another top level does not decide: the extension does.
            (
                Some("application/octet-stream"),
                Some("a.WEBM"),
                Kind::Video,
            ),
            (Some("application/pdf"), Some("a.pdf"), Kind::Image),
            (None, Some("holiday.JPEG"), Kind::Image),
            (None, Some("a.tiff"), Kind::Image),
            (None, Some("a.mkv"), Kind::Video),
            (None, Some("a.opus"), Kind::Audio),
            (None, Some("a.tar.gz"), Kind::Image),
            (None, Some("noextension"), Kind::Image),
            (None, Some(".png"), Kind::Image),
            (None, None, Kind::Image),
        ] {
            assert_eq!(
                kind_of(file_type, file_name),
                kind,
                "{file_type:?} {file_name:?}"
            );
        }
    }

    #[test]
    fn the_file_is_read_from_the_metadata_and_a_bad_value_is_ignored() {
        // "cat.png" and "image/png".
        assert_eq!(
            file_of("filename Y2F0LnBuZw==,filetype aW1hZ2UvcG5n,other aGk="),
            (Some("cat.png".into()), Some("image/png".into()))
        );
        assert_eq!(file_of(""), (None, None));
        assert_eq!(file_of("filename,filetype "), (None, None));
        // 0xff is not UTF-8.
        assert_eq!(file_of("filename /w=="), (None, None));
    }

    const SEES: Actor = Actor {
        user: 1,
        sees_sensitive: true,
    };
    const BLIND: Actor = Actor {
        user: 1,
        sees_sensitive: false,
    };

    fn page(seed: u8) -> NewVersion {
        NewVersion {
            blob: blobs::Stored {
                id: BlobId::of(&[seed]),
                size: 1,
            },
            file_name: Some("a.png".into()),
            media_type: None,
            kind: Kind::Image,
        }
    }

    fn request<'a>(pages: Vec<NewVersion>, tags: &'a [TagChoice], create: bool) -> Commit<'a> {
        Commit {
            pages,
            uploads: &[],
            tags,
            collections: &[],
            may_create_tags: create,
            time_zone: None,
            device: Some(7),
        }
    }

    /// The jobs of `kind` in the queue, as their payloads.
    fn queued(connection: &Connection, kind: &str) -> Vec<serde_json::Value> {
        connection
            .prepare("SELECT payload FROM jobs WHERE kind = ?1 ORDER BY id")
            .unwrap()
            .query_map([kind], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|payload| serde_json::from_str(&payload.unwrap()).unwrap())
            .collect()
    }

    #[test]
    fn a_commit_that_makes_an_item_enqueues_one_probe_job_alone_and_no_other_commit_does() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let mut made = request(vec![page(1)], &[], false);
        made.time_zone = Some("Europe/Berlin");
        let done = commit(&tx, made, SEES).unwrap();
        assert_eq!(done.committed.outcome, CommitOutcome::Added);
        let item = done.committed.item.unwrap();
        tx.commit().unwrap();
        let payloads = queued(&connection, "probe");
        assert_eq!(payloads.len(), 1);
        assert_eq!(payloads[0]["item"], serde_json::to_value(item).unwrap());
        assert_eq!(payloads[0]["time_zone"], "Europe/Berlin");
        // It names the committing device, for the notice that the item is ready.
        assert_eq!(payloads[0]["device"], 7);
        // The thumbnails are queued by the write that ends the probe.
        assert!(queued(&connection, "thumbnails").is_empty());

        // The same bytes again: existing, then restored, then hidden. None enqueues.
        let tx = connection.transaction().unwrap();
        let outcome = |tx: &Transaction<'_>, actor| {
            commit(tx, request(vec![page(1)], &[], false), actor)
                .unwrap()
                .committed
                .outcome
        };
        assert_eq!(outcome(&tx, SEES), CommitOutcome::Existing);
        items::trash(&tx, item, SEES).unwrap();
        assert_eq!(outcome(&tx, SEES), CommitOutcome::Restored);
        items::set_sensitive(&tx, item, true, SEES).unwrap();
        assert_eq!(outcome(&tx, BLIND), CommitOutcome::Hidden);
        tx.commit().unwrap();
        assert_eq!(queued(&connection, "probe").len(), 1);
        assert!(queued(&connection, "thumbnails").is_empty());

        // A commit that rolls back leaves no job.
        let tx = connection.transaction().unwrap();
        commit(&tx, request(vec![page(2)], &[], false), SEES).unwrap();
        drop(tx);
        assert_eq!(queued(&connection, "probe").len(), 1);
        assert!(queued(&connection, "thumbnails").is_empty());
    }

    #[test]
    fn a_time_zone_name_the_server_does_not_know_is_refused() {
        check_time_zone("Europe/Berlin").unwrap();
        check_time_zone("UTC").unwrap();
        assert!(matches!(
            check_time_zone("Mars/Olympus_Mons"),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(check_time_zone(""), Err(Error::Invalid(_))));
    }

    #[test]
    fn a_name_that_would_make_a_tag_is_refused_without_the_capability() {
        let mut connection = new_database();
        let names = [TagChoice::Name("Brand new".into())];
        assert!(matches!(
            check(&connection, &names, &[], false),
            Err(Error::Tags(tags::Error::Forbidden(_)))
        ));
        check(&connection, &names, &[], true).unwrap();

        // The commit refuses it the same way and, rolled back, leaves nothing.
        let tx = connection.transaction().unwrap();
        let refused = commit(&tx, request(vec![page(1)], &names, false), SEES);
        assert!(matches!(
            refused,
            Err(Error::Tags(tags::Error::Forbidden(_)))
        ));
        drop(tx);
        let items: i64 = connection
            .query_row("SELECT count(*) FROM items", [], |row| row.get(0))
            .unwrap();
        assert_eq!(items, 0);
    }

    #[test]
    fn the_check_refuses_an_unknown_tag_and_an_unknown_or_smart_collection() {
        let connection = new_database();
        assert!(matches!(
            check(
                &connection,
                &[TagChoice::Id(hoard_api::TagId(99))],
                &[],
                true
            ),
            Err(Error::Tags(tags::Error::Invalid(_)))
        ));
        assert!(matches!(
            check(&connection, &[], &[CollectionId(99)], true),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn bytes_that_back_a_page_are_matched_by_the_rules_of_choice() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let make = |seed| {
            items::create(
                &tx,
                &NewItem {
                    pages: vec![page(seed)],
                    attachments: vec![],
                },
                1,
            )
            .unwrap()
        };
        let first = make(1);
        let second = make(1);
        let blob = BlobId::of(&[1]);
        assert_eq!(
            matching(&tx, &blob, SEES).unwrap(),
            Match::Item(
                first,
                items::state(&tx, first, SEES).unwrap().unwrap(),
                items::page_ids(&tx, first).unwrap()[0]
            )
        );
        items::trash(&tx, first, SEES).unwrap();
        let Match::Item(chosen, ..) = matching(&tx, &blob, SEES).unwrap() else {
            panic!("a match");
        };
        assert_eq!(chosen, second, "an untrashed one comes first");
        items::set_sensitive(&tx, second, true, SEES).unwrap();
        let Match::Item(chosen, ..) = matching(&tx, &blob, BLIND).unwrap() else {
            panic!("a match");
        };
        assert_eq!(chosen, first, "a visible trashed one before a hidden one");
        items::set_sensitive(&tx, first, true, SEES).unwrap();
        assert_eq!(matching(&tx, &blob, BLIND).unwrap(), Match::Hidden);
        assert_eq!(
            matching(&tx, &BlobId::of(&[9]), BLIND).unwrap(),
            Match::None
        );
    }
}
