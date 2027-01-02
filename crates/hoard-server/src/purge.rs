//! Deleting items in the Trash for good: all of it or a selection of it, by the `purge` job
//! (docs/design/server.md, "Jobs"), or one item, by the request that asks ("Trash").
//!
//! `POST /api/trash/empty` enqueues a [`Purge`] with the request's time as its cutoff, and
//! `POST /api/trash/delete` a named one, whose items are in `purge_items`. The job
//! deletes the items (every one of the Trash, or the ones it names) trashed at or before
//! the cutoff, in batches of at most [`BATCH`], each one database write that also deletes
//! the `blobs` rows nothing refers to any more; then it removes those blobs' files and
//! thumbnails. `DELETE /api/items/{id}` deletes [`one`] item as a batch of its own. Both go
//! through [`delete_for_good`], which holds the blob store's [`Removal`] from before the
//! write until the files are gone, so that a commit adopting the same bytes, which pins the
//! store until its own write has committed, never has its blob removed under it.

use std::collections::BTreeSet;

use hoard_api::{ItemId, Place};
use rusqlite::{Connection, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::blobs::{BlobId, BlobStore, Removal};
use crate::db::{self, Database};
use crate::events::{Events, ItemsChange};
use crate::items::{self, Actor};
use crate::jobs::{Context, Failure, Job, JobId};
use crate::thumbnails::Thumbnails;

/// The most items one batch deletes.
pub const BATCH: usize = 500;

/// The oldest ready items in the Trash trashed by a cutoff (`?1`), at most `?2`: read
/// from the Trash's index.
const OLDEST: &str = "SELECT id, sensitive FROM items \
     WHERE trashed_at IS NOT NULL AND processing = 0 AND trashed_at <= ?1 \
     ORDER BY trashed_at, id LIMIT ?2";
/// The processing items in the Trash trashed by a cutoff (`?1`), at most `?2`. The
/// Trash's index holds ready items only; processing ones are few, read from their own
/// index once the ready ones run short.
const PROCESSING: &str = "SELECT id, sensitive FROM items \
     WHERE processing = 1 AND trashed_at IS NOT NULL AND trashed_at <= ?1 \
     ORDER BY trashed_at, id LIMIT ?2";
/// How many ready items in the Trash that are not sensitive were trashed by a cutoff
/// (`?1`).
const COUNT: &str = "SELECT count(*) FROM items \
     WHERE trashed_at IS NOT NULL AND processing = 0 AND trashed_at <= ?1 AND NOT sensitive";

/// The named items of a job (`?1`) still in the Trash and trashed by a cutoff (`?2`),
/// processing or not as `?3` says, at most `?4`, in the order of their IDs. `CROSS JOIN`
/// keeps the job's rows as the ones walked: the Trash may hold far more than it names.
const NAMED: &str = "SELECT items.id, items.sensitive FROM purge_items \
     CROSS JOIN items ON items.id = purge_items.item_id \
     WHERE purge_items.job_id = ?1 AND items.trashed_at <= ?2 AND items.processing = ?3 \
     ORDER BY purge_items.item_id LIMIT ?4";
/// How many of a job's (`?1`) named items that [`COUNT`] would count are trashed by a
/// cutoff (`?2`).
const NAMED_COUNT: &str = "SELECT count(*) FROM purge_items \
     CROSS JOIN items ON items.id = purge_items.item_id \
     WHERE purge_items.job_id = ?1 AND items.trashed_at <= ?2 AND items.processing = 0 \
     AND NOT items.sensitive";

/// The job: delete every item trashed at or before `until`, or, when `named`, those of
/// them its rows in `purge_items` name.
#[derive(Debug, Serialize, Deserialize)]
pub struct Purge {
    /// Milliseconds since the Unix epoch: the time of the request to empty the Trash.
    pub until: i64,
    /// The device that asked, which the notices name.
    pub device: Option<i64>,
    /// Whether it deletes only the items named for it. A job enqueued before there was
    /// such a thing has no such field and empties the Trash.
    #[serde(default)]
    pub named: bool,
}

/// What one batch deleted.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Batch {
    /// The ready items, oldest in the Trash first, each with whether it was sensitive.
    pub items: Vec<(ItemId, bool)>,
    /// The processing items, each with whether it was sensitive.
    pub processing: Vec<(ItemId, bool)>,
    /// The blobs whose rows went with them, which nothing refers to any more: their files
    /// and thumbnails are to be removed.
    pub removed: Vec<BlobId>,
}

/// Deletes the oldest `limit` items in the Trash trashed at or before `until` (by when
/// they were trashed, then by ID), or, for a `named` job, the first `limit` of the items
/// named for it (by ID) that are such, the ready ones before the processing ones, with
/// everything that belongs to them, and the rows of the blobs they referred to that no
/// version or attachment refers to any more.
pub fn batch(
    tx: &Transaction,
    named: Option<JobId>,
    until: i64,
    limit: usize,
) -> Result<Batch, db::Error> {
    let items = oldest(tx, named, until, false, limit)?;
    let processing = match limit - items.len() {
        0 => Vec::new(),
        room => oldest(tx, named, until, true, room)?,
    };

    let all: Vec<ItemId> = items
        .iter()
        .chain(&processing)
        .map(|(item, _)| *item)
        .collect();
    let removed = delete_items(tx, &all)?;
    Ok(Batch {
        items,
        processing,
        removed,
    })
}

