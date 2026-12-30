//! An item becomes ready once its `probe`, `convert` and `thumbnails` jobs have all
//! ended (docs/design/server.md, "Jobs"; decisions 0057 and 0071); a `probe` or a
//! `convert` that fails for good refuses it instead.
//!
//! The commit enqueues `probe` alone; the write that ends it enqueues a `convert` for
//! each page to convert, or else `thumbnails` ([`awaits_thumbnails`]), and the write
//! that ends the last `convert` enqueues `thumbnails`. Each job calls [`end_job`] in the
//! write that ends it, after its own row is written. Writes are one at a time, so
//! whichever ends last sees the others ended, and [`super::make_ready`]'s guard on
//! `processing` makes exactly one notice.

use hoard_api::ItemId;
use rusqlite::{Connection, Transaction};

use super::refuse::{RefusalReason, refuse};
use crate::convert::Convert;
use crate::db;
use crate::events::ItemsChange;
use crate::jobs::Job;
use crate::probe::Probe;
use crate::thumbnails::MakeThumbnails;

/// The processing items: read from their partial index (migration 0012).
const PROCESSING: &str = "SELECT id FROM items WHERE processing = 1";

/// Whether a job of any of the kinds `?2`, `?3`, `?4` for the item `?1` is queued or
/// running: read from the pending jobs' index by item (migration 0012), whose expression
/// and condition it spells as the index does.
const PENDING: &str = "SELECT 1 FROM jobs \
     WHERE kind IN (?2, ?3, ?4) AND state IN ('queued', 'running') \
       AND json_extract(payload, '$.item') = ?1";

/// Whether a job of the kind `?2` for the item `?1` is queued or running, from the same
/// index.
const PENDING_OF_KIND: &str = "SELECT 1 FROM jobs \
     WHERE kind = ?2 AND state IN ('queued', 'running') \
       AND json_extract(payload, '$.item') = ?1";

/// Whether a failed job of the kind `?2` names the item `?1`, its ID's text. Read at
/// the start only, for the few items the sweep finds stranded: failed jobs are in no
/// index.
const THUMBNAILS_FAILED: &str = "SELECT 1 FROM jobs \
     WHERE kind = ?2 AND state = 'failed' AND json_extract(payload, '$.item') = ?1";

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

/// Whether a `convert` job of `item` is queued or running.
pub fn converting(connection: &Connection, item: ItemId) -> Result<bool, db::Error> {
    let mut statement = connection.prepare_cached(PENDING_OF_KIND)?;
    statement.exists((item.to_string(), Convert::KIND))
}

/// Called in the write that ends a `probe`, `convert` or `thumbnails` job of `item`: makes
/// the item ready unless a job of those kinds for it is still queued or running, and
/// answers the notice that announces it, naming `device`, the one that committed it.
/// `None` when a job is pending, or the item is ready already or gone.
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
        many: false,
        places: state.places(),
        device,
        hidden: state.sensitive,
    }))
}

/// What [`sweep`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Swept {
    /// How many items it made ready.
    pub ready: usize,
    /// How many it refused.
    pub refused: usize,
}

/// Ends every processing item with no `probe`, `convert` or `thumbnails` job queued or
/// running, as one is after the runner failed its job itself: makes it ready when a failed
/// `thumbnails` job names it, since only `thumbnails` may fail and leave its item to
/// become ready, and otherwise refuses it as not convertible, leaving its files to
/// reconcile. Publishes nothing.
pub fn sweep(tx: &Transaction<'_>) -> Result<Swept, db::Error> {
    let processing = tx
        .prepare(PROCESSING)?
        .query_map([], |row| row.get::<_, [u8; 16]>(0))?
        .map(|id| id.map(ItemId::from_bytes))
        .collect::<Result<Vec<_>, _>>()?;
    let mut swept = Swept::default();
    for item in processing {
        if pending(tx, item)? {
            continue;
        }
        let thumbnails_failed = tx
            .prepare_cached(THUMBNAILS_FAILED)?
            .exists((item.to_string(), MakeThumbnails::KIND))?;
        if thumbnails_failed {
            if super::make_ready(tx, item)?.is_some() {
                swept.ready += 1;
            }
        } else if refuse(tx, item, RefusalReason::NotConvertible)?.is_some() {
            swept.refused += 1;
        }
    }
    Ok(swept)
}

