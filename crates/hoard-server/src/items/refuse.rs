//! Refusing a processing item whose file Hoard does not take (docs/design/server.md,
//! "Refusing"; decision 0071): the item is deleted as `purge` deletes one, with the
//! `blobs` rows nothing else names.

use hoard_api::ItemId;
use rusqlite::{OptionalExtension, Transaction};

use crate::blobs::BlobId;
use crate::db;
use crate::purge;

/// Deletes `item` when it is still processing, with everything that belongs to it and the
/// rows of the blobs nothing else names, and answers those blobs, whose files and
/// thumbnails are to be removed under the store's `Removal`. `None` when the item is gone
/// or ready: a ready item is never refused.
pub fn refuse(tx: &Transaction<'_>, item: ItemId) -> Result<Option<Vec<BlobId>>, db::Error> {
    let processing: Option<bool> = tx
        .query_row(
            "SELECT processing FROM items WHERE id = ?1",
            [item.as_bytes().as_slice()],
            |row| row.get(0),
        )
        .optional()?;
    if processing != Some(true) {
        return Ok(None);
    }
    purge::delete_items(tx, &[item]).map(Some)
}

#[cfg(test)]
mod tests {
    use hoard_api::{AttachmentRole, Kind};
    use rusqlite::Connection;

    use super::*;
    use crate::accounts::new_database;
    use crate::blobs::Stored;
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

        let mut removed = refuse(&tx, refused).unwrap().unwrap();
        removed.sort();
        let mut expected = vec![stored("only").id, stored("only attached").id];
        expected.sort();
        assert_eq!(removed, expected);
        assert_eq!(refuse(&tx, refused_too).unwrap(), Some(vec![]));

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
        assert_eq!(refuse(&tx, ready).unwrap(), None);
        let gone = add(&tx, &["gone"], &[]);
        assert!(refuse(&tx, gone).unwrap().is_some());
        assert_eq!(refuse(&tx, gone).unwrap(), None);
        assert_eq!(
            column(&tx, "SELECT id FROM blobs ORDER BY id"),
            ids(&["ready"])
        );
    }
}