/// The next `limit` items a batch may take, ready or processing.
fn oldest(
    tx: &Transaction,
    named: Option<JobId>,
    until: i64,
    processing: bool,
    limit: usize,
) -> Result<Vec<(ItemId, bool)>, db::Error> {
    fn item(row: &rusqlite::Row) -> rusqlite::Result<(ItemId, bool)> {
        Ok((ItemId::from_bytes(row.get(0)?), row.get(1)?))
    }
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let items = match named {
        Some(job) => tx
            .prepare(NAMED)?
            .query_map(params![job, until, processing, limit], item)?
            .collect::<Result<_, _>>()?,
        None => tx
            .prepare(if processing { PROCESSING } else { OLDEST })?
            .query_map(params![until, limit], item)?
            .collect::<Result<_, _>>()?,
    };
    Ok(items)
}

/// Deletes `item`, which must be in the Trash, as a batch of one: [`items::Error::NotFound`]
/// if there is no such item or the actor does not see it, [`items::Error::NotTrashed`] if
/// it is not in the Trash.
pub fn one(tx: &Transaction, item: ItemId, actor: Actor) -> Result<Batch, items::Error> {
    let state = items::state(tx, item, actor)?.ok_or(items::Error::NotFound)?;
    if state.trashed_at.is_none() {
        return Err(items::Error::NotTrashed);
    }
    let mut done = Batch {
        removed: delete_items(tx, &[item])?,
        ..Batch::default()
    };
    let named = if state.processing {
        &mut done.processing
    } else {
        &mut done.items
    };
    named.push((item, state.sensitive));
    Ok(done)
}

/// Deletes `items` with everything that belongs to them (the cascade does), then the
/// rows of the blobs they referred to that no version, attachment or upload refers to any
/// more; answers those blobs, each once, whose files and thumbnails are to be removed.
pub(crate) fn delete_items(tx: &Transaction, items: &[ItemId]) -> Result<Vec<BlobId>, db::Error> {
    // The blobs they refer to, each once.
    let mut referred = BTreeSet::new();
    {
        let mut blobs_of = tx.prepare(
            "SELECT versions.blob_id FROM versions JOIN pages ON pages.id = versions.page_id \
             WHERE pages.item_id = ?1 \
             UNION SELECT blob_id FROM attachments WHERE item_id = ?1",
        )?;
        let mut delete = tx.prepare("DELETE FROM items WHERE id = ?1")?;
        for item in items {
            let key = item.as_bytes().as_slice();
            for blob in blobs_of.query_map([key], |row| row.get::<_, String>(0))? {
                referred.insert(blob?);
            }
            delete.execute([key])?;
        }
    }
    delete_unnamed(tx, referred)
}

/// Deletes the rows of those of `blobs` that no version, attachment or upload refers to;
/// answers them, whose files and thumbnails are to be removed.
pub(crate) fn delete_unnamed(
    tx: &Transaction,
    blobs: BTreeSet<String>,
) -> Result<Vec<BlobId>, db::Error> {
    let mut removed = Vec::new();
    let mut unreferenced = tx.prepare(
        "DELETE FROM blobs WHERE id = ?1 \
         AND NOT EXISTS (SELECT 1 FROM versions WHERE blob_id = ?1) \
         AND NOT EXISTS (SELECT 1 FROM attachments WHERE blob_id = ?1) \
         AND NOT EXISTS (SELECT 1 FROM uploads WHERE blob_id = ?1)",
    )?;
    for blob in blobs {
        if unreferenced.execute([&blob])? == 1 {
            removed.push(blob.parse().map_err(|error| {
                db::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
            })?);
        }
    }
    Ok(removed)
}

/// How many ready items that are not sensitive are in the Trash trashed at or before
/// `until`, of those named for the job when it is `named`: the job's progress counts those
/// only, so that it betrays no sensitive or processing item to those who do not see them
/// (owner's choice, 2026-12-09).
pub fn remaining(
    connection: &Connection,
    named: Option<JobId>,
    until: i64,
) -> Result<u64, db::Error> {
    let count: i64 = match named {
        Some(job) => connection.query_row(NAMED_COUNT, [job, until], |row| row.get(0))?,
        None => connection.query_row(COUNT, [until], |row| row.get(0))?,
    };
    Ok(u64::try_from(count).unwrap_or(0))
}

impl Job for Purge {
    const KIND: &'static str = "purge";

    async fn run(self, context: Context) -> Result<(), Failure> {
        let named = self.named.then(|| context.id());
        purge(context, named, self.until, self.device, BATCH).await
    }
}

/// The job's work, in batches of at most `limit`. Its progress counts the ready items
/// that are not sensitive; the others are purged all the same.
async fn purge(
    context: Context,
    named: Option<JobId>,
    until: i64,
    device: Option<i64>,
    limit: usize,
) -> Result<(), Failure> {
    let total = context
        .database()
        .read(move |connection| remaining(connection, named, until))
        .await?;
    let mut done = 0;
    loop {
        // A step, so that a job dropped at the stop deadline still finishes the batch it
        // began: removes its files and announces it.
        let (purged, visible) = context
            .step(one_batch(context.clone(), named, until, device, limit))
            .await?;
        if purged == 0 {
            return Ok(());
        }
        done += visible as u64;
        context.progress(done, total.max(done));
        if purged < limit {
            return Ok(());
        }
        if context.is_stopping() {
            return Err(Failure::stopped());
        }
    }
}