/// Whether a `probe`, `convert` or `thumbnails` job of `item` is queued or running. A
/// payload names the item as its ID's text.
fn pending(connection: &Connection, item: ItemId) -> Result<bool, db::Error> {
    let mut statement = connection.prepare_cached(PENDING)?;
    statement.exists((
        item.to_string(),
        Probe::KIND,
        Convert::KIND,
        MakeThumbnails::KIND,
    ))
}

#[cfg(test)]
mod tests {
    use hoard_api::{Kind, Place};
    use rusqlite::params;

    use super::*;
    use crate::accounts::new_database;
    use crate::blobs::{self, BlobId};
    use crate::events::{Notice, Refusal};
    use crate::ingest;
    use crate::items::refuse::RefusalReason;
    use crate::items::{self, NewItem, NewVersion};
    use crate::jobs::Outcome;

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
    fn end(connection: &mut Connection, kind: &str, item: ItemId, failed: bool) -> Option<Notice> {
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
        let outcome = if failed {
            Outcome::Failed
        } else {
            Outcome::Succeeded
        };
        let change = match kind {
            Probe::KIND => serde_json::from_str::<Probe>(&payload)
                .unwrap()
                .ended(&tx, outcome),
            Convert::KIND => serde_json::from_str::<Convert>(&payload)
                .unwrap()
                .ended(&tx, outcome),
            _ => serde_json::from_str::<MakeThumbnails>(&payload)
                .unwrap()
                .ended(&tx, outcome),
        }
        .unwrap();
        tx.commit().unwrap();
        change
    }

    /// A processing item of `pages` pages with its `probe` queued, each page's default
    /// version marked convertible when `convertible`, as the probe's write leaves it.
    fn committed_pages(
        connection: &mut Connection,
        seed: u8,
        pages: u8,
        convertible: bool,
    ) -> ItemId {
        let tx = connection.transaction().unwrap();
        let item = items::create(
            &tx,
            &NewItem {
                pages: (0..pages)
                    .map(|page| NewVersion {
                        blob: blobs::Stored {
                            id: BlobId::of(&[seed, page]),
                            size: 2,
                        },
                        file_name: None,
                        media_type: None,
                        kind: Kind::Image,
                    })
                    .collect(),
                attachments: vec![],
            },
            1,
        )
        .unwrap();
        ingest::enqueue_jobs(&tx, item, None, Some(5)).unwrap();
        tx.execute(
            "UPDATE versions SET convertible = ?2 \
             WHERE page_id IN (SELECT id FROM pages WHERE item_id = ?1)",
            params![item.as_bytes().as_slice(), convertible],
        )
        .unwrap();
        tx.commit().unwrap();
        item
    }

    #[test]
    fn the_probe_queues_a_convert_per_page_whose_last_ending_queues_the_thumbnails() {
        let mut connection = new_database();
        let item = committed_pages(&mut connection, 1, 2, true);
        assert_eq!(end(&mut connection, Probe::KIND, item, false), None);
        assert_eq!(queued(&connection, item), [Convert::KIND, Convert::KIND]);
        convert_done(&connection, item, 0);
        assert_eq!(end(&mut connection, Convert::KIND, item, false), None);
        assert_eq!(queued(&connection, item), [Convert::KIND]);
        assert!(processing(&connection, item));
        convert_done(&connection, item, 1);
        assert_eq!(end(&mut connection, Convert::KIND, item, false), None);
        assert_eq!(queued(&connection, item), [MakeThumbnails::KIND]);
        assert!(processing(&connection, item));
        assert!(end(&mut connection, MakeThumbnails::KIND, item, false).is_some());
        assert!(!processing(&connection, item));
    }

