//! An item becomes ready once its `probe`, `convert` and `thumbnails` jobs have all
//! ended (docs/design/server.md, "Jobs"; decisions 0057 and 0071); a `probe` that fails for
//! good refuses its pages instead, and a `convert` that does, its page (decision 0169).
//!
//! The commit enqueues `probe` alone; the write that ends it enqueues a `convert` for
//! each page to convert, or else `thumbnails` ([`awaits_thumbnails`]), and the write
//! that ends the last `convert` enqueues `thumbnails`. A page added to an item that exists
//! has the same chain for itself, each job naming it as `added`; a job that names none is
//! the item's own, and sees none of the pending pages. Each job calls [`settle`] in the
//! write that ends it, after its own row is written. Writes are one at a time, so
//! whichever ends last sees the others ended, and [`super::make_ready`]'s guard on
//! `processing` makes exactly one notice.

use std::collections::BTreeSet;

use hoard_api::ItemId;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::refuse::{RefusalReason, refuse, refuse_chain, refuse_pages};
use crate::accounts::now;
use crate::convert::{self, Convert};
use crate::db;
use crate::events::{ItemsChange, Notice};
use crate::jobs::{self, Job};
use crate::probe::{Probe, SEES_ALL};
use crate::thumbnails::MakeThumbnails;

/// The processing items: read from their partial index (migration 0012).
const PROCESSING: &str = "SELECT id FROM items WHERE processing = 1";

/// The items with pending pages: read from the pages' partial index (migration 0026).
const WITH_PENDING: &str = "SELECT DISTINCT item_id FROM pages WHERE pending = 1";

/// The pending pages of the item `?1`, in order, each with who added it and with which
/// device.
const PENDING_PAGES: &str = "SELECT id, pending_by, pending_device FROM pages \
     WHERE item_id = ?1 AND pending = 1 ORDER BY position";

/// Whether a job of any of the kinds `?2`, `?3`, `?4` for the item `?1` is queued or
/// running, its own or an added page's: read from the pending jobs' index by item
/// (migration 0012), whose expression and condition it spells as the index does.
const PENDING: &str = "SELECT 1 FROM jobs \
     WHERE kind IN (?2, ?3, ?4) AND state IN ('queued', 'running') \
       AND json_extract(payload, '$.item') = ?1";

/// The same of one chain alone: the added page `?5`'s, or the item's own when that is null.
const PENDING_IN_CHAIN: &str = "SELECT 1 FROM jobs \
     WHERE kind IN (?2, ?3, ?4) AND state IN ('queued', 'running') \
       AND json_extract(payload, '$.item') = ?1 AND json_extract(payload, '$.added') IS ?5";

/// Whether a job of the kind `?2` of the chain `?3` for the item `?1` is queued or running,
/// from the same index.
const PENDING_OF_KIND: &str = "SELECT 1 FROM jobs \
     WHERE kind = ?2 AND state IN ('queued', 'running') \
       AND json_extract(payload, '$.item') = ?1 AND json_extract(payload, '$.added') IS ?3";

/// The device of a failed job of the kind `?2` of the chain `?3` that names the item `?1`,
/// its ID's text. Read at the start only, for the few items and pages the sweep finds
/// stranded: failed jobs are in no index.
const FAILED: &str = "SELECT json_extract(payload, '$.device') FROM jobs \
     WHERE kind = ?2 AND state = 'failed' AND json_extract(payload, '$.item') = ?1 \
       AND json_extract(payload, '$.added') IS ?3";

/// Whether the chain `?4` of the item `?1` (its ID's text as `?2`) has a page, the added one
/// still pending or, of the item's own, any of a processing item's, and no job of the kind
/// `?3` queued or running: read from the pending jobs' index by item.
const AWAITS: &str = "SELECT 1 FROM items WHERE id = ?1 \
     AND EXISTS (SELECT 1 FROM pages WHERE pages.item_id = ?1 \
         AND CASE WHEN ?4 IS NULL THEN items.processing = 1 AND pages.pending = 0 \
             ELSE pages.id = ?4 AND pages.pending = 1 END) \
     AND NOT EXISTS (SELECT 1 FROM jobs \
         WHERE kind = ?3 AND state IN ('queued', 'running') \
           AND json_extract(payload, '$.item') = ?2 \
           AND json_extract(payload, '$.added') IS ?4)";

/// Whether the write that ends the `probe` or the last `convert` of `item`, or of the page
/// `added` to it, is to enqueue the `thumbnails`: the page is there and pending, or the item
/// is processing and has a page of its own, and no such job is queued or running.
pub fn awaits_thumbnails(
    connection: &Connection,
    item: ItemId,
    added: Option<i64>,
) -> Result<bool, db::Error> {
    let mut statement = connection.prepare_cached(AWAITS)?;
    statement.exists((
        item.as_bytes().as_slice(),
        item.to_string(),
        MakeThumbnails::KIND,
        added,
    ))
}

/// Whether a `convert` job of `item`'s own, or of the page `added` to it, is queued or
/// running.
pub fn converting(
    connection: &Connection,
    item: ItemId,
    added: Option<i64>,
) -> Result<bool, db::Error> {
    let mut statement = connection.prepare_cached(PENDING_OF_KIND)?;
    statement.exists((item.to_string(), Convert::KIND, added))
}

