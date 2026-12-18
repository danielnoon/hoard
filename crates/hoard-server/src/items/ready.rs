//! An item becomes ready once its `probe` and `thumbnails` jobs have both ended
//! (docs/design/server.md, "Jobs"; decisions 0057 and 0071).
//!
//! The commit enqueues `probe` alone; the write that ends it enqueues `thumbnails`
//! ([`awaits_thumbnails`]). Each of the two jobs calls [`end_job`] in the write that ends
//! it, after its own row is written. Writes are one at a time, so whichever ends second
//! sees the other ended, and [`super::make_ready`]'s guard on `processing` makes exactly
//! one notice.

use hoard_api::ItemId;
use rusqlite::{Connection, Transaction};

use crate::db;
use crate::events::ItemsChange;
use crate::jobs::Job;
use crate::probe::Probe;
use crate::thumbnails::MakeThumbnails;

/// The processing items: read from their partial index (migration 0012).
const PROCESSING: &str = "SELECT id FROM items WHERE processing = 1";

/// Whether a job of either kind (`?2`, `?3`) for the item `?1` is queued or running: read
/// from the pending jobs' index by item (migration 0012), whose expression and condition
/// it spells as the index does.
const PENDING: &str = "SELECT 1 FROM jobs \
     WHERE kind IN (?2, ?3) AND state IN ('queued', 'running') \
       AND json_extract(payload, '$.item') = ?1";

/// Whether the item `?1` (its ID's text as `?2`) exists, is processing and has no job of
/// the kind `?3` queued or running: read from the pending jobs' index by item.
const AWAITS: &str = "SELECT 1 FROM items WHERE id = ?1 AND processing = 1 \
     AND NOT EXISTS (SELECT 1 FROM jobs \
         WHERE kind = ?3 AND state IN ('queued', 'running') \
           AND json_extract(payload, '$.item') = ?2)";

/// Whether the write that ends `item`'s `probe` is to enqueue its `thumbnails`: the item
/// still exists, is processing and has no `thumbnails` job queued or running.
pub fn awaits_thumbnails(connection: &Connection, item: ItemId) -> Result<bool, db::Error> {
    let mut statement = connection.prepare_cached(AWAITS)?;
    statement.exists((
        item.as_bytes().as_slice(),
        item.to_string(),
        MakeThumbnails::KIND,
    ))
}

/// Called in the write that ends a `probe` or `thumbnails` job of `item`: makes the item
/// ready unless a job of either kind for it is still queued or running, and answers the
/// notice that announces it, naming `device`, the one that committed it. `None` when a
/// job is pending, or the item is ready already or gone.
pub fn end_job(
    tx: &Transaction<'_>,
    item: ItemId,
    device: Option<i64>,
) -> Result<Option<ItemsChange>, db::Error> {
    if pending(tx, item)? {
        return Ok(None);
    }
    Ok(super::make_ready(tx, item)?.map(|state| ItemsChange {
        items: vec![item],
        places: state.places(),
        device,
        hidden: state.sensitive,
    }))
}

/// Makes ready every processing item with no `probe` or `thumbnails` job queued or
/// running, as one is after the runner failed its job itself; publishes nothing. Answers
/// how many it made ready.
pub fn sweep(tx: &Transaction<'_>) -> Result<usize, db::Error> {
    let processing = tx
        .prepare(PROCESSING)?
        .query_map([], |row| row.get::<_, [u8; 16]>(0))?
        .map(|id| id.map(ItemId::from_bytes))
        .collect::<Result<Vec<_>, _>>()?;
    let mut made = 0;
    for item in processing {
        if !pending(tx, item)? && super::make_ready(tx, item)?.is_some() {
            made += 1;
        }
    }
    Ok(made)
}

/// Whether a `probe` or `thumbnails` job of `item` is queued or running. A payload names
/// the item as its ID's text.
fn pending(connection: &Connection, item: ItemId) -> Result<bool, db::Error> {
    let mut statement = connection.prepare_cached(PENDING)?;
    statement.exists((item.to_string(), Probe::KIND, MakeThumbnails::KIND))
}

#[cfg(test)]
mod tests {
    use hoard_api::{Kind, Place};
    use rusqlite::params;

    use super::*;
    use crate::accounts::new_database;
    use crate::blobs::{self, BlobId};
    use crate::ingest;
    use crate::items::{self, NewItem, NewVersion};