    /// Converts page `position` of `item` as the `convert` job's write does: its version
    /// becomes the original, and a conversion that is not convertible the default.
    fn convert_done(connection: &Connection, item: ItemId, position: i64) {
        let page: i64 = connection
            .query_row(
                "SELECT id FROM pages WHERE item_id = ?1 AND position = ?2",
                params![item.as_bytes().as_slice(), position],
                |row| row.get(0),
            )
            .unwrap();
        let blob = BlobId::of(&[9, position as u8]).to_string();
        connection
            .execute(
                "UPDATE versions SET is_default = 0, is_original = 1 WHERE page_id = ?1",
                [page],
            )
            .unwrap();
        connection
            .execute("INSERT INTO blobs (id, size) VALUES (?1, 1)", [&blob])
            .unwrap();
        connection
            .execute(
                "INSERT INTO versions (page_id, blob_id, is_default, kind, added_at) \
                 VALUES (?1, ?2, 1, 'image', 0)",
                params![page, blob],
            )
            .unwrap();
    }

    #[test]
    fn a_page_left_unconverted_when_the_last_convert_ends_refuses_the_item() {
        let mut connection = new_database();
        let item = committed_pages(&mut connection, 1, 2, true);
        end(&mut connection, Probe::KIND, item, false);
        // The first page's convert is failed by the runner at recovery, which ends
        // nothing; the second's succeeds.
        connection
            .execute(
                "UPDATE jobs SET state = 'failed', failed_at = 0 WHERE id = \
                 (SELECT min(id) FROM jobs WHERE kind = ?1)",
                [Convert::KIND],
            )
            .unwrap();
        convert_done(&connection, item, 1);
        assert_eq!(
            end(&mut connection, Convert::KIND, item, false),
            Some(Notice::Refused(Refusal {
                item,
                reason: RefusalReason::NotConvertible,
                device: Some(5),
                hidden: false,
            }))
        );
        assert!(gone(&connection, item));
        assert!(queued(&connection, item).is_empty());
    }

    #[test]
    fn an_item_in_the_set_gets_its_thumbnails_from_the_probe() {
        let mut connection = new_database();
        let item = committed_pages(&mut connection, 1, 2, false);
        end(&mut connection, Probe::KIND, item, false);
        assert_eq!(queued(&connection, item), [MakeThumbnails::KIND]);
    }

    #[test]
    fn a_convert_failed_for_good_refuses_its_item_as_not_convertible() {
        let mut connection = new_database();
        let item = committed_pages(&mut connection, 1, 2, true);
        end(&mut connection, Probe::KIND, item, false);
        assert_eq!(
            end(&mut connection, Convert::KIND, item, true),
            Some(Notice::Refused(Refusal {
                item,
                reason: RefusalReason::NotConvertible,
                device: Some(5),
                hidden: false,
            }))
        );
        assert!(gone(&connection, item));
        assert_eq!(
            super::super::refuse::refused(&connection, item, crate::probe::SEES_ALL, true).unwrap(),
            Some(RefusalReason::NotConvertible)
        );
        // Its blobs' rows went with it; the files are left to reconcile.
        let blobs: i64 = connection
            .query_row("SELECT count(*) FROM blobs", [], |row| row.get(0))
            .unwrap();
        assert_eq!(blobs, 0);
    }