/// Called in the write that ends a `probe`, `convert` or `thumbnails` job of `item` or of a
/// page added to it, and answers the notices to publish.
///
/// A processing item with no job of those kinds left, a pending page's included, takes its
/// pending pages and is made ready, announced once with `device`, that of the job that
/// ended; that is no edit, and its changed date stays. A ready item takes its pending pages in order, up to the first that still has a
/// job, which changes it, by who added the last of them, and is announced once for each device that added one of them.
pub fn settle(
    tx: &Transaction<'_>,
    item: ItemId,
    device: Option<i64>,
) -> Result<Vec<Notice>, db::Error> {
    let Some(state) = super::state(tx, item, SEES_ALL)? else {
        return Ok(Vec::new());
    };
    let mut joining = pending_pages(tx, item)?;
    let devices = if state.processing {
        if pending(tx, item)? {
            return Ok(Vec::new());
        }
        super::make_ready(tx, item)?;
        vec![device]
    } else {
        let mut judged = 0;
        while judged < joining.len() && !chain_pending(tx, item, Some(joining[judged].id))? {
            judged += 1;
        }
        joining.truncate(judged);
        let mut devices = Vec::new();
        for page in &joining {
            if !devices.contains(&page.device) {
                devices.push(page.device);
            }
        }
        devices
    };
    join(tx, &joining)?;
    if let Some(last) = joining.last().filter(|_| !state.processing) {
        tx.execute(
            "UPDATE items SET changed_at = ?2, changed_by = ?3 WHERE id = ?1",
            params![item.as_bytes().as_slice(), now(), last.by],
        )?;
    }
    Ok(devices
        .into_iter()
        .map(|device| {
            Notice::Items(ItemsChange {
                items: vec![item],
                many: false,
                places: state.places(),
                device,
                hidden: state.sensitive,
            })
        })
        .collect())
}

/// A page added to an item that has not joined it.
struct PendingPage {
    id: i64,
    /// Who added it; `None` once that user is removed.
    by: Option<i64>,
    device: Option<i64>,
}

fn pending_pages(connection: &Connection, item: ItemId) -> Result<Vec<PendingPage>, db::Error> {
    connection
        .prepare_cached(PENDING_PAGES)?
        .query_map([item.as_bytes().as_slice()], |row| {
            Ok(PendingPage {
                id: row.get(0)?,
                by: row.get(1)?,
                device: row.get(2)?,
            })
        })?
        .collect()
}

/// Makes `pages` pages of their item, in the places they have.
fn join(tx: &Transaction<'_>, pages: &[PendingPage]) -> Result<(), db::Error> {
    let mut joined = tx.prepare_cached(
        "UPDATE pages SET pending = 0, pending_by = NULL, pending_device = NULL WHERE id = ?1",
    )?;
    for page in pages {
        joined.execute([page.id])?;
    }
    Ok(())
}

/// What [`sweep`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Swept {
    /// How many items it made ready.
    pub ready: usize,
    /// How many it refused.
    pub refused: usize,
    /// How many it gave their `thumbnails` to go on with, without the pages that could not
    /// be converted.
    pub continued: usize,
    /// How many pages added to an item it refused by themselves.
    pub pages_refused: usize,
}

/// Ends what the runner failed itself, which ended nothing. Publishes nothing, and leaves
/// files to reconcile.
///
/// First each pending page with no job queued or running: refused when a failed `probe`
/// names it, or a failed `convert` does and it is still unconverted; given its `thumbnails`
/// when it was converted all the same. One whose `thumbnails` failed is fine.
///
/// Then each processing item with no such job of its own: fine when a failed `thumbnails`
/// of its own names it, since only `thumbnails` may fail and leave its item to become ready.
/// One a failed `convert` names and no failed `probe` loses the pages still unconverted and,
/// when a page of its own is left, gets its `thumbnails` and stays processing. Any other is
/// refused as not convertible, but for one that had pending pages: that loses its own pages
/// if its `probe` failed, and else was waiting for the pending ones alone.
///
/// Last, each of these items is settled ([`settle`]).
pub fn sweep(tx: &Transaction<'_>) -> Result<Swept, db::Error> {
    let processing = items(tx, PROCESSING)?;
    let with_pending = items(tx, WITH_PENDING)?;
    let mut swept = Swept::default();
    for &item in &with_pending {
        sweep_pending(tx, item, &mut swept)?;
    }
    for &item in &processing {
        // Gone when the last of its pending pages was refused above.
        if super::state(tx, item, SEES_ALL)?.is_none() || chain_pending(tx, item, None)? {
            continue;
        }
        if failed(tx, item, None, MakeThumbnails::KIND)?.is_some() {
            continue;
        }
        let probe_failed = failed(tx, item, None, Probe::KIND)?.is_some();
        if !probe_failed && let Some(device) = failed(tx, item, None, Convert::KIND)? {
            let unconverted: Vec<_> = convert::unconverted(tx, item, None)?
                .into_iter()
                .map(|page| (page, RefusalReason::NotConvertible))
                .collect();
            if refuse_pages(tx, item, &unconverted)?.is_some_and(|refused| refused.item.is_some()) {
                swept.refused += 1;
            } else if awaits_thumbnails(tx, item, None)? {
                jobs::enqueue(
                    tx,
                    &MakeThumbnails {
                        item,
                        device,
                        added: None,
                    },
                )?;
                swept.continued += 1;
            }
        } else if !with_pending.contains(&item) {
            if refuse(tx, item, RefusalReason::NotConvertible)?.is_some() {
                swept.refused += 1;
            }
        } else if probe_failed
            && refuse_chain(tx, item, None, RefusalReason::NotConvertible)?
                .is_some_and(|refused| refused.item.is_some())
        {
            swept.refused += 1;
        }
    }
    for &item in &processing {
        if !settle(tx, item, None)?.is_empty() {
            swept.ready += 1;
        }
    }
    for &item in with_pending.difference(&processing) {
        settle(tx, item, None)?;
    }
    Ok(swept)
}

