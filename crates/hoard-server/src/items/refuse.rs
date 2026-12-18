//! Refusing a processing item whose file Hoard does not take (docs/design/server.md,
//! "Refusing"; decision 0071): the item is deleted as `purge` deletes one, with the
//! `blobs` rows nothing else names, and a `refused_items` row keeps the reason for 30
//! days, so that a device that missed the notice reads it from the item.

use hoard_api::ItemId;
pub use hoard_api::RefusalReason;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::Actor;
use crate::accounts::now;
use crate::blobs::{BlobId, HELD_FOR};
use crate::db;
use crate::purge;

/// What a refusal deleted.
#[derive(Debug, PartialEq, Eq)]
pub struct Refused {
    /// The blobs whose rows went with the item, which nothing else names: their files
    /// and thumbnails are to be removed under the store's `Removal`, or left to
    /// reconcile.
    pub removed: Vec<BlobId>,
    /// Whether the item was sensitive, which hides its notice from those who do not see
    /// sensitive items.
    pub sensitive: bool,
}

/// Deletes `item` when it is still processing, with everything that belongs to it and the
/// rows of the blobs nothing else names, and keeps its refusal for `reason`. `None` when
/// the item is gone or ready: a ready item is never refused.
pub fn refuse(
    tx: &Transaction<'_>,
    item: ItemId,
    reason: RefusalReason,
) -> Result<Option<Refused>, db::Error> {
    let key = item.as_bytes().as_slice();
    let found: Option<(bool, bool, bool)> = tx
        .query_row(
            "SELECT processing, sensitive, trashed_at IS NOT NULL FROM items WHERE id = ?1",
            [key],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((true, sensitive, trashed)) = found else {
        return Ok(None);
    };
    let removed = purge::delete_items(tx, &[item])?;
    tx.execute(
        "INSERT OR REPLACE INTO refused_items (item_id, reason, sensitive, trashed, refused_at) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![key, reason_column(reason), sensitive, trashed, now()],
    )?;
    Ok(Some(Refused { removed, sensitive }))
}

/// Why `item` was refused, when it was and `actor`, who may triage when `triages`, could
/// have seen it, as reading the item decides: a sensitive one only to those who see
/// sensitive items, a trashed one only to those who may triage. `None` for an item never
/// refused, or refused more than [`HELD_FOR`] ago, pruned or not yet.
pub fn refused(
    connection: &Connection,
    item: ItemId,
    actor: Actor,
    triages: bool,
) -> Result<Option<RefusalReason>, db::Error> {
    let since = now().saturating_sub(i64::try_from(HELD_FOR.as_millis()).unwrap_or(i64::MAX));
    let found: Option<(String, bool, bool)> = connection
        .query_row(
            "SELECT reason, sensitive, trashed FROM refused_items \
             WHERE item_id = ?1 AND refused_at >= ?2",
            params![item.as_bytes().as_slice(), since],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    Ok(found
        .filter(|(_, sensitive, trashed)| {
            (!sensitive || actor.sees_sensitive) && (!trashed || triages)
        })
        .map(|(reason, ..)| match reason.as_str() {
            "not_media" => RefusalReason::NotMedia,
            "not_convertible" => RefusalReason::NotConvertible,
            _ => RefusalReason::Unknown,
        }))
}

/// Deletes the refusals kept from before `before` (milliseconds since the Unix epoch);
/// answers how many.
pub fn prune(tx: &Transaction<'_>, before: i64) -> Result<usize, db::Error> {
    tx.execute("DELETE FROM refused_items WHERE refused_at < ?1", [before])
}

/// The column's text for `reason`; an unknown reason is kept as not convertible, since
/// the library could do nothing with the file.
fn reason_column(reason: RefusalReason) -> &'static str {
    match reason {
        RefusalReason::NotMedia => "not_media",
        RefusalReason::NotConvertible | RefusalReason::Unknown => "not_convertible",
    }
}

#[cfg(test)]
mod tests {
    use hoard_api::{AttachmentRole, Kind};
    use rusqlite::Connection;

    use super::*;
    use crate::accounts::new_database;
    use crate::blobs::Stored;
    use crate::items::Actor;
    use crate::items::{self, NewAttachment, NewItem, NewVersion};

    fn stored(seed: &str) -> Stored {
        Stored {
            id: BlobId::of(seed.as_bytes()),
            size: seed.len() as u64,
        }
    }

    /// A processing item of these pages and attachments, as a commit leaves it.
    fn add(tx: &Transaction, pages: &[&str], attachments: &[&str]) -> ItemId {
        items::create(
            tx,
            &NewItem {
                pages: pages
                    .iter()
                    .map(|seed| NewVersion {
                        blob: stored(seed),
                        file_name: None,
                        media_type: None,
                        kind: Kind::Image,
                    })
                    .collect(),
                attachments: attachments
                    .iter()
                    .map(|seed| NewAttachment {
                        role: AttachmentRole::Other,
                        blob: stored(seed),
                        file_name: None,
                        media_type: None,
                    })
                    .collect(),
            },
            1,
        )
        .unwrap()
    }

    fn column(connection: &Connection, sql: &str) -> Vec<String> {
        connection
            .prepare(sql)
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn ids(seeds: &[&str]) -> Vec<String> {
        let mut ids: Vec<String> = seeds
            .iter()
            .map(|seed| stored(seed).id.to_string())
            .collect();
        ids.sort();
        ids
    }

    #[test]
    fn a_refused_item_takes_the_blobs_only_it_names_and_leaves_those_shared() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let refused = add(
            &tx,
            &["only", "shared version"],
            &["only attached", "shared attachment"],
        );
        // Another item holds one of its bytes as a version, another as an attachment.
        let keeper = add(&tx, &["shared version"], &[]);
        items::make_ready(&tx, keeper).unwrap();
        add(&tx, &["mine"], &["shared attachment"]);
        // An adopted upload holds bytes the refused item named too.
        let upload_bytes = "adopted";
        let other = add(&tx, &[upload_bytes], &[]);
        items::make_ready(&tx, other).unwrap();
        let upload = crate::uploads::UploadId::generate().unwrap();
        crate::uploads::rows::insert(&tx, &upload, 1, 7, "", 100).unwrap();
        crate::uploads::rows::set_blob(&tx, &upload, &stored(upload_bytes).id).unwrap();
        tx.execute(
            "DELETE FROM items WHERE id = ?1",
            [other.as_bytes().as_slice()],
        )
        .unwrap();
        let refused_too = add(&tx, &[upload_bytes], &[]);

        let mut removed = refuse(&tx, refused, RefusalReason::NotMedia)
            .unwrap()
            .unwrap()
            .removed;
        removed.sort();
        let mut expected = vec![stored("only").id, stored("only attached").id];
        expected.sort();
        assert_eq!(removed, expected);
        assert_eq!(
            refuse(&tx, refused_too, RefusalReason::NotMedia).unwrap(),
            Some(Refused {
                removed: vec![],
                sensitive: false
            })
        );

        assert_eq!(
            column(&tx, "SELECT id FROM blobs ORDER BY id"),
            ids(&["shared version", "shared attachment", "mine", upload_bytes])
        );
        let items: i64 = tx
            .query_row("SELECT count(*) FROM items", [], |row| row.get(0))
            .unwrap();
        assert_eq!(items, 2);
        for table in ["pages", "versions", "attachments"] {
            let left: i64 = tx
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(left, if table == "attachments" { 1 } else { 2 }, "{table}");
        }
    }

    #[test]
    fn a_ready_item_or_a_gone_one_is_not_refused() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let ready = add(&tx, &["ready"], &[]);
        items::make_ready(&tx, ready).unwrap();
        assert_eq!(refuse(&tx, ready, RefusalReason::NotMedia).unwrap(), None);
        let gone = add(&tx, &["gone"], &[]);
        assert!(
            refuse(&tx, gone, RefusalReason::NotMedia)
                .unwrap()
                .is_some()
        );
        assert_eq!(
            refuse(&tx, gone, RefusalReason::NotConvertible).unwrap(),
            None
        );
        // The second refusal found nothing, so the first's reason stands.
        assert_eq!(
            refused(&tx, gone, SEES_ALL, true).unwrap(),
            Some(RefusalReason::NotMedia)
        );
        assert_eq!(refused(&tx, ready, SEES_ALL, true).unwrap(), None);
        assert_eq!(
            column(&tx, "SELECT id FROM blobs ORDER BY id"),
            ids(&["ready"])
        );
    }

    const SEES_ALL: Actor = Actor {
        user: 1,
        sees_sensitive: true,
    };
    const SEES_PLAIN: Actor = Actor {
        user: 1,
        sees_sensitive: false,
    };

    #[test]
    fn a_refusal_is_kept_with_its_reason_and_read_by_whoever_could_have_seen_the_item() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let plain = add(&tx, &["plain"], &[]);
        let hidden = add(&tx, &["hidden"], &[]);
        tx.execute(
            "UPDATE items SET sensitive = 1 WHERE id = ?1",
            [hidden.as_bytes().as_slice()],
        )
        .unwrap();
        let before = crate::accounts::now();
        assert_eq!(
            refuse(&tx, plain, RefusalReason::NotMedia)
                .unwrap()
                .map(|refused| refused.sensitive),
            Some(false)
        );
        assert_eq!(
            refuse(&tx, hidden, RefusalReason::NotConvertible)
                .unwrap()
                .map(|refused| refused.sensitive),
            Some(true)
        );
        let (refused_at, sensitive): (i64, bool) = tx
            .query_row(
                "SELECT refused_at, sensitive FROM refused_items WHERE item_id = ?1",
                [hidden.as_bytes().as_slice()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert!(refused_at >= before && refused_at <= crate::accounts::now());
        assert!(sensitive);

        for actor in [SEES_ALL, SEES_PLAIN] {
            assert_eq!(
                refused(&tx, plain, actor, true).unwrap(),
                Some(RefusalReason::NotMedia)
            );
        }
        assert_eq!(
            refused(&tx, hidden, SEES_ALL, true).unwrap(),
            Some(RefusalReason::NotConvertible)
        );
        assert_eq!(refused(&tx, hidden, SEES_PLAIN, true).unwrap(), None);
        let never = ItemId::new_v7(1, [9; 10]);
        assert_eq!(refused(&tx, never, SEES_ALL, true).unwrap(), None);
    }

    #[test]
    fn refusals_older_than_the_cutoff_are_pruned_and_newer_ones_kept() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let old = add(&tx, &["old"], &[]);
        let new = add(&tx, &["new"], &[]);
        for item in [old, new] {
            refuse(&tx, item, RefusalReason::NotMedia).unwrap();
        }
        tx.execute(
            "UPDATE refused_items SET refused_at = 1000 WHERE item_id = ?1",
            [old.as_bytes().as_slice()],
        )
        .unwrap();
        tx.execute(
            "UPDATE refused_items SET refused_at = 2000 WHERE item_id = ?1",
            [new.as_bytes().as_slice()],
        )
        .unwrap();
        assert_eq!(prune(&tx, 2000).unwrap(), 1);
        let left: Vec<Vec<u8>> = tx
            .prepare("SELECT item_id FROM refused_items")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(left, vec![new.as_bytes().to_vec()]);
    }

    #[test]
    fn a_refusal_older_than_30_days_is_not_answered_before_it_is_pruned() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let old = add(&tx, &["old"], &[]);
        let recent = add(&tx, &["recent"], &[]);
        let day = 24 * 60 * 60 * 1000;
        for (item, days) in [(old, 31), (recent, 29)] {
            refuse(&tx, item, RefusalReason::NotMedia).unwrap();
            tx.execute(
                "UPDATE refused_items SET refused_at = ?2 WHERE item_id = ?1",
                params![item.as_bytes().as_slice(), now() - days * day],
            )
            .unwrap();
        }
        assert_eq!(refused(&tx, old, SEES_ALL, true).unwrap(), None);
        assert_eq!(
            refused(&tx, recent, SEES_ALL, true).unwrap(),
            Some(RefusalReason::NotMedia)
        );
    }

    #[test]
    fn a_trashed_items_refusal_is_answered_only_to_whoever_may_triage() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let trashed = add(&tx, &["trashed"], &[]);
        tx.execute(
            "UPDATE items SET trashed_at = 1 WHERE id = ?1",
            [trashed.as_bytes().as_slice()],
        )
        .unwrap();
        refuse(&tx, trashed, RefusalReason::NotMedia).unwrap();
        assert_eq!(
            refused(&tx, trashed, SEES_PLAIN, true).unwrap(),
            Some(RefusalReason::NotMedia)
        );
        assert_eq!(refused(&tx, trashed, SEES_ALL, false).unwrap(), None);
    }
}
