//! The grids of All, the Inbox and the Trash: a place's items fetched by position, with
//! the place's total, held still by a snapshot (docs/design/server.md, "HTTP API").
//!
//! Each query of All, the Inbox and the Trash is served by one of the partial indexes of
//! migration 0007, and a tag's by the key of `item_tags`, which the tests check with
//! `EXPLAIN QUERY PLAN`.

use hoard_api::{GridItem, GridRange, ItemId, Kind, Order, TagId};
use rusqlite::{Connection, Row, params_from_iter};

use super::{Actor, Error, kind_from_column, optional_unsigned};

/// The greatest `limit` of a range.
pub const MAX_LIMIT: u32 = 500;

/// A place whose items a grid shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Every item not in the Trash.
    All,
    /// Every untrashed item in the Inbox.
    Inbox,
    /// Every trashed item.
    Trash,
    /// Every untrashed item carrying the tag itself, not the tags beneath it.
    Tag(TagId),
}

impl Place {
    /// The orders this place offers, its default first.
    pub fn orders(self) -> &'static [Order] {
        match self {
            Place::All | Place::Inbox | Place::Tag(_) => &[Order::AddedNewest, Order::AddedOldest],
            Place::Trash => &[Order::TrashedNewest, Order::TrashedOldest],
        }
    }

    /// The condition for an item to be in the place. It is spelled as the partial index of
    /// the place spells it, for the planner to match.
    ///
    /// A tag's ID is bound as the last parameter, `tag_parameter`, so that the statements
    /// stay few.
    fn condition(self, tag_parameter: &str) -> String {
        match self {
            Place::All => "trashed_at IS NULL".into(),
            Place::Inbox => "trashed_at IS NULL AND inbox = 1".into(),
            Place::Trash => "trashed_at IS NOT NULL".into(),
            Place::Tag(_) => format!(
                "trashed_at IS NULL AND id IN (SELECT item_id FROM item_tags WHERE tag_id = {tag_parameter})"
            ),
        }
    }

    /// The column the place sorts by.
    fn sort_column(self) -> &'static str {
        match self {
            Place::All | Place::Inbox | Place::Tag(_) => "added_at",
            Place::Trash => "trashed_at",
        }
    }
}

/// What a range asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridRequest {
    pub place: Place,
    pub order: Order,
    pub offset: u32,
    /// 1 to [`MAX_LIMIT`].
    pub limit: u32,
    /// The snapshot of an earlier range of the same grid.
    pub until: Option<i64>,
}

/// The `WHERE` clause shared by the range, the count and the snapshot's query: the
/// place, the sensitive filter, and when `bounded` the snapshot as `?1` (the range's
/// `?1` and `?2` are its limit and offset, so its bound is `?3`). A tag's ID comes
/// after them all, as `tag_parameter`.
fn conditions(
    place: Place,
    sees_sensitive: bool,
    bound: Option<&str>,
    tag_parameter: &str,
) -> String {
    let mut text = format!("WHERE {}", place.condition(tag_parameter));
    if !sees_sensitive {
        text.push_str(" AND sensitive = 0");
    }
    if let Some(parameter) = bound {
        text.push_str(&format!(" AND {} <= {parameter}", place.sort_column()));
    }
    text
}

fn range_sql(place: Place, descending: bool, sees_sensitive: bool, bounded: bool) -> String {
    let column = place.sort_column();
    let direction = if descending { "DESC" } else { "ASC" };
    format!(
        "SELECT id, title, {column} FROM items {} \
         ORDER BY {column} {direction}, id {direction} LIMIT ?1 OFFSET ?2",
        conditions(
            place,
            sees_sensitive,
            bounded.then_some("?3"),
            if bounded { "?4" } else { "?3" }
        ),
    )
}

fn count_sql(place: Place, sees_sensitive: bool, bounded: bool) -> String {
    format!(
        "SELECT count(*) FROM items {}",
        conditions(
            place,
            sees_sensitive,
            bounded.then_some("?1"),
            if bounded { "?2" } else { "?1" }
        ),
    )
}