/// Deletes one batch, removes the files of the blobs it left without a row and announces
/// it; how many items it deleted, and how many of those were ready and not sensitive.
async fn one_batch(
    context: Context,
    named: Option<JobId>,
    until: i64,
    device: Option<i64>,
    limit: usize,
) -> Result<(usize, usize), Failure> {
    let (done, failed) = delete_for_good(
        context.database(),
        context.blobs(),
        context.thumbnails(),
        context.events(),
        device,
        move |tx| batch(tx, named, until, limit),
    )
    .await?;
    match failed {
        Some(error) => Err(Failure::retry(format!(
            "a file of a purged blob could not be removed: {error}"
        ))),
        None => Ok((
            done.items.len() + done.processing.len(),
            done.items
                .iter()
                .filter(|(_, sensitive)| !sensitive)
                .count(),
        )),
    }
}

/// Runs `write`, which deletes a batch, then removes the files and thumbnails of the blobs
/// it left without a row, all under the store's [`Removal`], then announces the batch
/// with `device`. Answers what was deleted, and the first failure to remove a file, each
/// of which is logged. When `write` fails nothing is removed or announced.
///
/// Dropped midway, it leaves files no row names and says nothing, so a caller that can be
/// dropped runs it in a task of its own.
pub(crate) async fn delete_for_good<E, W>(
    database: &Database,
    blobs: &BlobStore,
    thumbnails: &Thumbnails,
    events: &Events,
    device: Option<i64>,
    write: W,
) -> Result<(Batch, Option<String>), E>
where
    W: FnOnce(&Transaction) -> Result<Batch, E> + Send + 'static,
    E: From<db::Error> + Send + 'static,
{
    // The gate before the database's writer, never after.
    let removal = blobs.removal().await;
    let done = database.write(write).await?;
    // The rows are gone, so a failure here leaves files no row names, which reconcile
    // removes; the rest of the batch is still tried.
    let failed = remove_files(blobs, thumbnails, &removal, &done.removed).await;
    drop(removal);
    announce(events, &done, device);
    Ok((done, failed))
}

/// Removes the files of `removed`, whose rows are gone, then their thumbnails off the async
/// threads, under the store's `removal` taken before the write that deleted the rows. Each
/// failure is logged and the rest still tried; answers the first.
pub(crate) async fn remove_files(
    blobs: &BlobStore,
    thumbnails: &Thumbnails,
    removal: &Removal,
    removed: &[BlobId],
) -> Option<String> {
    let mut failed = None;
    for blob in removed {
        if let Err(error) = blobs.remove(blob, removal).await {
            tracing::error!("could not remove the blob {blob}: {error}");
            failed.get_or_insert(error.to_string());
        }
    }
    let (thumbnails, removed) = (thumbnails.clone(), removed.to_vec());
    let thumbnails_removed = tokio::task::spawn_blocking(move || {
        let mut failed = None;
        for blob in &removed {
            if let Err(error) = thumbnails.remove(blob) {
                tracing::error!("could not remove the thumbnails of {blob}: {error}");
                failed.get_or_insert(error.to_string());
            }
        }
        failed
    })
    .await
    .unwrap_or_else(|error| std::panic::resume_unwind(error.into_panic()));
    failed.or(thumbnails_removed)
}

/// Tells the event streams which items left the Trash for good: those that were
/// sensitive in a notice of their own, for those who see them. The processing ones are
/// named too, after the ready ones, so that an upload waiting for one finds it gone
/// (issue #198).
fn announce(events: &Events, batch: &Batch, device: Option<i64>) {
    for hidden in [false, true] {
        let items: Vec<ItemId> = batch
            .items
            .iter()
            .chain(&batch.processing)
            .filter(|(_, sensitive)| *sensitive == hidden)
            .map(|(item, _)| *item)
            .collect();
        if !items.is_empty() {
            events.items_changed(ItemsChange {
                items,
                many: false,
                places: vec![Place::Trash],
                device,
                hidden,
            });
        }
    }
}

#[cfg(test)]
mod tests {

    use hoard_api::{Kind, ServerEvent};
    use tokio::io::AsyncWriteExt;

    use super::*;
    use crate::accounts::new_database;
    use crate::blobs::Stored;
    use crate::events::Next;
    use crate::items::{NewAttachment, NewItem, NewVersion};
    use crate::jobs::Happened;
    use crate::scratch::{HANG, Scratch};
    use crate::thumbnails::Size;
    use hoard_api::AttachmentRole;

    fn stored(seed: &str) -> Stored {
        Stored {
            id: BlobId::of(seed.as_bytes()),
            size: seed.len() as u64,
        }
    }

    fn version(blob: Stored) -> NewVersion {
        NewVersion {
            blob,
            file_name: None,
            media_type: None,
            kind: Kind::Image,
        }
    }

    fn attachment(blob: Stored) -> NewAttachment {
        NewAttachment {
            role: AttachmentRole::Other,
            blob,
            file_name: None,
            media_type: None,
        }
    }