/// The part of [`sweep`] for the pending pages of `item`.
fn sweep_pending(tx: &Transaction<'_>, item: ItemId, swept: &mut Swept) -> Result<(), db::Error> {
    for page in pending_pages(tx, item)? {
        let added = Some(page.id);
        if chain_pending(tx, item, added)?
            || failed(tx, item, added, MakeThumbnails::KIND)?.is_some()
        {
            continue;
        }
        let convert_failed = failed(tx, item, added, Convert::KIND)?;
        if failed(tx, item, added, Probe::KIND)?.is_some()
            || (convert_failed.is_some() && !convert::unconverted(tx, item, added)?.is_empty())
        {
            match refuse_chain(tx, item, added, RefusalReason::NotConvertible)? {
                Some(refused) if refused.item.is_some() => swept.refused += 1,
                _ => swept.pages_refused += 1,
            }
        } else if let Some(device) = convert_failed {
            jobs::enqueue(
                tx,
                &MakeThumbnails {
                    item,
                    device,
                    added,
                },
            )?;
        }
    }
    Ok(())
}

/// The items whose IDs `sql` reads.
fn items(connection: &Connection, sql: &str) -> Result<BTreeSet<ItemId>, db::Error> {
    connection
        .prepare(sql)?
        .query_map([], |row| row.get(0).map(ItemId::from_bytes))?
        .collect()
}

/// The device that a failed job of `kind` for `item`, its own or of the page `added`, names,
/// if there is such a job.
fn failed(
    connection: &Connection,
    item: ItemId,
    added: Option<i64>,
    kind: &str,
) -> Result<Option<Option<i64>>, db::Error> {
    connection
        .prepare_cached(FAILED)?
        .query_row((item.to_string(), kind, added), |row| row.get(0))
        .optional()
}

/// Whether a `probe`, `convert` or `thumbnails` job of `item`, its own or of a page added to
/// it, is queued or running. A payload names the item as its ID's text.
fn pending(connection: &Connection, item: ItemId) -> Result<bool, db::Error> {
    let mut statement = connection.prepare_cached(PENDING)?;
    statement.exists((
        item.to_string(),
        Probe::KIND,
        Convert::KIND,
        MakeThumbnails::KIND,
    ))
}

/// The same of the page `added` alone, or of the item's own jobs when that is `None`.
fn chain_pending(
    connection: &Connection,
    item: ItemId,
    added: Option<i64>,
) -> Result<bool, db::Error> {
    let mut statement = connection.prepare_cached(PENDING_IN_CHAIN)?;
    statement.exists((
        item.to_string(),
        Probe::KIND,
        Convert::KIND,
        MakeThumbnails::KIND,
        added,
    ))
}

#[cfg(test)]
mod tests {
    use hoard_api::{Kind, Place};
    use rusqlite::params;

    use super::*;
    use crate::accounts::new_database;
    use crate::blobs::{self, BlobId};
    use crate::events::{Notice, PageRefusal, Refusal};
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
    fn end(connection: &mut Connection, kind: &str, item: ItemId, failed: bool) -> Vec<Notice> {
        end_of(connection, kind, item, None, failed)
    }