fn newest_sql(place: Place, sees_sensitive: bool) -> String {
    format!(
        "SELECT {column} FROM items {} ORDER BY {column} DESC LIMIT 1",
        conditions(place, sees_sensitive, None, "?1"),
        column = place.sort_column(),
    )
}

/// A range of a place's grid as `actor` sees it: the sensitive filter is applied to the
/// range, to the total and to the snapshot.
///
/// Run it inside one read transaction, as `Database::read` does, so that the snapshot,
/// the total and the range are of one state.
pub fn grid(
    connection: &Connection,
    request: &GridRequest,
    actor: Actor,
) -> Result<GridRange, Error> {
    let place = request.place;
    if let Place::Tag(tag) = place {
        let exists: bool = connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM tags WHERE id = ?1)",
            [tag.0],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(Error::NoSuchTag);
        }
    }
    let descending = match request.order {
        Order::AddedNewest | Order::TrashedNewest => true,
        Order::AddedOldest | Order::TrashedOldest => false,
        Order::Unknown => return Err(Error::Invalid("no such order".into())),
    };
    if !place.orders().contains(&request.order) {
        return Err(Error::Invalid(format!(
            "this place does not offer the order {:?}",
            request.order
        )));
    }
    if request.limit == 0 || request.limit > MAX_LIMIT {
        return Err(Error::Invalid(format!("limit is from 1 to {MAX_LIMIT}")));
    }

    let sees = actor.sees_sensitive;
    let tag_id = match place {
        Place::Tag(tag) => Some(tag.0),
        _ => None,
    };
    let until = match request.until {
        Some(until) => Some(until),
        None => connection
            .prepare_cached(&newest_sql(place, sees))?
            .query_map(params_from_iter(tag_id), |row| row.get::<_, i64>(0))?
            .next()
            .transpose()?,
    };

    let total: i64 = connection
        .prepare_cached(&count_sql(place, sees, until.is_some()))?
        .query_row(params_from_iter(until.into_iter().chain(tag_id)), |row| {
            row.get(0)
        })?;

    let mut parameters = vec![i64::from(request.limit), i64::from(request.offset)];
    parameters.extend(until);
    parameters.extend(tag_id);
    let rows = {
        let mut statement =
            connection.prepare_cached(&range_sql(place, descending, sees, until.is_some()))?;
        statement
            .query_map(params_from_iter(parameters), |row| {
                Ok((
                    id_from(row, 0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?
    };

    let mut count = connection.prepare_cached("SELECT count(*) FROM pages WHERE item_id = ?1")?;
    let mut first = connection.prepare_cached(
        "SELECT versions.kind, versions.file_name, versions.duration_ms \
         FROM pages JOIN versions ON versions.page_id = pages.id AND versions.is_default = 1 \
         WHERE pages.item_id = ?1 ORDER BY pages.position LIMIT 1",
    )?;
    let mut items = Vec::with_capacity(rows.len());
    for (id, title, sort_value) in rows {
        let key = id.as_bytes().as_slice();
        let page_count: i64 = count.query_row([key], |row| row.get(0))?;
        let (kind, file_name, duration_ms) = first
            .query_row([key], |row| {
                let kind: String = row.get(0)?;
                Ok((
                    kind_from_column(&kind),
                    row.get::<_, Option<String>>(1)?,
                    optional_unsigned::<u64>(row, 2)?,
                ))
            })
            // An item always has a page with a default version; one that does not shows
            // as a bare file rather than failing the whole range.
            .unwrap_or((Kind::Other, None, None));
        items.push(GridItem {
            id,
            kind,
            title,
            file_name,
            duration_ms,
            page_count: u32::try_from(page_count).unwrap_or(u32::MAX),
            sort_value,
        });
    }

    Ok(GridRange {
        total: u64::try_from(total).unwrap_or(0),
        offset: request.offset,
        order: request.order,
        orders: place.orders().to_vec(),
        until,
        items,
    })
}

fn id_from(row: &Row<'_>, column: usize) -> rusqlite::Result<ItemId> {
    let bytes: Vec<u8> = row.get(column)?;
    <[u8; 16]>::try_from(bytes.as_slice())
        .map(ItemId::from_bytes)
        .map_err(|_| super::corrupt(column, "not an item ID"))
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::accounts::new_database;
    use crate::blobs::{self, BlobId};
    use crate::items::{self, NewItem, NewVersion};

    const SEES: Actor = Actor {
        user: 1,
        sees_sensitive: true,
    };
    const BLIND: Actor = Actor {
        user: 1,
        sees_sensitive: false,
    };

    /// An item added at `at` with one page of `kind`, its title `title`.
    fn add(connection: &mut Connection, title: &str, at: i64) -> ItemId {
        let tx = connection.transaction().unwrap();
        let seed = title.as_bytes()[0];
        let id = items::create(
            &tx,
            &NewItem {
                pages: vec![NewVersion {
                    blob: blobs::Stored {
                        id: BlobId::of(&[seed]),
                        size: 1,
                    },
                    file_name: Some(format!("{title}.png")),
                    media_type: None,
                    kind: Kind::Image,
                }],
                attachments: vec![],
            },
            1,
        )
        .unwrap();
        tx.execute(
            "UPDATE items SET title = ?2, added_at = ?3 WHERE id = ?1",
            rusqlite::params![id.as_bytes().as_slice(), title, at],
        )
        .unwrap();
        tx.commit().unwrap();
        id
    }

    fn update(connection: &Connection, id: ItemId, set: &str) {
        connection
            .execute(
                &format!("UPDATE items SET {set} WHERE id = ?1"),
                [id.as_bytes().as_slice()],
            )
            .unwrap();
    }

    fn ask(place: Place, order: Order, offset: u32, limit: u32, until: Option<i64>) -> GridRequest {
        GridRequest {
            place,
            order,
            offset,
            limit,
            until,
        }
    }

    fn titles(range: &GridRange) -> Vec<&str> {
        range
            .items
            .iter()
            .map(|item| item.title.as_deref().unwrap())
            .collect()
    }

    #[test]
    fn each_place_holds_what_its_condition_says() {
        let mut db = new_database();
        let a = add(&mut db, "a", 10);
        let b = add(&mut db, "b", 20);
        let c = add(&mut db, "c", 30);
        update(&db, b, "inbox = 0");
        update(&db, c, "trashed_at = 40");
        let all = grid(&db, &ask(Place::All, Order::AddedNewest, 0, 10, None), SEES).unwrap();
        assert_eq!((titles(&all), all.total), (vec!["b", "a"], 2));
        let inbox = grid(
            &db,
            &ask(Place::Inbox, Order::AddedNewest, 0, 10, None),
            SEES,
        )
        .unwrap();
        assert_eq!((titles(&inbox), inbox.total), (vec!["a"], 1));
        let trash = grid(
            &db,
            &ask(Place::Trash, Order::TrashedNewest, 0, 10, None),
            SEES,
        )
        .unwrap();
        assert_eq!((titles(&trash), trash.total), (vec!["c"], 1));
        assert_eq!(trash.items[0].sort_value, 40);
        assert_eq!(all.items[1].id, a);
    }

    #[test]
    fn a_grid_item_carries_what_a_tile_shows() {
        let mut db = new_database();
        let id = add(&mut db, "a", 10);
        // A second page, and a duration on the first page's default version.
        db.execute(
            "INSERT INTO pages (item_id, position) VALUES (?1, 1)",
            [id.as_bytes().as_slice()],
        )
        .unwrap();
        db.execute("UPDATE versions SET duration_ms = 4500, kind = 'video'", [])
            .unwrap();
        let range = grid(&db, &ask(Place::All, Order::AddedNewest, 0, 10, None), SEES).unwrap();
        let item = &range.items[0];
        assert_eq!(
            (
                item.id,
                item.kind,
                item.title.as_deref(),
                item.file_name.as_deref()
            ),
            (id, Kind::Video, Some("a"), Some("a.png"))
        );
        assert_eq!(
            (item.duration_ms, item.page_count, item.sort_value),
            (Some(4500), 2, 10)
        );
    }

    #[test]
    fn the_orders_are_total_with_ties_broken_by_id_in_the_same_direction() {
        let mut db = new_database();
        let mut ids = vec![];
        for title in ["a", "b", "c"] {
            ids.push(add(&mut db, title, 10));
        }
        ids.sort();
        let newest = grid(&db, &ask(Place::All, Order::AddedNewest, 0, 10, None), SEES).unwrap();
        let mut expected = ids.clone();
        expected.reverse();
        assert_eq!(
            newest.items.iter().map(|i| i.id).collect::<Vec<_>>(),
            expected
        );
        let oldest = grid(&db, &ask(Place::All, Order::AddedOldest, 0, 10, None), SEES).unwrap();
        assert_eq!(oldest.items.iter().map(|i| i.id).collect::<Vec<_>>(), ids);
    }

    #[test]
    fn ranges_are_by_position_and_past_the_end_they_are_empty() {
        let mut db = new_database();
        for (i, title) in ["a", "b", "c", "d", "e"].into_iter().enumerate() {
            add(&mut db, title, i as i64);
        }
        let range = grid(&db, &ask(Place::All, Order::AddedOldest, 1, 2, None), SEES).unwrap();
        assert_eq!(
            (titles(&range), range.total, range.offset),
            (vec!["b", "c"], 5, 1)
        );
        let range = grid(&db, &ask(Place::All, Order::AddedOldest, 4, 10, None), SEES).unwrap();
        assert_eq!(titles(&range), vec!["e"]);
        let range = grid(&db, &ask(Place::All, Order::AddedOldest, 9, 10, None), SEES).unwrap();
        assert_eq!((titles(&range), range.total), (vec![], 5));
        assert_eq!(range.orders, [Order::AddedNewest, Order::AddedOldest]);
    }

    #[test]
    fn the_snapshot_is_the_newest_sort_value_and_leaves_out_what_came_after() {
        let mut db = new_database();
        add(&mut db, "a", 10);
        add(&mut db, "b", 20);
        let first = grid(&db, &ask(Place::All, Order::AddedNewest, 0, 1, None), SEES).unwrap();
        assert_eq!((first.until, first.total), (Some(20), 2));
        add(&mut db, "c", 30);
        let later = grid(
            &db,
            &ask(Place::All, Order::AddedNewest, 1, 1, first.until),
            SEES,
        )
        .unwrap();
        assert_eq!(
            (titles(&later), later.total, later.until),
            (vec!["a"], 2, Some(20))
        );
        let reload = grid(&db, &ask(Place::All, Order::AddedNewest, 0, 5, None), SEES).unwrap();
        assert_eq!((reload.total, reload.until), (3, Some(30)));
        // An empty place has no snapshot, and one that is sent is kept.
        let empty = grid(
            &db,
            &ask(Place::Trash, Order::TrashedNewest, 0, 5, None),
            SEES,
        )
        .unwrap();
        assert_eq!((empty.total, empty.until), (0, None));
        let kept = grid(
            &db,
            &ask(Place::Trash, Order::TrashedNewest, 0, 5, Some(7)),
            SEES,
        )
        .unwrap();
        assert_eq!(kept.until, Some(7));
    }

    #[test]
    fn in_the_trash_the_snapshot_is_of_when_items_were_trashed() {
        let mut db = new_database();
        let a = add(&mut db, "a", 10);
        let b = add(&mut db, "b", 20);
        update(&db, a, "trashed_at = 100");
        let first = grid(
            &db,
            &ask(Place::Trash, Order::TrashedNewest, 0, 5, None),
            SEES,
        )
        .unwrap();
        assert_eq!(first.until, Some(100));
        // b is trashed after the snapshot, though it was added long before.
        update(&db, b, "trashed_at = 200");
        let later = grid(
            &db,
            &ask(Place::Trash, Order::TrashedNewest, 0, 5, first.until),
            SEES,
        )
        .unwrap();
        assert_eq!((titles(&later), later.total), (vec!["a"], 1));
    }

    #[test]
    fn sensitive_items_are_left_out_of_the_range_the_total_and_the_snapshot() {
        let mut db = new_database();
        add(&mut db, "a", 10);
        let hidden = add(&mut db, "b", 20);
        update(&db, hidden, "sensitive = 1");
        for (place, order) in [
            (Place::All, Order::AddedNewest),
            (Place::Inbox, Order::AddedNewest),
        ] {
            let blind = grid(&db, &ask(place, order, 0, 5, None), BLIND).unwrap();
            assert_eq!(
                (titles(&blind), blind.total, blind.until),
                (vec!["a"], 1, Some(10))
            );
            let seeing = grid(&db, &ask(place, order, 0, 5, None), SEES).unwrap();
            assert_eq!(
                (titles(&seeing), seeing.total, seeing.until),
                (vec!["b", "a"], 2, Some(20))
            );
        }
        update(&db, hidden, "trashed_at = 50");
        let blind = grid(
            &db,
            &ask(Place::Trash, Order::TrashedNewest, 0, 5, None),
            BLIND,
        )
        .unwrap();
        assert_eq!((blind.total, blind.until), (0, None));
        let seeing = grid(
            &db,
            &ask(Place::Trash, Order::TrashedNewest, 0, 5, None),
            SEES,
        )
        .unwrap();
        assert_eq!((seeing.total, seeing.until), (1, Some(50)));
    }

    #[test]
    fn what_is_not_valid_is_refused() {
        let db = new_database();
        for bad in [
            ask(Place::All, Order::AddedNewest, 0, 0, None),
            ask(Place::All, Order::AddedNewest, 0, 501, None),
            ask(Place::All, Order::TrashedNewest, 0, 5, None),
            ask(Place::Trash, Order::AddedNewest, 0, 5, None),
            ask(Place::All, Order::Unknown, 0, 5, None),
        ] {
            assert!(
                matches!(grid(&db, &bad, SEES), Err(Error::Invalid(_))),
                "{bad:?}"
            );
        }
        assert!(
            grid(
                &db,
                &ask(Place::All, Order::AddedNewest, 0, 500, None),
                SEES
            )
            .is_ok()
        );
    }

    /// Every query a grid runs is served by an index: nothing scans `items` without one,
    /// and no order is made in a temporary B-tree.
    #[test]
    fn every_query_is_served_by_an_index() {
        let db = new_database();
        let mut checked = 0;
        for place in [Place::All, Place::Inbox, Place::Trash] {
            for sees in [false, true] {
                for bounded in [false, true] {
                    let mut queries = vec![count_sql(place, sees, bounded)];
                    for descending in [false, true] {
                        queries.push(range_sql(place, descending, sees, bounded));
                    }
                    if !bounded {
                        queries.push(newest_sql(place, sees));
                    }
                    for sql in queries {
                        let mut statement =
                            db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
                        let plan: Vec<String> = statement
                            .query_map(
                                rusqlite::params_from_iter(vec![0_i64; sql.matches('?').count()]),
                                |row| row.get(3),
                            )
                            .unwrap()
                            .collect::<Result<_, _>>()
                            .unwrap();
                        assert!(!plan.is_empty(), "{sql}");
                        for line in &plan {
                            assert!(!line.contains("TEMP B-TREE"), "{sql}\n{plan:?}");
                            assert!(line.contains("USING"), "{sql}\n{plan:?}");
                            let index = match place {
                                Place::All => "items_all_by_added",
                                Place::Inbox => "items_inbox_by_added",
                                Place::Trash => "items_trash_by_trashed",
                                Place::Tag(_) => unreachable!("a tag's queries are tested apart"),
                            };
                            assert!(line.contains(index), "{sql}\n{plan:?}");
                        }
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(checked, 3 * 2 * (3 + 4));
    }

    /// A tag's queries start from the tag's pairs in the key of `item_tags`, and read no
    /// row of `items` that does not carry the tag. Ordering them takes a temporary B-tree,
    /// which this place accepts (docs/design/server.md, "Grids").
    #[test]
    fn a_tags_queries_are_served_by_the_key_of_its_pairs() {
        let db = new_database();
        let place = Place::Tag(TagId(7));
        for sees in [false, true] {
            for bounded in [false, true] {
                let mut queries = vec![count_sql(place, sees, bounded)];
                for descending in [false, true] {
                    queries.push(range_sql(place, descending, sees, bounded));
                }
                if !bounded {
                    queries.push(newest_sql(place, sees));
                }
                for sql in queries {
                    let mut statement = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
                    let plan: Vec<String> = statement
                        .query_map(
                            rusqlite::params_from_iter(vec![0_i64; sql.matches('?').count()]),
                            |row| row.get(3),
                        )
                        .unwrap()
                        .collect::<Result<_, _>>()
                        .unwrap();
                    assert!(
                        plan.iter()
                            .any(|line| line == "SEARCH item_tags USING PRIMARY KEY (tag_id=?)"),
                        "{sql}\n{plan:?}"
                    );
                    // Nothing is scanned: `items` is read by its ID.
                    for line in &plan {
                        assert!(!line.starts_with("SCAN"), "{sql}\n{plan:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_tags_grid_holds_the_untrashed_items_carrying_the_tag_itself() {
        let mut db = new_database();
        let a = add(&mut db, "a", 10);
        let b = add(&mut db, "b", 20);
        let c = add(&mut db, "c", 30);
        let d = add(&mut db, "d", 40);
        update(&db, c, "trashed_at = 50");
        update(&db, d, "sensitive = 1");
        let tx = db.transaction().unwrap();
        let parent = crate::tags::create(&tx, "parent", None, 1).unwrap();
        let child = crate::tags::create(&tx, "child", Some(parent), 1).unwrap();
        tx.commit().unwrap();
        for (item, tag) in [
            (a, parent),
            (b, parent),
            (c, parent),
            (d, parent),
            (a, child),
        ] {
            db.execute(
                "INSERT INTO item_tags (tag_id, item_id, added_at) VALUES (?1, ?2, 0)",
                rusqlite::params![tag.0, item.as_bytes().as_slice()],
            )
            .unwrap();
        }
        let request = |tag, order| ask(Place::Tag(tag), order, 0, 10, None);
        let seeing = grid(&db, &request(parent, Order::AddedNewest), SEES).unwrap();
        assert_eq!(
            (titles(&seeing), seeing.total, seeing.until),
            (vec!["d", "b", "a"], 3, Some(40))
        );
        let blind = grid(&db, &request(parent, Order::AddedOldest), BLIND).unwrap();
        assert_eq!(
            (titles(&blind), blind.total, blind.until),
            (vec!["a", "b"], 2, Some(20))
        );
        assert_eq!(blind.orders, [Order::AddedNewest, Order::AddedOldest]);
        let child_only = grid(&db, &request(child, Order::AddedNewest), SEES).unwrap();
        assert_eq!(titles(&child_only), ["a"]);
        let bounded = grid(
            &db,
            &ask(Place::Tag(parent), Order::AddedNewest, 0, 10, Some(10)),
            SEES,
        )
        .unwrap();
        assert_eq!((titles(&bounded), bounded.total), (vec!["a"], 1));
        assert!(matches!(
            grid(&db, &request(TagId(99), Order::AddedNewest), SEES),
            Err(Error::NoSuchTag)
        ));
        assert!(matches!(
            grid(&db, &request(parent, Order::TrashedNewest), SEES),
            Err(Error::Invalid(_))
        ));
    }
}