    #[test]
    fn the_sweep_refuses_an_item_whose_convert_the_runner_failed() {
        let mut connection = new_database();
        let item = committed_pages(&mut connection, 1, 1, true);
        end(&mut connection, Probe::KIND, item, false);
        assert_eq!(queued(&connection, item), [Convert::KIND]);
        failed_by_the_runner(&connection, item);
        let tx = connection.transaction().unwrap();
        assert_eq!(
            sweep(&tx).unwrap(),
            Swept {
                ready: 0,
                refused: 1
            }
        );
        tx.commit().unwrap();
        assert_eq!(
            super::super::refuse::refused(&connection, item, crate::probe::SEES_ALL, true).unwrap(),
            Some(RefusalReason::NotConvertible)
        );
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
            Some(Notice::Items(ItemsChange {
                items: vec![item],
                many: false,
                places: vec![Place::All, Place::Inbox],
                device: Some(5),
                hidden: false,
            }))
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
            Some(Notice::Items(ItemsChange {
                items: vec![item],
                many: false,
                places: vec![Place::All],
                device: Some(5),
                hidden: true,
            }))
        );
    }

    #[test]
    fn a_probe_failed_for_good_refuses_its_processing_item_and_queues_nothing() {
        let mut connection = new_database();
        let item = committed(&mut connection, 1);
        connection
            .execute(
                "UPDATE items SET sensitive = 1 WHERE id = ?1",
                [item.as_bytes().as_slice()],
            )
            .unwrap();
        assert_eq!(
            end(&mut connection, Probe::KIND, item, true),
            Some(Notice::Refused(Refusal {
                item,
                reason: RefusalReason::NotConvertible,
                device: Some(5),
                hidden: true,
            }))
        );
        assert!(gone(&connection, item));
        assert_eq!(
            super::super::refuse::refused(&connection, item, crate::probe::SEES_ALL, true).unwrap(),
            Some(RefusalReason::NotConvertible)
        );
        assert!(queued(&connection, item).is_empty());
        // Its blob's row went with it; its file is left to reconcile.
        let blobs: i64 = connection
            .query_row("SELECT count(*) FROM blobs", [], |row| row.get(0))
            .unwrap();
        assert_eq!(blobs, 0);
    }

    #[test]
    fn a_probe_failed_for_good_on_a_ready_item_refuses_nothing() {
        let mut connection = new_database();
        let item = committed(&mut connection, 1);
        connection
            .execute(
                "UPDATE items SET processing = 0 WHERE id = ?1",
                [item.as_bytes().as_slice()],
            )
            .unwrap();
        assert_eq!(end(&mut connection, Probe::KIND, item, true), None);
        assert!(!gone(&connection, item));
        assert!(queued(&connection, item).is_empty());
    }

    #[test]
    fn a_thumbnails_job_failed_for_good_has_ended_and_makes_its_item_ready() {
        let mut connection = new_database();
        let item = committed(&mut connection, 1);
        end(&mut connection, Probe::KIND, item, false);
        assert!(end(&mut connection, MakeThumbnails::KIND, item, true).is_some());
        assert!(!processing(&connection, item));
    }

    fn gone(connection: &Connection, item: ItemId) -> bool {
        let found: i64 = connection
            .query_row(
                "SELECT count(*) FROM items WHERE id = ?1",
                [item.as_bytes().as_slice()],
                |row| row.get(0),
            )
            .unwrap();
        found == 0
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
            ("x", Probe::KIND, Convert::KIND, MakeThumbnails::KIND),
        );
        assert!(pending.contains("jobs_pending_by_item"), "{pending}");
        assert!(!pending.contains("SCAN"), "{pending}");
        let converting = plan(&connection, PENDING_OF_KIND, ("x", Convert::KIND));
        assert!(converting.contains("jobs_pending_by_item"), "{converting}");
        assert!(!converting.contains("SCAN"), "{converting}");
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

    /// Fails the pending jobs of `item` as the runner does itself, which ends nothing.
    fn failed_by_the_runner(connection: &Connection, item: ItemId) {
        connection
            .execute(
                "UPDATE jobs SET state = 'failed', failed_at = 0 \
                 WHERE state IN ('queued', 'running') AND json_extract(payload, '$.item') = ?1",
                [item.to_string()],
            )
            .unwrap();
    }

    #[test]
    fn the_sweep_makes_ready_an_item_whose_thumbnails_failed_and_refuses_one_whose_probe_did() {
        let mut connection = new_database();
        let probe_failed = committed(&mut connection, 1);
        let thumbnails_failed = committed(&mut connection, 2);
        let waiting = committed(&mut connection, 3);
        failed_by_the_runner(&connection, probe_failed);
        end(&mut connection, Probe::KIND, thumbnails_failed, false);
        failed_by_the_runner(&connection, thumbnails_failed);
        let tx = connection.transaction().unwrap();
        assert_eq!(
            sweep(&tx).unwrap(),
            Swept {
                ready: 1,
                refused: 1
            }
        );
        tx.commit().unwrap();
        assert!(!processing(&connection, thumbnails_failed));
        assert!(processing(&connection, waiting));
        assert!(gone(&connection, probe_failed));
        assert_eq!(
            super::super::refuse::refused(&connection, probe_failed, crate::probe::SEES_ALL, true)
                .unwrap(),
            Some(RefusalReason::NotConvertible)
        );
        // Its blob's row went with it.
        let blob: i64 = connection
            .query_row(
                "SELECT count(*) FROM blobs WHERE id = ?1",
                [BlobId::of(&[1]).to_string()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(blob, 0);
    }
}