    /// A ready item of these pages and attachments, trashed at `trashed_at` if given.
    fn add(
        tx: &Transaction,
        pages: &[Stored],
        attachments: &[Stored],
        trashed_at: Option<i64>,
        sensitive: bool,
    ) -> ItemId {
        let id = items::create(
            tx,
            &NewItem {
                pages: pages.iter().copied().map(version).collect(),
                attachments: attachments.iter().copied().map(attachment).collect(),
            },
            1,
        )
        .unwrap();
        items::make_ready(tx, id).unwrap();
        tx.execute(
            "UPDATE items SET trashed_at = ?2, sensitive = ?3 WHERE id = ?1",
            params![id.as_bytes().as_slice(), trashed_at, sensitive],
        )
        .unwrap();
        id
    }

    fn count(connection: &Connection, sql: &str) -> i64 {
        connection.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    fn blob_rows(connection: &Connection) -> Vec<String> {
        connection
            .prepare("SELECT id FROM blobs ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn a_batch_deletes_the_items_trashed_by_the_cutoff_with_everything_theirs() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let first = add(
            &tx,
            &[stored("a1"), stored("a2")],
            &[stored("a3")],
            Some(10),
            false,
        );
        let second = add(&tx, &[stored("b")], &[], Some(20), true);
        let later = add(&tx, &[stored("c")], &[], Some(30), false);
        let kept = add(&tx, &[stored("d")], &[], None, false);
        tx.execute_batch(
            "INSERT INTO tags (id, created_at) VALUES (1, 0);
             INSERT INTO collections (id, name, folded, position, smart, created_at)
                 VALUES (1, 'C', 'c', 0, 0, 0);
             INSERT INTO fields (id, key, key_folded, name, name_folded, type, created_at)
                 VALUES (1, 'note', 'note', 'Note', 'note', 'text', 0);",
        )
        .unwrap();
        for item in [first, kept] {
            let key = item.as_bytes().as_slice();
            tx.execute(
                "INSERT INTO item_tags (tag_id, item_id, added_at) VALUES (1, ?1, 0)",
                [key],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO collection_items (collection_id, item_id, position, added_at)
                 VALUES (1, ?1, 0, 0)",
                [key],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO item_fields (item_id, field_id, text_value) VALUES (?1, 1, 'x')",
                [key],
            )
            .unwrap();
        }
        tx.commit().unwrap();

        let tx = connection.transaction().unwrap();
        let done = batch(&tx, None, 25, BATCH).unwrap();
        tx.commit().unwrap();
        assert_eq!(done.items, vec![(first, false), (second, true)]);
        let mut removed = done.removed.clone();
        removed.sort();
        let mut expected = vec![
            stored("a1").id,
            stored("a2").id,
            stored("a3").id,
            stored("b").id,
        ];
        expected.sort();
        assert_eq!(removed, expected);

        let remaining_items: Vec<Vec<u8>> = connection
            .prepare("SELECT id FROM items ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let mut expected_items = vec![later.as_bytes().to_vec(), kept.as_bytes().to_vec()];
        expected_items.sort();
        assert_eq!(remaining_items, expected_items);
        for (table, left) in [
            ("pages", 2),
            ("versions", 2),
            ("attachments", 0),
            ("item_tags", 1),
            ("collection_items", 1),
            ("item_fields", 1),
            ("item_text", 2),
        ] {
            assert_eq!(
                count(&connection, &format!("SELECT count(*) FROM {table}")),
                left,
                "{table}"
            );
        }
        assert_eq!(
            blob_rows(&connection),
            vec![stored("c").id.to_string(), stored("d").id.to_string()]
                .into_iter()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
        );
        // Nothing more by that cutoff.
        let tx = connection.transaction().unwrap();
        assert_eq!(batch(&tx, None, 25, BATCH).unwrap(), Batch::default());
    }

    #[test]
    fn a_batch_takes_the_oldest_in_the_trash_first_up_to_its_limit() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let newer = add(&tx, &[stored("n")], &[], Some(20), false);
        let older = add(&tx, &[stored("o")], &[], Some(10), false);
        tx.commit().unwrap();
        let tx = connection.transaction().unwrap();
        assert_eq!(
            batch(&tx, None, 100, 1).unwrap().items,
            vec![(older, false)]
        );
        assert_eq!(
            batch(&tx, None, 100, 1).unwrap().items,
            vec![(newer, false)]
        );
        assert_eq!(batch(&tx, None, 100, 1).unwrap().items, vec![]);
    }

    #[test]
    fn a_processing_item_is_purged_after_the_ready_ones_and_listed_apart() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let processing = add(&tx, &[stored("p")], &[], Some(5), false);
        tx.execute(
            "UPDATE items SET processing = 1 WHERE id = ?1",
            [processing.as_bytes().as_slice()],
        )
        .unwrap();
        let ready = add(&tx, &[stored("r")], &[], Some(10), false);
        // Not counted: the progress tells of ready items only.
        assert_eq!(remaining(&tx, None, 100).unwrap(), 1);
        assert_eq!(
            batch(&tx, None, 100, 1).unwrap(),
            Batch {
                items: vec![(ready, false)],
                processing: vec![],
                removed: vec![stored("r").id],
            }
        );
        assert_eq!(
            batch(&tx, None, 100, 1).unwrap(),
            Batch {
                items: vec![],
                processing: vec![(processing, false)],
                removed: vec![stored("p").id],
            }
        );
        assert_eq!(count(&tx, "SELECT count(*) FROM items"), 0);
    }