    /// The same of the page `added`'s job, or of the item's own.
    fn end_of(
        connection: &mut Connection,
        kind: &str,
        item: ItemId,
        added: Option<i64>,
        failed: bool,
    ) -> Vec<Notice> {
        let tx = connection.transaction().unwrap();
        let (id, payload): (i64, String) = tx
            .query_row(
                "SELECT id, payload FROM jobs WHERE kind = ?1 AND state = 'queued' \
                 AND json_extract(payload, '$.item') = ?2 \
                 AND json_extract(payload, '$.added') IS ?3",
                params![kind, item.to_string(), added],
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
        assert_eq!(end(&mut connection, Probe::KIND, item, false), []);
        assert_eq!(queued(&connection, item), [Convert::KIND, Convert::KIND]);
        convert_done(&connection, item, 0);
        assert_eq!(end(&mut connection, Convert::KIND, item, false), []);
        assert_eq!(queued(&connection, item), [Convert::KIND]);
        assert!(processing(&connection, item));
        convert_done(&connection, item, 1);
        assert_eq!(end(&mut connection, Convert::KIND, item, false), []);
        assert_eq!(queued(&connection, item), [MakeThumbnails::KIND]);
        assert!(processing(&connection, item));
        assert!(!end(&mut connection, MakeThumbnails::KIND, item, false).is_empty());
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

    /// The refusal of `page` by itself, as committed by device 5.
    fn page_refused(item: ItemId, page: i64) -> Notice {
        Notice::PageRefused(PageRefusal {
            item,
            page,
            reason: RefusalReason::NotConvertible,
            device: Some(5),
            hidden: false,
        })
    }

    /// The item's pages with their positions.
    fn pages(connection: &Connection, item: ItemId) -> Vec<(i64, i64)> {
        connection
            .prepare("SELECT id, position FROM pages WHERE item_id = ?1 ORDER BY position")
            .unwrap()
            .query_map([item.as_bytes().as_slice()], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    /// Fails the item's oldest queued `convert` as the runner does at recovery, which ends
    /// nothing.
    fn convert_failed_by_the_runner(connection: &Connection, item: ItemId) {
        let failed = connection
            .execute(
                "UPDATE jobs SET state = 'failed', failed_at = 0 WHERE id = \
                 (SELECT min(id) FROM jobs WHERE kind = ?1 AND state = 'queued' \
                  AND json_extract(payload, '$.item') = ?2)",
                params![Convert::KIND, item.to_string()],
            )
            .unwrap();
        assert_eq!(failed, 1);
    }

    #[test]
    fn a_page_left_unconverted_when_the_last_convert_ends_is_refused_by_itself() {
        let mut connection = new_database();
        let item = committed_pages(&mut connection, 1, 2, true);
        end(&mut connection, Probe::KIND, item, false);
        let ids = items::page_ids(&connection, item).unwrap();
        convert_failed_by_the_runner(&connection, item);
        convert_done(&connection, item, 1);
        assert_eq!(
            end(&mut connection, Convert::KIND, item, false),
            [page_refused(item, ids[0])]
        );
        assert_eq!(pages(&connection, item), [(ids[1], 0)]);
        assert_eq!(queued(&connection, item), [MakeThumbnails::KIND]);
        assert!(!end(&mut connection, MakeThumbnails::KIND, item, false).is_empty());
        assert!(!processing(&connection, item));
    }

    #[test]
    fn a_convert_failed_for_good_refuses_its_page_whether_it_ends_first_or_last() {
        let mut connection = new_database();
        // The first of three pages fails first, the others following.
        let item = committed_pages(&mut connection, 1, 3, true);
        end(&mut connection, Probe::KIND, item, false);
        let ids = items::page_ids(&connection, item).unwrap();
        assert_eq!(
            end(&mut connection, Convert::KIND, item, true),
            [page_refused(item, ids[0])]
        );
        assert_eq!(pages(&connection, item), [(ids[1], 0), (ids[2], 1)]);
        assert_eq!(queued(&connection, item), [Convert::KIND, Convert::KIND]);
        convert_done(&connection, item, 0);
        assert_eq!(end(&mut connection, Convert::KIND, item, false), []);
        // The last fails too: it goes, and the item goes on with the one left.
        assert_eq!(
            end(&mut connection, Convert::KIND, item, true),
            [page_refused(item, ids[2])]
        );
        assert_eq!(pages(&connection, item), [(ids[1], 0)]);
        assert_eq!(queued(&connection, item), [MakeThumbnails::KIND]);
        assert!(processing(&connection, item));
    }

    #[test]
    fn a_convert_that_failed_once_its_page_was_converted_refuses_nothing() {
        let mut connection = new_database();
        let item = committed_pages(&mut connection, 1, 1, true);
        end(&mut connection, Probe::KIND, item, false);
        convert_done(&connection, item, 0);
        assert_eq!(end(&mut connection, Convert::KIND, item, true), []);
        assert_eq!(queued(&connection, item), [MakeThumbnails::KIND]);
    }

    #[test]
    fn the_sweep_goes_on_without_the_pages_whose_convert_the_runner_failed() {
        let mut connection = new_database();
        let item = committed_pages(&mut connection, 1, 2, true);
        end(&mut connection, Probe::KIND, item, false);
        let ids = items::page_ids(&connection, item).unwrap();
        convert_done(&connection, item, 0);
        end(&mut connection, Convert::KIND, item, false);
        convert_failed_by_the_runner(&connection, item);
        let tx = connection.transaction().unwrap();
        let continued = Swept {
            continued: 1,
            ..Swept::default()
        };
        assert_eq!(sweep(&tx).unwrap(), continued);
        // The thumbnails are queued now, so a second sweep leaves the item alone.
        assert_eq!(sweep(&tx).unwrap(), Swept::default());
        tx.commit().unwrap();
        assert_eq!(pages(&connection, item), [(ids[0], 0)]);
        assert!(processing(&connection, item));
        // Its ready notice names the device that committed the item.
        let notices = end(&mut connection, MakeThumbnails::KIND, item, false);
        assert!(
            matches!(&notices[..], [Notice::Items(change)] if change.device == Some(5)),
            "{notices:?}"
        );
    }

    #[test]
    fn the_sweep_goes_on_with_an_item_whose_pages_are_all_converted() {
        let mut connection = new_database();
        let item = committed_pages(&mut connection, 1, 1, true);
        end(&mut connection, Probe::KIND, item, false);
        // Cut off at its last attempt between its conversion and its ending.
        convert_done(&connection, item, 0);
        convert_failed_by_the_runner(&connection, item);
        let tx = connection.transaction().unwrap();
        assert_eq!(sweep(&tx).unwrap().continued, 1);
        tx.commit().unwrap();
        assert_eq!(queued(&connection, item), [MakeThumbnails::KIND]);
    }

    #[test]
    fn an_item_in_the_set_gets_its_thumbnails_from_the_probe() {
        let mut connection = new_database();
        let item = committed_pages(&mut connection, 1, 2, false);
        end(&mut connection, Probe::KIND, item, false);
        assert_eq!(queued(&connection, item), [MakeThumbnails::KIND]);
    }

    #[test]
    fn a_convert_failed_for_good_refuses_the_item_of_its_only_page() {
        let mut connection = new_database();
        let item = committed_pages(&mut connection, 1, 1, true);
        end(&mut connection, Probe::KIND, item, false);
        assert_eq!(
            end(&mut connection, Convert::KIND, item, true),
            [Notice::Refused(Refusal {
                item,
                reason: RefusalReason::NotConvertible,
                device: Some(5),
                hidden: false,
            })]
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
                refused: 1,
                ..Swept::default()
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
        assert_eq!(end(&mut connection, Probe::KIND, item, false), []);
        assert!(processing(&connection, item));
        assert_eq!(queued(&connection, item), [MakeThumbnails::KIND]);
        assert_eq!(
            end(&mut connection, MakeThumbnails::KIND, item, false),
            [Notice::Items(ItemsChange {
                items: vec![item],
                many: false,
                places: vec![Place::All, Place::Inbox],
                device: Some(5),
                hidden: false,
            })]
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
            [Notice::Items(ItemsChange {
                items: vec![item],
                many: false,
                places: vec![Place::All],
                device: Some(5),
                hidden: true,
            })]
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
            [Notice::Refused(Refusal {
                item,
                reason: RefusalReason::NotConvertible,
                device: Some(5),
                hidden: true,
            })]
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
        assert_eq!(end(&mut connection, Probe::KIND, item, true), []);
        assert!(!gone(&connection, item));
        assert!(queued(&connection, item).is_empty());
    }

    #[test]
    fn a_thumbnails_job_failed_for_good_has_ended_and_makes_its_item_ready() {
        let mut connection = new_database();
        let item = committed(&mut connection, 1);
        end(&mut connection, Probe::KIND, item, false);
        assert!(!end(&mut connection, MakeThumbnails::KIND, item, true).is_empty());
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
        assert_eq!(end(&mut connection, Probe::KIND, item, false), []);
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
        assert_eq!(end(&mut connection, Probe::KIND, item, false), []);
        assert!(queued(&connection, item).is_empty());
    }

    #[test]
    fn another_items_jobs_are_not_in_the_way() {
        let mut connection = new_database();
        let item = committed(&mut connection, 1);
        let other = committed(&mut connection, 2);
        end(&mut connection, Probe::KIND, item, false);
        assert!(!end(&mut connection, MakeThumbnails::KIND, item, false).is_empty());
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
        assert_eq!(end(&mut connection, Probe::KIND, item, false), []);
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
        let in_chain = plan(
            &connection,
            PENDING_IN_CHAIN,
            ("x", Probe::KIND, Convert::KIND, MakeThumbnails::KIND, 1),
        );
        assert!(in_chain.contains("jobs_pending_by_item"), "{in_chain}");
        assert!(!in_chain.contains("SCAN"), "{in_chain}");
        let converting = plan(&connection, PENDING_OF_KIND, ("x", Convert::KIND, 1));
        assert!(converting.contains("jobs_pending_by_item"), "{converting}");
        assert!(!converting.contains("SCAN"), "{converting}");
        let awaits = plan(
            &connection,
            AWAITS,
            (&[0u8; 16][..], "x", MakeThumbnails::KIND, 1),
        );
        assert!(awaits.contains("jobs_pending_by_item"), "{awaits}");
        assert!(!awaits.contains("SCAN"), "{awaits}");
        let processing = plan(&connection, PROCESSING, []);
        assert!(processing.contains("items_processing"), "{processing}");
        let pending_pages = plan(&connection, PENDING_PAGES, [&[0u8; 16][..]]);
        assert!(!pending_pages.contains("SCAN"), "{pending_pages}");
        let with_pending = plan(&connection, WITH_PENDING, []);
        assert!(with_pending.contains("pages_pending"), "{with_pending}");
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
                refused: 1,
                ..Swept::default()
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

    // Pages added to an item that exists.

    /// A ready item of one page, its changed date far in the past.
    fn ready_item(connection: &mut Connection, seed: u8) -> ItemId {
        let item = committed(connection, seed);
        end(connection, Probe::KIND, item, false);
        end(connection, MakeThumbnails::KIND, item, false);
        age(connection, item);
        item
    }

    fn age(connection: &Connection, item: ItemId) {
        connection
            .execute(
                "UPDATE items SET changed_at = 5, changed_by = NULL WHERE id = ?1",
                [item.as_bytes().as_slice()],
            )
            .unwrap();
    }

    fn changed(connection: &Connection, item: ItemId) -> (i64, Option<i64>) {
        connection
            .query_row(
                "SELECT changed_at, changed_by FROM items WHERE id = ?1",
                [item.as_bytes().as_slice()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
    }

    /// Adds a pending page for each seed, as a request of user 1's with `device` does; each
    /// has its `probe` queued.
    fn added(connection: &mut Connection, item: ItemId, seeds: &[u8], device: i64) -> Vec<i64> {
        let tx = connection.transaction().unwrap();
        let addition = ingest::Addition {
            item,
            pages: seeds
                .iter()
                .map(|seed| NewVersion {
                    blob: blobs::Stored {
                        id: BlobId::of(&[*seed]),
                        size: 1,
                    },
                    file_name: None,
                    media_type: None,
                    kind: Kind::Image,
                })
                .collect(),
            uploads: &[],
            time_zone: None,
            device: Some(device),
        };
        let actor = items::Actor {
            user: 1,
            ..SEES_ALL
        };
        let pages = ingest::add_pages(&tx, addition, actor, true).unwrap();
        tx.commit().unwrap();
        pages
    }

    /// Ends the whole chain of an added page whose file is in the set; what its last job's
    /// ending announced.
    fn judged(connection: &mut Connection, item: ItemId, page: i64) -> Vec<Notice> {
        assert_eq!(end_of(connection, Probe::KIND, item, Some(page), false), []);
        end_of(connection, MakeThumbnails::KIND, item, Some(page), false)
    }

    /// The IDs of the item's pages that are not pending, as the item is read.
    fn own(connection: &Connection, item: ItemId) -> Vec<i64> {
        let item = items::find(connection, item, SEES_ALL).unwrap().unwrap();
        assert_eq!(item.page_count as usize, item.pages.len());
        item.pages.iter().map(|page| page.id).collect()
    }

    fn joined(item: ItemId, device: Option<i64>) -> Notice {
        Notice::Items(ItemsChange {
            items: vec![item],
            many: false,
            places: vec![Place::All, Place::Inbox],
            device,
            hidden: false,
        })
    }

    fn page_refused_of(item: ItemId, page: i64, device: i64) -> Notice {
        Notice::PageRefused(PageRefusal {
            item,
            page,
            reason: RefusalReason::NotConvertible,
            device: Some(device),
            hidden: false,
        })
    }

    /// Marks the page's file as its probe does one outside the set.
    fn convertible(connection: &Connection, page: i64) {
        connection
            .execute(
                "UPDATE versions SET convertible = 1 WHERE page_id = ?1",
                [page],
            )
            .unwrap();
    }

    fn sweep_now(connection: &mut Connection) -> Swept {
        let tx = connection.transaction().unwrap();
        let swept = sweep(&tx).unwrap();
        tx.commit().unwrap();
        swept
    }

    /// Fails the queued jobs of one added page, or the item's own, as the runner does itself.
    fn chain_failed_by_the_runner(connection: &Connection, item: ItemId, added: Option<i64>) {
        let failed = connection
            .execute(
                "UPDATE jobs SET state = 'failed', failed_at = 0 \
                 WHERE state = 'queued' AND json_extract(payload, '$.item') = ?1 \
                   AND json_extract(payload, '$.added') IS ?2",
                params![item.to_string(), added],
            )
            .unwrap();
        assert_eq!(failed, 1);
    }

    #[test]
    fn an_added_page_joins_when_its_last_job_ends_and_changes_the_item() {
        let mut connection = new_database();
        let item = ready_item(&mut connection, 1);
        let first = own(&connection, item);
        let page = added(&mut connection, item, &[2], 6)[0];
        assert_eq!(own(&connection, item), first);
        assert_eq!(pages(&connection, item), [(first[0], 0), (page, 1)]);
        assert_eq!(
            end_of(&mut connection, Probe::KIND, item, Some(page), false),
            []
        );
        assert_eq!(own(&connection, item), first);
        assert_eq!(changed(&connection, item), (5, None));
        assert_eq!(
            end_of(
                &mut connection,
                MakeThumbnails::KIND,
                item,
                Some(page),
                false
            ),
            [joined(item, Some(6))]
        );
        assert_eq!(own(&connection, item), [first[0], page]);
        let (at, by) = changed(&connection, item);
        assert!(at > 5);
        assert_eq!(by, Some(1));
        let cleared: bool = connection
            .query_row(
                "SELECT pending_by IS NULL AND pending_device IS NULL FROM pages WHERE id = ?1",
                [page],
                |row| row.get(0),
            )
            .unwrap();
        assert!(cleared);
    }

    #[test]
    fn a_later_page_waits_for_the_earlier_and_both_join_in_the_order_given() {
        let mut connection = new_database();
        let item = ready_item(&mut connection, 1);
        let first = own(&connection, item)[0];
        let slow = added(&mut connection, item, &[2], 6)[0];
        let quick = added(&mut connection, item, &[3], 7)[0];
        assert_eq!(judged(&mut connection, item, quick), []);
        assert_eq!(own(&connection, item), [first]);
        assert_eq!(changed(&connection, item), (5, None));
        // Two devices added them, so each is told of its own.
        assert_eq!(
            judged(&mut connection, item, slow),
            [joined(item, Some(6)), joined(item, Some(7))]
        );
        assert_eq!(own(&connection, item), [first, slow, quick]);

        // The earlier first: each joins as it ends. Of one device, one notice for both.
        let more = added(&mut connection, item, &[4, 5, 6], 6);
        assert_eq!(
            judged(&mut connection, item, more[0]),
            [joined(item, Some(6))]
        );
        assert_eq!(own(&connection, item), [first, slow, quick, more[0]]);
        assert_eq!(judged(&mut connection, item, more[2]), []);
        assert_eq!(
            judged(&mut connection, item, more[1]),
            [joined(item, Some(6))]
        );
        assert_eq!(own(&connection, item)[3..], more);
    }

    #[test]
    fn a_refused_added_page_goes_alone_and_the_ones_after_it_still_join() {
        let mut connection = new_database();
        let item = ready_item(&mut connection, 1);
        let first = own(&connection, item)[0];
        let ids = added(&mut connection, item, &[2, 3], 6);
        // Alone, it leaves the item as it was.
        let alone = added(&mut connection, item, &[4], 7)[0];
        assert_eq!(
            end_of(&mut connection, Probe::KIND, item, Some(alone), true),
            [page_refused_of(item, alone, 7)]
        );
        assert_eq!(judged(&mut connection, item, ids[1]), []);
        assert_eq!(changed(&connection, item), (5, None));
        // The first refused, the one that waited for it joins in the same write.
        assert_eq!(
            end_of(&mut connection, Probe::KIND, item, Some(ids[0]), true),
            [page_refused_of(item, ids[0], 6), joined(item, Some(6))]
        );
        assert_eq!(pages(&connection, item), [(first, 0), (ids[1], 1)]);
        assert_eq!(own(&connection, item), [first, ids[1]]);
        assert!(queued(&connection, item).is_empty());
        let blobs: i64 = connection
            .query_row("SELECT count(*) FROM blobs", [], |row| row.get(0))
            .unwrap();
        assert_eq!(blobs, 2);
    }

    #[test]
    fn an_added_page_outside_the_set_is_converted_or_refused() {
        let mut connection = new_database();
        let item = ready_item(&mut connection, 1);
        let ids = added(&mut connection, item, &[2, 3], 6);
        for page in &ids {
            convertible(&connection, *page);
            end_of(&mut connection, Probe::KIND, item, Some(*page), false);
        }
        assert_eq!(queued(&connection, item), [Convert::KIND, Convert::KIND]);
        convert_done(&connection, item, 1);
        end_of(&mut connection, Convert::KIND, item, Some(ids[0]), false);
        assert_eq!(
            queued(&connection, item),
            [Convert::KIND, MakeThumbnails::KIND]
        );
        assert_eq!(
            end_of(&mut connection, Convert::KIND, item, Some(ids[1]), true),
            [page_refused_of(item, ids[1], 6)]
        );
        // Failing to make its thumbnails does not keep a page out.
        assert_eq!(
            end_of(
                &mut connection,
                MakeThumbnails::KIND,
                item,
                Some(ids[0]),
                true
            ),
            [joined(item, Some(6))]
        );
        assert_eq!(own(&connection, item)[1..], ids[..1]);
    }

    #[test]
    fn a_processing_item_waits_for_its_added_pages_whichever_ends_first() {
        for added_first in [true, false] {
            let mut connection = new_database();
            let item = committed(&mut connection, 1);
            let first = own(&connection, item)[0];
            let ids = added(&mut connection, item, &[2, 3], 6);
            age(&connection, item);
            let finish = |connection: &mut Connection| {
                let mut notices = end(connection, Probe::KIND, item, false);
                notices.extend(end(connection, MakeThumbnails::KIND, item, false));
                notices
            };
            if !added_first {
                assert_eq!(finish(&mut connection), []);
            }
            assert_eq!(judged(&mut connection, item, ids[0]), []);
            // Not the item's yet, though nothing is before it.
            assert_eq!(own(&connection, item), [first]);
            let notices = judged(&mut connection, item, ids[1]);
            let notices = if added_first {
                assert_eq!(notices, []);
                assert!(processing(&connection, item));
                finish(&mut connection)
            } else {
                notices
            };
            let last = if added_first { 5 } else { 6 };
            assert_eq!(notices, [joined(item, Some(last))]);
            assert!(!processing(&connection, item));
            assert_eq!(own(&connection, item), [first, ids[0], ids[1]]);
            // Becoming ready is not an edit.
            assert_eq!(changed(&connection, item), (5, None));
        }
    }

    #[test]
    fn an_item_whose_own_files_are_refused_is_made_of_the_added_page() {
        for added_first in [true, false] {
            let mut connection = new_database();
            let item = committed(&mut connection, 1);
            let first = own(&connection, item)[0];
            let page = added(&mut connection, item, &[2], 6)[0];
            if added_first {
                assert_eq!(judged(&mut connection, item, page), []);
                assert_eq!(
                    end(&mut connection, Probe::KIND, item, true),
                    [page_refused(item, first), joined(item, Some(5))]
                );
            } else {
                assert_eq!(
                    end(&mut connection, Probe::KIND, item, true),
                    [page_refused(item, first)]
                );
                assert!(processing(&connection, item));
                // No thumbnails for an item with no page of its own left.
                assert_eq!(queued(&connection, item), [Probe::KIND]);
                assert_eq!(judged(&mut connection, item, page), [joined(item, Some(6))]);
            }
            assert_eq!(pages(&connection, item), [(page, 0)]);
            assert_eq!(own(&connection, item), [page]);
            assert!(!processing(&connection, item));
        }
    }

    #[test]
    fn an_item_none_of_whose_files_is_fine_is_refused_once() {
        for added_first in [true, false] {
            let mut connection = new_database();
            let item = committed(&mut connection, 1);
            let first = own(&connection, item)[0];
            let page = added(&mut connection, item, &[2], 6)[0];
            let chains = if added_first {
                [(Some(page), page, 6), (None, first, 5)]
            } else {
                [(None, first, 5), (Some(page), page, 6)]
            };
            let (chain, refused, device) = chains[0];
            assert_eq!(
                end_of(&mut connection, Probe::KIND, item, chain, true),
                [page_refused_of(item, refused, device)]
            );
            let (chain, _, device) = chains[1];
            assert_eq!(
                end_of(&mut connection, Probe::KIND, item, chain, true),
                [Notice::Refused(Refusal {
                    item,
                    reason: RefusalReason::NotConvertible,
                    device: Some(device),
                    hidden: false,
                })]
            );
            assert!(gone(&connection, item));
        }
    }

    #[test]
    fn an_items_own_conversion_does_not_wait_for_an_added_pages() {
        let mut connection = new_database();
        let item = committed_pages(&mut connection, 1, 1, true);
        let page = added(&mut connection, item, &[2], 6)[0];
        convertible(&connection, page);
        end_of(&mut connection, Probe::KIND, item, Some(page), false);
        assert_eq!(queued(&connection, item), [Probe::KIND, Convert::KIND]);
        end(&mut connection, Probe::KIND, item, false);
        assert_eq!(queued(&connection, item), [Convert::KIND, Convert::KIND]);
        convert_done(&connection, item, 0);
        end(&mut connection, Convert::KIND, item, false);
        // The added page, still unconverted, is neither refused nor in the way.
        assert_eq!(
            queued(&connection, item),
            [Convert::KIND, MakeThumbnails::KIND]
        );
        assert_eq!(pages(&connection, item).len(), 2);
    }

    #[test]
    fn an_item_purged_takes_its_pending_pages_and_their_jobs_find_nothing() {
        let mut connection = new_database();
        let item = ready_item(&mut connection, 1);
        let page = added(&mut connection, item, &[2], 6)[0];
        let tx = connection.transaction().unwrap();
        let removed = crate::purge::delete_items(&tx, &[item]).unwrap();
        tx.commit().unwrap();
        assert_eq!(removed.len(), 2);
        assert!(removed.contains(&BlobId::of(&[2])));
        assert_eq!(
            end_of(&mut connection, Probe::KIND, item, Some(page), false),
            []
        );
        assert!(queued(&connection, item).is_empty());
    }

    #[test]
    fn the_sweep_refuses_or_joins_the_added_pages_whose_jobs_the_runner_failed() {
        let mut connection = new_database();
        let item = ready_item(&mut connection, 1);
        let first = own(&connection, item)[0];
        let ids = added(&mut connection, item, &[2, 3, 4, 5, 6], 6);
        let [probe, convert, converted, thumbnails, waiting] = ids[..] else {
            panic!("five pages");
        };
        for page in [convert, converted] {
            convertible(&connection, page);
        }
        for page in [convert, converted, thumbnails] {
            end_of(&mut connection, Probe::KIND, item, Some(page), false);
        }
        convert_done(&connection, item, 3);
        for page in [probe, convert, converted, thumbnails] {
            chain_failed_by_the_runner(&connection, item, Some(page));
        }
        let refused = Swept {
            pages_refused: 2,
            ..Swept::default()
        };
        assert_eq!(sweep_now(&mut connection), refused);
        // The converted one goes on to its thumbnails, and the others wait for it.
        assert_eq!(
            queued(&connection, item),
            [Probe::KIND, MakeThumbnails::KIND]
        );
        assert_eq!(own(&connection, item), [first]);
        assert_eq!(changed(&connection, item), (5, None));
        for page in [probe, convert] {
            assert_eq!(
                super::super::refuse::page_state(&connection, item, page, SEES_ALL, true).unwrap(),
                Some(Err(RefusalReason::NotConvertible))
            );
        }
        // Its thumbnails failed by the runner too, a second sweep joins both.
        chain_failed_by_the_runner(&connection, item, Some(converted));
        assert_eq!(sweep_now(&mut connection), Swept::default());
        assert_eq!(own(&connection, item), [first, converted, thumbnails]);
        assert!(changed(&connection, item).0 > 5);
        assert_eq!(
            judged(&mut connection, item, waiting),
            [joined(item, Some(6))]
        );
        assert_eq!(
            pages(&connection, item),
            [(first, 0), (converted, 1), (thumbnails, 2), (waiting, 3)]
        );
    }

    #[test]
    fn the_sweep_ends_an_item_that_waited_for_an_added_page_alone() {
        let mut connection = new_database();
        let item = committed(&mut connection, 1);
        let first = own(&connection, item)[0];
        let page = added(&mut connection, item, &[2], 6)[0];
        end(&mut connection, Probe::KIND, item, false);
        end(&mut connection, MakeThumbnails::KIND, item, false);
        // While the page's job goes on, the item is left alone.
        assert_eq!(sweep_now(&mut connection), Swept::default());
        assert!(processing(&connection, item));
        chain_failed_by_the_runner(&connection, item, Some(page));
        assert_eq!(
            sweep_now(&mut connection),
            Swept {
                ready: 1,
                pages_refused: 1,
                ..Swept::default()
            }
        );
        assert!(!processing(&connection, item));
        assert_eq!(own(&connection, item), [first]);
    }

    #[test]
    fn the_sweep_judges_an_items_own_pages_though_an_added_page_has_a_job() {
        let mut connection = new_database();
        let item = committed(&mut connection, 1);
        let page = added(&mut connection, item, &[2], 6)[0];
        chain_failed_by_the_runner(&connection, item, None);
        assert_eq!(sweep_now(&mut connection), Swept::default());
        assert_eq!(pages(&connection, item), [(page, 0)]);
        assert!(processing(&connection, item));
        assert_eq!(judged(&mut connection, item, page), [joined(item, Some(6))]);
        assert_eq!(own(&connection, item), [page]);

        // Neither left: the item goes whole, once.
        let item = committed(&mut connection, 3);
        let page = added(&mut connection, item, &[4], 6)[0];
        chain_failed_by_the_runner(&connection, item, None);
        chain_failed_by_the_runner(&connection, item, Some(page));
        assert_eq!(
            sweep_now(&mut connection),
            Swept {
                refused: 1,
                pages_refused: 1,
                ..Swept::default()
            }
        );
        assert!(gone(&connection, item));
    }

    #[test]
    fn an_added_page_joins_an_item_in_the_trash_and_once_its_adder_is_gone() {
        let mut connection = new_database();
        let item = ready_item(&mut connection, 1);
        let page = added(&mut connection, item, &[2], 6)[0];
        connection
            .execute(
                "UPDATE items SET trashed_at = 1, sensitive = 1 WHERE id = ?1",
                [item.as_bytes().as_slice()],
            )
            .unwrap();
        connection
            .execute("UPDATE pages SET pending_by = NULL", [])
            .unwrap();
        assert_eq!(
            judged(&mut connection, item, page),
            [Notice::Items(ItemsChange {
                items: vec![item],
                many: false,
                places: vec![Place::Trash],
                device: Some(6),
                hidden: true,
            })]
        );
        assert_eq!(changed(&connection, item).1, None);
        assert_eq!(own(&connection, item).len(), 2);
    }
}