    /// A processing item with its `probe` queued, as a commit by device 5 leaves it.
    fn committed(connection: &mut Connection, seed: u8) -> ItemId {
        let tx = connection.transaction().unwrap();
        let item = items::create(
            &tx,
            &NewItem {
                pages: vec![NewVersion {
                    blob: blobs::Stored {
                        id: BlobId::of(&[seed]),
                        size: 1,
                    },
                    file_name: None,
                    media_type: None,
                    kind: Kind::Image,
                }],
                attachments: vec![],
            },
            1,
        )
        .unwrap();
        ingest::enqueue_jobs(&tx, item, None, Some(5)).unwrap();
        tx.commit().unwrap();
        item
    }

    /// Ends the pending job of `kind` for `item` as the runner does: its own row written
    /// (deleted on success, marked on failing for good), then its ending, in one write.
    fn end(
        connection: &mut Connection,
        kind: &str,
        item: ItemId,
        failed: bool,
    ) -> Option<ItemsChange> {
        let tx = connection.transaction().unwrap();
        let (id, payload): (i64, String) = tx
            .query_row(
                "SELECT id, payload FROM jobs WHERE kind = ?1 AND state = 'queued' \
                 AND json_extract(payload, '$.item') = ?2",
                params![kind, item.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        if failed {
            tx.execute(
                "UPDATE jobs SET state = 'failed', failed_at = 0 WHERE id = ?1",
                [id],
            )
            .unwrap();
        } else {
            tx.execute("DELETE FROM jobs WHERE id = ?1", [id]).unwrap();
        }
        let change = match kind {
            Probe::KIND => serde_json::from_str::<Probe>(&payload).unwrap().ended(&tx),
            _ => serde_json::from_str::<MakeThumbnails>(&payload)
                .unwrap()
                .ended(&tx),
        }
        .unwrap();
        tx.commit().unwrap();
        change
    }

    fn processing(connection: &Connection, item: ItemId) -> bool {
        connection
            .query_row(
                "SELECT processing FROM items WHERE id = ?1",
                [item.as_bytes().as_slice()],
                |row| row.get(0),
            )
            .unwrap()
    }

    /// The kinds of the jobs queued for `item`, in the order they were enqueued.
    fn queued(connection: &Connection, item: ItemId) -> Vec<String> {
        connection
            .prepare(
                "SELECT kind FROM jobs WHERE state = 'queued' \
                 AND json_extract(payload, '$.item') = ?1 ORDER BY id",
            )
            .unwrap()
            .query_map([item.to_string()], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn the_probe_ending_queues_the_thumbnails_whose_ending_makes_the_item_ready() {
        let mut connection = new_database();
        let item = committed(&mut connection, 1);
        assert_eq!(queued(&connection, item), [Probe::KIND]);
        assert_eq!(end(&mut connection, Probe::KIND, item, false), None);
        assert!(processing(&connection, item));
        assert_eq!(queued(&connection, item), [MakeThumbnails::KIND]);
        assert_eq!(
            end(&mut connection, MakeThumbnails::KIND, item, false),
            Some(ItemsChange {
                items: vec![item],
                places: vec![Place::All, Place::Inbox],
                device: Some(5),
                hidden: false,
            })
        );
        assert!(!processing(&connection, item));
        assert!(queued(&connection, item).is_empty());
    }

    #[test]
    fn the_notice_tells_the_items_state_when_it_becomes_ready() {
        let mut connection = new_database();
        let item = committed(&mut connection, 1);
        connection
            .execute(
                "UPDATE items SET inbox = 0, sensitive = 1 WHERE id = ?1",
                [item.as_bytes().as_slice()],
            )
            .unwrap();
        end(&mut connection, Probe::KIND, item, false);
        assert_eq!(
            end(&mut connection, MakeThumbnails::KIND, item, false),
            Some(ItemsChange {
                items: vec![item],
                places: vec![Place::All],
                device: Some(5),
                hidden: true,
            })
        );
    }

    #[test]
    fn a_probe_failed_for_good_still_queues_the_thumbnails_and_a_job_failed_has_ended() {
        let mut connection = new_database();
        let item = committed(&mut connection, 1);
        assert_eq!(end(&mut connection, Probe::KIND, item, true), None);
        assert_eq!(queued(&connection, item), [MakeThumbnails::KIND]);
        assert!(end(&mut connection, MakeThumbnails::KIND, item, true).is_some());
        assert!(!processing(&connection, item));
    }

    #[test]
    fn a_thumbnails_job_already_pending_is_not_queued_twice() {
        let mut connection = new_database();
        let item = committed(&mut connection, 1);
        connection
            .execute(
                "INSERT INTO jobs (kind, payload, run_at, enqueued_at) VALUES (?1, ?2, 0, 0)",
                params![
                    MakeThumbnails::KIND,
                    serde_json::json!({"item": item, "device": 5}).to_string()
                ],
            )
            .unwrap();
        assert_eq!(end(&mut connection, Probe::KIND, item, false), None);
        assert_eq!(queued(&connection, item), [MakeThumbnails::KIND]);
    }

    #[test]
    fn a_ready_item_gets_no_thumbnails_job_from_its_probe() {
        let mut connection = new_database();
        let item = committed(&mut connection, 1);
        connection
            .execute(
                "UPDATE items SET processing = 0 WHERE id = ?1",
                [item.as_bytes().as_slice()],
            )
            .unwrap();
        assert_eq!(end(&mut connection, Probe::KIND, item, false), None);
        assert!(queued(&connection, item).is_empty());
    }

    #[test]
    fn another_items_jobs_are_not_in_the_way() {
        let mut connection = new_database();
        let item = committed(&mut connection, 1);
        let other = committed(&mut connection, 2);
        end(&mut connection, Probe::KIND, item, false);
        assert!(end(&mut connection, MakeThumbnails::KIND, item, false).is_some());
        assert!(processing(&connection, other));
        assert_eq!(queued(&connection, other), [Probe::KIND]);
    }

    #[test]
    fn an_item_gone_while_processing_is_left_alone_and_gets_no_thumbnails_job() {
        let mut connection = new_database();
        let item = committed(&mut connection, 1);
        connection
            .execute(
                "DELETE FROM items WHERE id = ?1",
                [item.as_bytes().as_slice()],
            )
            .unwrap();
        assert_eq!(end(&mut connection, Probe::KIND, item, false), None);
        assert!(queued(&connection, item).is_empty());
    }

    /// The plan of `sql` bound to `parameters`, one line per step.
    fn plan(connection: &Connection, sql: &str, parameters: impl rusqlite::Params) -> String {
        connection
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .query_map(parameters, |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join("; ")
    }

    #[test]
    fn the_pending_test_and_the_processing_items_are_read_from_their_indexes() {
        let connection = new_database();
        let pending = plan(
            &connection,
            PENDING,
            ("x", Probe::KIND, MakeThumbnails::KIND),
        );
        assert!(pending.contains("jobs_pending_by_item"), "{pending}");
        assert!(!pending.contains("SCAN"), "{pending}");
        let awaits = plan(
            &connection,
            AWAITS,
            (&[0u8; 16][..], "x", MakeThumbnails::KIND),
        );
        assert!(awaits.contains("jobs_pending_by_item"), "{awaits}");
        assert!(!awaits.contains("SCAN"), "{awaits}");
        let processing = plan(&connection, PROCESSING, []);
        assert!(processing.contains("items_processing"), "{processing}");
    }

    #[test]
    fn a_payload_enqueued_before_jobs_named_the_device_names_none() {
        let item = ItemId::new_v7(1, [0; 10]);
        let payload = serde_json::json!({ "item": item }).to_string();
        assert_eq!(
            serde_json::from_str::<Probe>(&payload).unwrap().device,
            None
        );
        assert_eq!(
            serde_json::from_str::<MakeThumbnails>(&payload)
                .unwrap()
                .device,
            None
        );
    }

    #[test]
    fn the_sweep_makes_ready_the_processing_items_with_no_job_pending() {
        let mut connection = new_database();
        let stranded = committed(&mut connection, 1);
        let waiting = committed(&mut connection, 2);
        // The runner failed the stranded item's jobs itself, which ends nothing.
        connection
            .execute(
                "UPDATE jobs SET state = 'failed', failed_at = 0 \
                 WHERE json_extract(payload, '$.item') = ?1",
                [stranded.to_string()],
            )
            .unwrap();
        let tx = connection.transaction().unwrap();
        assert_eq!(sweep(&tx).unwrap(), 1);
        tx.commit().unwrap();
        assert!(!processing(&connection, stranded));
        assert!(processing(&connection, waiting));
    }
}