    #[test]
    fn an_item_restored_or_trashed_after_the_cutoff_is_kept() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let restored = add(&tx, &[stored("r")], &[], Some(10), false);
        tx.execute(
            "UPDATE items SET trashed_at = NULL WHERE id = ?1",
            [restored.as_bytes().as_slice()],
        )
        .unwrap();
        add(&tx, &[stored("t")], &[], Some(101), false);
        assert_eq!(remaining(&tx, None, 100).unwrap(), 0);
        assert_eq!(batch(&tx, None, 100, BATCH).unwrap(), Batch::default());
        assert_eq!(count(&tx, "SELECT count(*) FROM items"), 2);
    }

    #[test]
    fn a_blob_something_left_refers_to_keeps_its_row() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        // Shared with an item outside the Trash, as a version and as an attachment.
        add(
            &tx,
            &[stored("only"), stored("as version")],
            &[stored("as attachment")],
            Some(10),
            false,
        );
        add(&tx, &[stored("as attachment")], &[], None, false);
        add(&tx, &[stored("x")], &[stored("as version")], None, false);
        // Shared by two trashed items, purged in two batches.
        add(&tx, &[stored("twice")], &[], Some(11), false);
        add(&tx, &[stored("twice")], &[], Some(12), false);
        // Shared by two trashed items purged in one batch: once in the list.
        add(&tx, &[stored("pair")], &[], Some(13), false);
        add(&tx, &[stored("pair")], &[], Some(13), false);

        assert_eq!(
            batch(&tx, None, 100, 1).unwrap().removed,
            vec![stored("only").id]
        );
        assert_eq!(batch(&tx, None, 100, 1).unwrap().removed, vec![]);
        assert_eq!(
            batch(&tx, None, 100, 1).unwrap().removed,
            vec![stored("twice").id]
        );
        assert_eq!(
            batch(&tx, None, 100, 2).unwrap().removed,
            vec![stored("pair").id]
        );
        let mut left = vec![
            stored("as version").id.to_string(),
            stored("as attachment").id.to_string(),
            stored("x").id.to_string(),
        ];
        left.sort();
        assert_eq!(blob_rows(&tx), left);
    }

    #[test]
    fn a_blob_referenced_by_an_adopted_upload_is_kept_when_purging_a_trashed_item() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let shared = stored("shared with adopted upload");
        add(&tx, &[shared], &[], Some(10), false);
        let upload = crate::uploads::UploadId::generate().unwrap();
        crate::uploads::rows::insert(&tx, &upload, 1, shared.size as i64, "", 100).unwrap();
        crate::uploads::rows::set_blob(&tx, &upload, &shared.id).unwrap();

        let done = batch(&tx, None, 100, BATCH).unwrap();
        assert_eq!(done.items.len(), 1);
        assert!(done.removed.is_empty(), "{done:?}");
        assert_eq!(blob_rows(&tx), vec![shared.id.to_string()]);
    }

    const SEES: Actor = Actor {
        user: 1,
        sees_sensitive: true,
    };
    const SEES_NOT: Actor = Actor {
        user: 1,
        sees_sensitive: false,
    };

    #[test]
    fn one_deletes_the_item_named_and_the_blobs_only_it_refers_to() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let item = add(
            &tx,
            &[stored("own"), stored("shared")],
            &[],
            Some(10),
            false,
        );
        add(&tx, &[stored("shared")], &[], None, false);
        // Longer in the Trash, and not asked for.
        let other = add(&tx, &[stored("other")], &[], Some(5), false);
        assert_eq!(
            one(&tx, item, SEES_NOT).unwrap(),
            Batch {
                items: vec![(item, false)],
                processing: vec![],
                removed: vec![stored("own").id],
            }
        );
        assert_eq!(count(&tx, "SELECT count(*) FROM items"), 2);
        assert!(items::state(&tx, other, SEES).unwrap().is_some());
        assert!(matches!(one(&tx, item, SEES), Err(items::Error::NotFound)));
    }

    #[test]
    fn one_lists_a_processing_item_apart_with_its_sensitivity() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let item = add(&tx, &[stored("p")], &[], Some(10), true);
        tx.execute("UPDATE items SET processing = 1", []).unwrap();
        assert_eq!(
            one(&tx, item, SEES).unwrap(),
            Batch {
                items: vec![],
                processing: vec![(item, true)],
                removed: vec![stored("p").id],
            }
        );
    }

    #[test]
    fn one_refuses_an_item_not_in_the_trash_or_not_seen_and_deletes_nothing() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let untrashed = add(&tx, &[stored("u")], &[], None, false);
        let hidden = add(&tx, &[stored("h")], &[], Some(10), true);
        assert!(matches!(
            one(&tx, untrashed, SEES),
            Err(items::Error::NotTrashed)
        ));
        assert!(matches!(
            one(&tx, hidden, SEES_NOT),
            Err(items::Error::NotFound)
        ));
        assert_eq!(count(&tx, "SELECT count(*) FROM items"), 2);
        assert_eq!(blob_rows(&tx).len(), 2);
    }

    /// A `purge` job's row with `id`, holding `items`.
    fn name(tx: &Transaction, id: i64, items: &[ItemId]) {
        tx.execute(
            "INSERT INTO jobs (id, kind, payload, run_at, enqueued_at) VALUES (?1, 'purge', 'null', 0, 0)",
            [id],
        )
        .unwrap();
        for item in items {
            tx.execute(
                "INSERT INTO purge_items (job_id, item_id) VALUES (?1, ?2)",
                params![id, item.as_bytes().as_slice()],
            )
            .unwrap();
        }
    }

    #[test]
    fn a_named_batch_takes_the_job_s_items_still_in_the_trash_ready_ones_first() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let processing = add(&tx, &[stored("p")], &[], Some(1), false);
        tx.execute(
            "UPDATE items SET processing = 1 WHERE id = ?1",
            [processing.as_bytes().as_slice()],
        )
        .unwrap();
        let first = add(&tx, &[stored("a")], &[], Some(10), false);
        let second = add(&tx, &[stored("b")], &[], Some(20), true);
        let restored = add(&tx, &[stored("r")], &[], None, false);
        let again = add(&tx, &[stored("g")], &[], Some(101), false);
        let unnamed = add(&tx, &[stored("u")], &[], Some(10), false);
        let other = add(&tx, &[stored("o")], &[], Some(10), false);
        name(&tx, 1, &[processing, first, second, restored, again]);
        name(&tx, 2, &[other]);
        // Ready and not sensitive: `first` alone.
        assert_eq!(remaining(&tx, Some(1), 100).unwrap(), 1);

        let done = batch(&tx, Some(1), 100, 2).unwrap();
        assert_eq!(done.items, vec![(first, false), (second, true)]);
        assert_eq!(done.processing, vec![]);
        let done = batch(&tx, Some(1), 100, 2).unwrap();
        assert_eq!(done.items, vec![]);
        assert_eq!(done.processing, vec![(processing, false)]);
        assert_eq!(done.removed, vec![stored("p").id]);
        assert_eq!(batch(&tx, Some(1), 100, 2).unwrap(), Batch::default());

        for item in [restored, again, unnamed, other] {
            assert!(items::state(&tx, item, SEES).unwrap().is_some());
        }
        // The rows of the items deleted went with them; the others wait for the job's end.
        assert_eq!(count(&tx, "SELECT count(*) FROM purge_items"), 3);
        tx.execute("DELETE FROM jobs", []).unwrap();
        assert_eq!(count(&tx, "SELECT count(*) FROM purge_items"), 0);
    }

    #[test]
    fn a_named_batch_and_its_count_look_up_each_row_by_key() {
        let connection = new_database();
        for (sql, parameters) in [
            (NAMED, params![1, 0, false, 1]),
            (NAMED_COUNT, params![1, 0]),
        ] {
            let plan: Vec<String> = connection
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map(parameters, |row| row.get(3))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            let plan = plan.join("; ");
            assert!(
                plan.contains("SEARCH purge_items USING PRIMARY KEY (job_id=?)"),
                "{plan}"
            );
            assert!(plan.contains("sqlite_autoindex_items_1 (id=?)"), "{plan}");
            assert!(!plan.contains("TEMP B-TREE"), "{plan}");
        }
    }

    #[test]
    fn the_batch_and_the_count_read_their_indexes() {
        let connection = new_database();
        for (sql, parameters) in [(OLDEST, params![0, 1]), (COUNT, params![0])] {
            let plan: Vec<String> = connection
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map(parameters, |row| row.get(3))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            let plan = plan.join("; ");
            assert!(plan.contains("items_trash_by_trashed"), "{plan}");
            assert!(!plan.contains("TEMP B-TREE"), "{plan}");
        }
        let plan: Vec<String> = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {PROCESSING}"))
            .unwrap()
            .query_map(params![0, 1], |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let plan = plan.join("; ");
        assert!(plan.contains("items_processing"), "{plan}");
    }

    // The job.

    struct Library {
        _scratch: Scratch,
        database: Database,
        blobs: BlobStore,
        thumbnails: Thumbnails,
        hub: Events,
    }

    impl Library {
        fn new() -> Library {
            let scratch = Scratch::new();
            Library {
                database: Database::open(&scratch.path().join(db::FILE)).unwrap(),
                blobs: BlobStore::open(scratch.path()).unwrap(),
                thumbnails: Thumbnails::open(scratch.path()).unwrap(),
                hub: Events::new(),
                _scratch: scratch,
            }
        }

        fn context(
            &self,
        ) -> (
            Context,
            tokio::sync::broadcast::Receiver<crate::jobs::Event>,
            tokio::sync::watch::Sender<Option<std::time::Instant>>,
        ) {
            Context::for_test(
                self.database.clone(),
                self.blobs.clone(),
                self.thumbnails.clone(),
                self.hub.clone(),
            )
        }

        /// Stores `bytes` with both thumbnails.
        async fn store(&self, bytes: &str) -> Stored {
            let mut writer = self.blobs.writer().await.unwrap();
            writer.write_all(bytes.as_bytes()).await.unwrap();
            let stored = writer.finish().await.unwrap();
            for size in Size::ALL {
                self.thumbnails.write(&stored.id, size, b"thumb").unwrap();
            }
            stored
        }

        fn has_files(&self, blob: &BlobId) -> [bool; 3] {
            [
                self.blobs.local_path(blob).is_some(),
                self.thumbnails.path(blob, Size::Small).is_some(),
                self.thumbnails.path(blob, Size::Large).is_some(),
            ]
        }

        async fn add(
            &self,
            pages: Vec<Stored>,
            attachments: Vec<Stored>,
            trashed_at: Option<i64>,
            sensitive: bool,
        ) -> ItemId {
            self.database
                .write(move |tx| {
                    Ok::<_, db::Error>(add(tx, &pages, &attachments, trashed_at, sensitive))
                })
                .await
                .unwrap()
        }

        async fn items(&self) -> i64 {
            self.database
                .read(|connection| {
                    Ok::<_, db::Error>(count(connection, "SELECT count(*) FROM items"))
                })
                .await
                .unwrap()
        }
    }

    /// The `items_changed` notices published so far, with whether each is hidden. The
    /// purge has returned and publishes before it does, so a sentinel published now
    /// comes after every notice it made; the notices are what is read before it.
    async fn notices_before_a_sentinel(
        hub: &Events,
        subscription: &mut crate::events::Subscription,
    ) -> Vec<(ServerEvent, bool)> {
        let sentinel = ItemId::new_v7(0, [0xee; 10]);
        hub.items_changed(ItemsChange {
            items: vec![sentinel],
            many: false,
            places: vec![Place::All],
            device: None,
            hidden: false,
        });
        let mut seen = Vec::new();
        loop {
            let next = tokio::time::timeout(HANG, subscription.next())
                .await
                .expect("the sentinel came in time")
                .expect("the hub is open");
            if let Next::Event(published) = next {
                if matches!(&published.event, ServerEvent::ItemsChanged { items, .. } if items == &[sentinel])
                {
                    return seen;
                }
                seen.push((published.event, published.hidden));
            }
        }
    }

    fn progress(
        events: &mut tokio::sync::broadcast::Receiver<crate::jobs::Event>,
    ) -> Vec<(u64, u64)> {
        let mut seen = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let Happened::Progress { done, total } = event.happened {
                seen.push((done, total));
            }
        }
        seen
    }

    #[tokio::test]
    async fn the_files_and_thumbnails_of_blobs_nothing_refers_to_are_removed() {
        let library = Library::new();
        let only = library.store("only").await;
        let as_version = library.store("as version").await;
        let as_attachment = library.store("as attachment").await;
        let plain = library
            .add(vec![only, as_version], vec![as_attachment], Some(10), false)
            .await;
        let hidden = library.add(vec![only], vec![], Some(11), true).await;
        library.add(vec![as_attachment], vec![], None, false).await;
        library
            .add(vec![stored("x")], vec![as_version], None, false)
            .await;
        let mut subscription = library.hub.subscribe(None);
        let (context, mut events, _stop) = library.context();

        Purge {
            until: 100,
            device: Some(7),
            named: false,
        }
        .run(context)
        .await
        .unwrap();

        assert_eq!(library.has_files(&only.id), [false; 3]);
        assert_eq!(library.has_files(&as_version.id), [true; 3]);
        assert_eq!(library.has_files(&as_attachment.id), [true; 3]);
        assert_eq!(library.items().await, 2);
        // The sensitive item is purged but not counted.
        assert_eq!(progress(&mut events), vec![(1, 1)]);
        assert_eq!(
            notices_before_a_sentinel(&library.hub, &mut subscription).await,
            vec![
                (
                    ServerEvent::ItemsChanged {
                        items: vec![plain],
                        many: false,
                        places: vec![Place::Trash],
                        device: Some(7),
                    },
                    false
                ),
                (
                    ServerEvent::ItemsChanged {
                        items: vec![hidden],
                        many: false,
                        places: vec![Place::Trash],
                        device: Some(7),
                    },
                    true
                ),
            ]
        );
    }

    #[tokio::test]
    async fn the_processing_items_purged_are_named_after_the_ready_ones_the_sensitive_apart() {
        let library = Library::new();
        let ready = library
            .add(vec![stored("r")], vec![], Some(10), false)
            .await;
        let mut processing = Vec::new();
        for (seed, sensitive) in [("p", false), ("s", true)] {
            let item = library
                .add(vec![stored(seed)], vec![], Some(5), sensitive)
                .await;
            library
                .database
                .write(move |tx| {
                    tx.execute(
                        "UPDATE items SET processing = 1 WHERE id = ?1",
                        [item.as_bytes().as_slice()],
                    )
                })
                .await
                .unwrap();
            processing.push(item);
        }
        let mut subscription = library.hub.subscribe(None);
        let (context, mut events, _stop) = library.context();
        Purge {
            until: 100,
            device: Some(7),
            named: false,
        }
        .run(context)
        .await
        .unwrap();
        assert_eq!(library.items().await, 0);
        // Progress still counts the ready items only.
        assert_eq!(progress(&mut events), vec![(1, 1)]);
        assert_eq!(
            notices_before_a_sentinel(&library.hub, &mut subscription).await,
            vec![
                (
                    ServerEvent::ItemsChanged {
                        items: vec![ready, processing[0]],
                        many: false,
                        places: vec![Place::Trash],
                        device: Some(7),
                    },
                    false
                ),
                (
                    ServerEvent::ItemsChanged {
                        items: vec![processing[1]],
                        many: false,
                        places: vec![Place::Trash],
                        device: Some(7),
                    },
                    true
                ),
            ]
        );
    }

    #[tokio::test]
    async fn an_empty_trash_is_done_at_once_and_says_nothing() {
        let library = Library::new();
        library.add(vec![stored("kept")], vec![], None, false).await;
        let mut subscription = library.hub.subscribe(None);
        let (context, mut events, _stop) = library.context();
        Purge {
            until: 100,
            device: None,
            named: false,
        }
        .run(context)
        .await
        .unwrap();
        assert_eq!(library.items().await, 1);
        assert_eq!(progress(&mut events), vec![]);
        assert_eq!(
            notices_before_a_sentinel(&library.hub, &mut subscription).await,
            vec![]
        );
    }

    #[tokio::test]
    async fn the_trash_is_emptied_in_batches_of_at_most_500_each_announced() {
        let library = Library::new();
        let blob = library.store("shared by all").await;
        library
            .database
            .write(move |tx| {
                for n in 0..=BATCH as i64 {
                    add(tx, &[blob], &[], Some(n), false);
                }
                Ok::<_, db::Error>(())
            })
            .await
            .unwrap();
        let mut subscription = library.hub.subscribe(None);
        let (context, mut events, _stop) = library.context();
        Purge {
            until: 1_000,
            device: None,
            named: false,
        }
        .run(context)
        .await
        .unwrap();
        assert_eq!(library.items().await, 0);
        assert_eq!(progress(&mut events), vec![(500, 501), (501, 501)]);
        let sizes: Vec<usize> = notices_before_a_sentinel(&library.hub, &mut subscription)
            .await
            .into_iter()
            .map(|(event, _)| match event {
                ServerEvent::ItemsChanged { items, .. } => items.len(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(sizes, vec![500, 1]);
        assert_eq!(library.has_files(&blob.id), [false; 3]);
    }

    #[tokio::test]
    async fn progress_counts_only_the_items_that_are_not_sensitive() {
        let library = Library::new();
        for (n, sensitive) in [false, true, false, true].into_iter().enumerate() {
            let blob = library.store(&format!("item {n}")).await;
            library
                .add(vec![blob], vec![], Some(n as i64), sensitive)
                .await;
        }
        let (context, mut events, _stop) = library.context();
        purge(context, None, 100, None, 1).await.unwrap();
        assert_eq!(library.items().await, 0);
        assert_eq!(progress(&mut events), vec![(1, 2), (1, 2), (2, 2), (2, 2)]);
    }

    #[tokio::test]
    async fn stopping_gives_up_between_batches_and_running_again_finishes_the_rest() {
        let library = Library::new();
        for n in 0..3 {
            let blob = library.store(&format!("item {n}")).await;
            library.add(vec![blob], vec![], Some(n), false).await;
        }
        let (context, mut events, stop) = library.context();
        // The first batch waits at the gate until the server is stopping, so the job is
        // told between its first batch and its second.
        let pin = library.blobs.pin().await;
        let job = tokio::spawn(purge(context, None, 100, None, 1));
        // It is counted waiting once it has asked for the gate, which a pin holds.
        library
            .blobs
            .waiting()
            .wait_for(|waiting| waiting.removals == 1)
            .await
            .unwrap();
        stop.send_replace(Some(std::time::Instant::now()));
        drop(pin);
        let failure = job.await.unwrap().unwrap_err();
        assert_eq!(failure.to_string(), Failure::stopped().to_string());
        assert_eq!(library.items().await, 2);
        assert_eq!(progress(&mut events), vec![(1, 3)]);

        let (context, mut events, _stop) = library.context();
        purge(context, None, 100, None, 1).await.unwrap();
        assert_eq!(library.items().await, 0);
        assert_eq!(progress(&mut events), vec![(1, 2), (2, 2)]);
    }

    #[tokio::test]
    async fn a_named_job_stopped_between_batches_and_run_again_deletes_what_is_left() {
        let library = Library::new();
        let mut items = Vec::new();
        for n in 0..3 {
            let blob = library.store(&format!("item {n}")).await;
            items.push(library.add(vec![blob], vec![], Some(n), false).await);
        }
        let kept = library
            .add(vec![stored("kept")], vec![], Some(0), false)
            .await;
        library
            .database
            .write(move |tx| {
                name(tx, 1, &items);
                Ok::<_, db::Error>(())
            })
            .await
            .unwrap();
        let (context, mut events, stop) = library.context();
        let pin = library.blobs.pin().await;
        let job = tokio::spawn(purge(context, Some(1), 100, None, 1));
        library
            .blobs
            .waiting()
            .wait_for(|waiting| waiting.removals == 1)
            .await
            .unwrap();
        stop.send_replace(Some(std::time::Instant::now()));
        drop(pin);
        let failure = job.await.unwrap().unwrap_err();
        assert_eq!(failure.to_string(), Failure::stopped().to_string());
        assert_eq!(library.items().await, 3);
        assert_eq!(progress(&mut events), vec![(1, 3)]);

        // Run again, as the runner does, with the context's job ID.
        let (context, mut events, _stop) = library.context();
        Purge {
            until: 100,
            device: None,
            named: true,
        }
        .run(context)
        .await
        .unwrap();
        assert_eq!(library.items().await, 1);
        assert_eq!(progress(&mut events), vec![(2, 2)]);
        let left = library
            .database
            .read(move |connection| items::state(connection, kept, SEES))
            .await
            .unwrap();
        assert!(left.is_some());
    }
}
