//! Refusing a processing item, or a page added to an item, whose file Hoard does not take (docs/design/server.md,
//! "Refusing"; decision 0071): the item is deleted as `purge` deletes one, with the
//! `blobs` rows nothing else names, and a `refused_items` row keeps the reason for 30
//! days, so that a device that missed the notice reads it from the item. A page whose file
//! alone is refused goes by itself (decision 0169), and a `refused_pages` row keeps its
//! reason as long, as one does for each page that went with its item.

use std::collections::{BTreeSet, HashMap};

pub use hoard_api::RefusalReason;
use hoard_api::{ItemId, PageState};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::Actor;
use crate::accounts::now;
use crate::blobs::{BlobId, HELD_FOR};
use crate::db;
use crate::events::{Notice, PageRefusal, Refusal};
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
/// rows of the blobs nothing else names, and keeps its refusal for `reason`, and that of
/// each of its pages that has none of its own. `None` when the item is gone or ready: a
/// ready item is never refused.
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
    for page in super::page_ids(tx, item)? {
        keep_page(tx, item, page, reason)?;
    }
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
    let found: Option<(String, bool, bool)> = connection
        .query_row(
            "SELECT reason, sensitive, trashed FROM refused_items \
             WHERE item_id = ?1 AND refused_at >= ?2",
            params![item.as_bytes().as_slice(), kept_since()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    Ok(found
        .filter(|(_, sensitive, trashed)| {
            (!sensitive || actor.sees_sensitive) && (!trashed || triages)
        })
        .map(|(reason, ..)| reason_from_column(&reason)))
}

/// Deletes the refusals, of items and of pages, kept from before `before` (milliseconds
/// since the Unix epoch); answers how many.
pub fn prune(tx: &Transaction<'_>, before: i64) -> Result<usize, db::Error> {
    Ok(
        tx.execute("DELETE FROM refused_items WHERE refused_at < ?1", [before])?
            + tx.execute("DELETE FROM refused_pages WHERE refused_at < ?1", [before])?,
    )
}

/// What [`refuse_pages`] deleted.
#[derive(Debug, PartialEq, Eq)]
pub struct RefusedPages {
    /// The pages refused, in their order in the item, each with its reason.
    pub pages: Vec<(i64, RefusalReason)>,
    /// As [`Refused::removed`].
    pub removed: Vec<BlobId>,
    /// Whether the item is, or was, sensitive.
    pub sensitive: bool,
    /// The item's own reason, when no page was left and it was refused whole.
    pub item: Option<RefusalReason>,
}

impl RefusedPages {
    /// What announces it, naming `device`, the one that committed `item` or added the page: the item's
    /// refusal alone when it went whole, else one notice a page.
    pub fn notices(&self, item: ItemId, device: Option<i64>) -> Vec<Notice> {
        let hidden = self.sensitive;
        if let Some(reason) = self.item {
            return vec![Notice::Refused(Refusal {
                item,
                reason,
                device,
                hidden,
            })];
        }
        self.pages
            .iter()
            .map(|&(page, reason)| {
                Notice::PageRefused(PageRefusal {
                    item,
                    page,
                    reason,
                    device,
                    hidden,
                })
            })
            .collect()
    }
}

/// Refuses the pages of one chain of jobs for `reason` ([`refuse_pages`]): the page `added` to
/// `item`, or, when that is `None`, every page of the item that is not pending.
pub fn refuse_chain(
    tx: &Transaction<'_>,
    item: ItemId,
    added: Option<i64>,
    reason: RefusalReason,
) -> Result<Option<RefusedPages>, db::Error> {
    let named: Vec<_> = match added {
        Some(page) => vec![(page, reason)],
        None => pages_of(tx, item)?
            .into_iter()
            .filter(|(_, pending)| !pending)
            .map(|(page, _)| (page, reason))
            .collect(),
    };
    refuse_pages(tx, item, &named)
}

/// The item's pages in order, each with whether it is pending.
fn pages_of(tx: &Transaction<'_>, item: ItemId) -> Result<Vec<(i64, bool)>, db::Error> {
    tx.prepare_cached("SELECT id, pending FROM pages WHERE item_id = ?1 ORDER BY position")?
        .query_map([item.as_bytes().as_slice()], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect()
}

/// Refuses each of `named` that is still a page of `item`, when that is still processing, or
/// still a pending page of it: keeps its refusal for its reason, deletes it with its versions
/// and the rows of the blobs nothing else names, and closes up the pages left. When none is
/// left, pending or not, the whole item is refused ([`refuse`]), for the reason of the first.
/// `None` when the item is gone, or is ready and none of them is a pending page of it: a
/// ready item's own pages are never refused.
pub fn refuse_pages(
    tx: &Transaction<'_>,
    item: ItemId,
    named: &[(i64, RefusalReason)],
) -> Result<Option<RefusedPages>, db::Error> {
    let key = item.as_bytes().as_slice();
    let found: Option<(bool, bool)> = tx
        .query_row(
            "SELECT sensitive, processing FROM items WHERE id = ?1",
            [key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((sensitive, processing)) = found else {
        return Ok(None);
    };
    let named: HashMap<i64, RefusalReason> = named.iter().copied().collect();
    let (mut pages, mut left) = (Vec::new(), Vec::new());
    for (page, pending) in pages_of(tx, item)? {
        match named.get(&page) {
            Some(&reason) if processing || pending => pages.push((page, reason)),
            _ => left.push(page),
        }
    }
    if !processing && pages.is_empty() {
        return Ok(None);
    }
    for &(page, reason) in &pages {
        keep_page(tx, item, page, reason)?;
    }
    if let (Some(&(_, reason)), true) = (pages.first(), left.is_empty()) {
        return Ok(refuse(tx, item, reason)?.map(|refused| RefusedPages {
            pages,
            removed: refused.removed,
            sensitive,
            item: Some(reason),
        }));
    }

    let mut referred = BTreeSet::new();
    for (page, _) in &pages {
        let mut blobs_of = tx.prepare_cached("SELECT blob_id FROM versions WHERE page_id = ?1")?;
        for blob in blobs_of.query_map([page], |row| row.get::<_, String>(0))? {
            referred.insert(blob?);
        }
        tx.execute("DELETE FROM pages WHERE id = ?1", [page])?;
    }
    let removed = purge::delete_unnamed(tx, referred)?;
    if !pages.is_empty() {
        // In ascending order, so that each takes a position already free.
        let mut place =
            tx.prepare_cached("UPDATE pages SET position = ?2 WHERE id = ?1 AND position <> ?2")?;
        for (position, page) in left.iter().enumerate() {
            place.execute(params![page, position as i64])?;
        }
    }
    Ok(Some(RefusedPages {
        pages,
        removed,
        sensitive,
        item: None,
    }))
}

/// Keeps the refusal of `page` for `reason`, unless it has one.
fn keep_page(
    tx: &Transaction<'_>,
    item: ItemId,
    page: i64,
    reason: RefusalReason,
) -> Result<(), db::Error> {
    tx.prepare_cached(
        "INSERT INTO refused_pages (item_id, page_id, reason, refused_at) \
         VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING",
    )?
    .execute(params![
        item.as_bytes().as_slice(),
        page,
        reason_column(reason),
        now()
    ])?;
    Ok(())
}

/// What became of `page` of `item`: its state, or the reason it was refused in the last 30
/// days, by itself or with its item. `None` when the item never had it or is purged, or when
/// the actor may not see the item, or could not have seen the refused one ([`refused`]).
pub fn page_state(
    connection: &Connection,
    item: ItemId,
    page: i64,
    actor: Actor,
    triages: bool,
) -> Result<Option<Result<PageState, RefusalReason>>, db::Error> {
    let state = super::state(connection, item, actor)?;
    let seen = match &state {
        Some(state) => state.trashed_at.is_none() || triages,
        None => refused(connection, item, actor, triages)?.is_some(),
    };
    if !seen {
        return Ok(None);
    }
    let key = item.as_bytes().as_slice();
    if let Some(state) = state
        && let Some(pending) = connection
            .prepare_cached("SELECT pending FROM pages WHERE id = ?1 AND item_id = ?2")?
            .query_row(params![page, key], |row| row.get::<_, bool>(0))
            .optional()?
    {
        return Ok(Some(Ok(if state.processing || pending {
            PageState::Pending
        } else {
            PageState::Joined
        })));
    }
    let reason: Option<String> = connection
        .query_row(
            "SELECT reason FROM refused_pages \
             WHERE item_id = ?1 AND page_id = ?2 AND refused_at >= ?3",
            params![key, page, kept_since()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(reason.map(|reason| Err(reason_from_column(&reason))))
}

/// The time a refusal still answered was kept at or after.
fn kept_since() -> i64 {
    now().saturating_sub(i64::try_from(HELD_FOR.as_millis()).unwrap_or(i64::MAX))
}

fn reason_from_column(reason: &str) -> RefusalReason {
    match reason {
        "not_media" => RefusalReason::NotMedia,
        "not_convertible" => RefusalReason::NotConvertible,
        // The column's CHECK allows only the two above.
        _ => RefusalReason::Unknown,
    }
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

    fn ids_of(seeds: &[&str]) -> Vec<String> {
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
            ids_of(&["shared version", "shared attachment", "mine", upload_bytes])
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
            ids_of(&["ready"])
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

    /// The item's pages by ID and their positions, in order.
    fn placed(connection: &Connection, item: ItemId) -> Vec<(i64, i64)> {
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

    #[test]
    fn refused_pages_go_by_themselves_and_the_others_close_up() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        // Two pages of the same bytes, one of them refused.
        let item = add(&tx, &["bad", "good", "twice", "twice"], &[]);
        let ids = items::page_ids(&tx, item).unwrap();
        let named = [
            (ids[2], RefusalReason::NotConvertible),
            (ids[0], RefusalReason::NotMedia),
            // Not a page of the item.
            (ids[3] + 1, RefusalReason::NotMedia),
        ];
        let refused = refuse_pages(&tx, item, &named).unwrap().unwrap();
        assert_eq!(
            refused,
            RefusedPages {
                pages: vec![
                    (ids[0], RefusalReason::NotMedia),
                    (ids[2], RefusalReason::NotConvertible)
                ],
                removed: vec![stored("bad").id],
                sensitive: false,
                item: None,
            }
        );
        assert_eq!(placed(&tx, item), [(ids[1], 0), (ids[3], 1)]);
        assert_eq!(
            column(&tx, "SELECT id FROM blobs ORDER BY id"),
            ids_of(&["good", "twice"])
        );
        assert_eq!(super::refused(&tx, item, SEES_ALL, true).unwrap(), None);
        let notices = refused.notices(item, Some(5));
        assert!(
            matches!(&notices[..], [Notice::PageRefused(first), Notice::PageRefused(second)]
                if first.page == ids[0] && second.page == ids[2] && first.device == Some(5)),
            "{notices:?}"
        );

        // Refused again, neither is a page any more.
        let again = refuse_pages(&tx, item, &named).unwrap().unwrap();
        assert_eq!((again.pages, again.removed), (vec![], vec![]));
        // A new page gets no refused one's ID, though the highest was.
        let last = refuse_pages(&tx, item, &[(ids[3], RefusalReason::NotMedia)]).unwrap();
        assert!(last.unwrap().item.is_none());
        let other = add(&tx, &["other"], &[]);
        assert!(items::page_ids(&tx, other).unwrap()[0] > ids[3]);
    }

    #[test]
    fn a_page_of_a_sensitive_item_in_the_trash_is_refused_by_itself_and_its_notice_hidden() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let item = add(&tx, &["bad", "good"], &[]);
        let ids = items::page_ids(&tx, item).unwrap();
        tx.execute(
            "UPDATE items SET sensitive = 1, trashed_at = 1 WHERE id = ?1",
            [item.as_bytes().as_slice()],
        )
        .unwrap();
        let refused = refuse_pages(&tx, item, &[(ids[0], RefusalReason::NotMedia)])
            .unwrap()
            .unwrap();
        assert_eq!(placed(&tx, item), [(ids[1], 0)]);
        assert_eq!(
            refused.notices(item, Some(5)),
            [Notice::PageRefused(PageRefusal {
                item,
                page: ids[0],
                reason: RefusalReason::NotMedia,
                device: Some(5),
                hidden: true,
            })]
        );
        let state = |page, actor, triages| page_state(&tx, item, page, actor, triages).unwrap();
        assert_eq!(
            state(ids[0], SEES_ALL, true),
            Some(Err(RefusalReason::NotMedia))
        );
        assert_eq!(state(ids[1], SEES_ALL, true), Some(Ok(PageState::Pending)));
        assert_eq!(state(ids[0], SEES_PLAIN, true), None);
        assert_eq!(state(ids[0], SEES_ALL, false), None);

        // Its last page refused, it goes whole, and its pages are told to the same few.
        let refused = refuse_pages(&tx, item, &[(ids[1], RefusalReason::NotConvertible)])
            .unwrap()
            .unwrap();
        assert_eq!(
            refused.notices(item, Some(5)),
            [Notice::Refused(Refusal {
                item,
                reason: RefusalReason::NotConvertible,
                device: Some(5),
                hidden: true,
            })]
        );
        let state = |page, actor, triages| page_state(&tx, item, page, actor, triages).unwrap();
        for (page, reason) in [
            (ids[0], RefusalReason::NotMedia),
            (ids[1], RefusalReason::NotConvertible),
        ] {
            assert_eq!(state(page, SEES_ALL, true), Some(Err(reason)));
            assert_eq!(state(page, SEES_PLAIN, true), None);
            assert_eq!(state(page, SEES_ALL, false), None);
        }
    }

    #[test]
    fn an_item_left_no_page_is_refused_whole_each_page_keeping_its_own_reason() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let item = add(&tx, &["a", "b", "c"], &["cover"]);
        let ids = items::page_ids(&tx, item).unwrap();
        refuse_pages(&tx, item, &[(ids[0], RefusalReason::NotMedia)]).unwrap();
        let refused = refuse_pages(
            &tx,
            item,
            &[
                (ids[1], RefusalReason::NotConvertible),
                (ids[2], RefusalReason::NotMedia),
            ],
        )
        .unwrap()
        .unwrap();
        assert_eq!(refused.item, Some(RefusalReason::NotConvertible));
        assert_eq!(refused.removed.len(), 3);
        assert_eq!(
            refused.notices(item, None),
            [Notice::Refused(Refusal {
                item,
                reason: RefusalReason::NotConvertible,
                device: None,
                hidden: false,
            })]
        );
        assert_eq!(
            super::refused(&tx, item, SEES_ALL, true).unwrap(),
            Some(RefusalReason::NotConvertible)
        );
        for (page, reason) in [
            (ids[0], RefusalReason::NotMedia),
            (ids[1], RefusalReason::NotConvertible),
            (ids[2], RefusalReason::NotMedia),
        ] {
            assert_eq!(
                page_state(&tx, item, page, SEES_ALL, true).unwrap(),
                Some(Err(reason))
            );
        }
        // Gone, as a ready item is none to refuse.
        assert_eq!(refuse_pages(&tx, item, &[]).unwrap(), None);
        let ready = add(&tx, &["ready"], &[]);
        items::make_ready(&tx, ready).unwrap();
        let page = items::page_ids(&tx, ready).unwrap()[0];
        assert_eq!(
            refuse_pages(&tx, ready, &[(page, RefusalReason::NotMedia)]).unwrap(),
            None
        );
    }

    #[test]
    fn a_pages_state_is_told_to_whoever_may_see_its_item() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let state = |item, page, actor, triages| page_state(&tx, item, page, actor, triages);
        let set = |item: ItemId, what: &str| {
            tx.execute(
                &format!("UPDATE items SET {what} WHERE id = ?1"),
                [item.as_bytes().as_slice()],
            )
            .unwrap()
        };
        let item = add(&tx, &["a", "b"], &[]);
        let ids = items::page_ids(&tx, item).unwrap();
        refuse_pages(&tx, item, &[(ids[0], RefusalReason::NotMedia)]).unwrap();
        let refused = Some(Err(RefusalReason::NotMedia));
        assert_eq!(
            state(item, ids[1], SEES_PLAIN, false).unwrap(),
            Some(Ok(PageState::Pending))
        );
        assert_eq!(state(item, ids[0], SEES_PLAIN, false).unwrap(), refused);
        items::make_ready(&tx, item).unwrap();
        assert_eq!(
            state(item, ids[1], SEES_PLAIN, false).unwrap(),
            Some(Ok(PageState::Joined))
        );
        assert_eq!(state(item, ids[1] + 1, SEES_ALL, true).unwrap(), None);
        // Another item's page is none of this one's.
        let other = add(&tx, &["c"], &[]);
        assert_eq!(state(other, ids[1], SEES_ALL, true).unwrap(), None);
        assert_eq!(state(other, ids[0], SEES_ALL, true).unwrap(), None);

        set(item, "trashed_at = 1");
        for page in &ids {
            assert_eq!(state(item, *page, SEES_ALL, false).unwrap(), None);
            assert!(state(item, *page, SEES_ALL, true).unwrap().is_some());
        }
        set(item, "trashed_at = NULL, sensitive = 1");
        for page in &ids {
            assert_eq!(state(item, *page, SEES_PLAIN, true).unwrap(), None);
            assert!(state(item, *page, SEES_ALL, true).unwrap().is_some());
        }

        // Kept for 30 days, whether the item is there or not.
        tx.execute(
            "UPDATE refused_pages SET refused_at = ?1",
            [now() - 31 * 24 * 60 * 60 * 1000],
        )
        .unwrap();
        assert_eq!(state(item, ids[0], SEES_ALL, true).unwrap(), None);
        tx.execute("UPDATE refused_pages SET refused_at = ?1", [now()])
            .unwrap();
        // Purged, the item answers for none of its pages.
        purge::delete_items(&tx, &[item]).unwrap();
        for page in &ids {
            assert_eq!(state(item, *page, SEES_ALL, true).unwrap(), None);
        }

        // An item refused while it was sensitive tells only who sees such items.
        set(other, "sensitive = 1");
        let page = items::page_ids(&tx, other).unwrap()[0];
        refuse(&tx, other, RefusalReason::NotMedia).unwrap();
        assert_eq!(state(other, page, SEES_PLAIN, true).unwrap(), None);
        assert_eq!(state(other, page, SEES_ALL, true).unwrap(), refused);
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
        tx.execute(
            "UPDATE refused_pages SET refused_at = \
             (SELECT refused_at FROM refused_items WHERE item_id = refused_pages.item_id)",
            [],
        )
        .unwrap();
        // The old item and its page.
        assert_eq!(prune(&tx, 2000).unwrap(), 2);
        let pages: i64 = tx
            .query_row("SELECT count(*) FROM refused_pages", [], |row| row.get(0))
            .unwrap();
        assert_eq!(pages, 1);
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

    #[test]
    fn only_a_pending_page_of_a_ready_item_is_refused() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let item = add(&tx, &["own"], &[]);
        items::make_ready(&tx, item).unwrap();
        let new = ["bad", "good"].map(|seed| NewVersion {
            blob: stored(seed),
            file_name: None,
            media_type: None,
            kind: Kind::Image,
        });
        let pending = items::add_pending(&tx, item, &new, 1, Some(5)).unwrap();
        let own = items::page_ids(&tx, item).unwrap()[0];
        let state = |page| page_state(&tx, item, page, SEES_ALL, true).unwrap();
        assert_eq!(state(own), Some(Ok(PageState::Joined)));
        assert_eq!(state(pending[0]), Some(Ok(PageState::Pending)));
        let named = [
            (own, RefusalReason::NotMedia),
            (pending[0], RefusalReason::NotMedia),
        ];
        let refused = refuse_pages(&tx, item, &named).unwrap().unwrap();
        assert_eq!(refused.pages, named[1..]);
        assert_eq!(refused.removed, [stored("bad").id]);
        assert_eq!(placed(&tx, item), [(own, 0), (pending[1], 1)]);
        assert_eq!(state(pending[0]), Some(Err(RefusalReason::NotMedia)));
        // Its own pages alone are none to refuse.
        assert_eq!(
            refuse_chain(&tx, item, None, RefusalReason::NotMedia).unwrap(),
            None
        );
    }
}
