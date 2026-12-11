//! An item becomes ready once its `probe` and `thumbnails` jobs have both ended
//! (docs/design/server.md, "Items"; decision 0057).
//!
//! Each of the two jobs calls [`end_job`] in the write that ends it, after its own row is
//! written. Writes are one at a time, so whichever ends second sees the other ended, and
//! [`super::make_ready`]'s guard on `processing` makes exactly one notice.

use hoard_api::ItemId;
use rusqlite::{Connection, Transaction};

use crate::db;
use crate::events::ItemsChange;
use crate::jobs::Job;
use crate::probe::Probe;
use crate::thumbnails::MakeThumbnails;

/// Whether a job of either kind (`?2`, `?3`) for the item `?1` is queued or running.
const PENDING: &str = "SELECT 1 FROM jobs \
     WHERE kind IN (?2, ?3) AND state IN ('queued', 'running') \
       AND json_extract(payload, '$.item') = ?1";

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
        .prepare("SELECT id FROM items WHERE processing = 1")?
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
