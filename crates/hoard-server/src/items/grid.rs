//! The grids of All, the Inbox, the Trash, a tag and a collection: a place's items fetched
//! by position in a sort, with the place's total, held still by a snapshot
//! (docs/design/server.md, "Grids"). How each sort orders is [`super::order`]'s.
//!
//! Each query of All, the Inbox and the Trash in its default sort (`added:desc`,
//! `added:asc`, the Trash's `trashed`) is served by one of the partial indexes of
//! migration 0012, a tag's by the key of `item_tags`, and a collection's by the key or
//! the order index of `collection_items`, which the tests check with
//! `EXPLAIN QUERY PLAN`. Any other sort is ordered in a temporary B-tree.

use hoard_api::{
    CollectionId, FieldValue, GridAnswer, GridIds, GridItem, GridOnly, GridRange, ItemId, Kind,
    Sort, TagId,
};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};

use super::order::{self, Ordering, Snapshot};
use super::{Actor, Error, kind_from_column, optional_unsigned};
use crate::search::compile::bind;

/// The greatest `limit` of a range of items.
pub const MAX_LIMIT: u32 = 500;

/// The `limit` of a range of items that names none.
pub const DEFAULT_LIMIT: u32 = 100;

/// The greatest `limit` of a range of IDs.
pub const MAX_IDS: u32 = 10_000;

/// The `limit` of a range of IDs that names none.
pub const DEFAULT_IDS: u32 = 1_000;

/// The columns of a range of items, before the ordering's value.
const ITEM_COLUMNS: &str = "items.id, items.title, items.sensitive";

/// The column of a range of IDs.
const ID_COLUMNS: &str = "items.id";

/// The `limit` of a range that asks for `only`: the one asked for, or its default. The
/// reason when it is out of bounds.
pub(crate) fn checked_limit(only: Option<GridOnly>, limit: Option<u32>) -> Result<u32, String> {
    let (default, max) = match only {
        None => (DEFAULT_LIMIT, MAX_LIMIT),
        Some(GridOnly::Ids) => (DEFAULT_IDS, MAX_IDS),
    };
    let limit = limit.unwrap_or(default);
    if limit == 0 || limit > max {
        return Err(format!("limit is from 1 to {max}"));
    }
    Ok(limit)
}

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
    /// Every untrashed item in the regular collection itself, not the collections
    /// beneath it.
    Collection(CollectionId),
}

impl Place {
    /// The place's default sort.
    pub fn default_sort(self) -> Sort {
        match self {
            Place::All | Place::Inbox | Place::Tag(_) => Sort::added_newest(),
            Place::Collection(_) => Sort::Collection,
            Place::Trash => Sort::Trashed { descending: true },
        }
    }

    /// Whether the place offers `sort`: every place offers every field sort and random, a
    /// regular collection also `collection`, the Trash also `trashed`.
    fn offers(self, sort: &Sort) -> bool {
        match sort {
            Sort::Field { .. } | Sort::Random { .. } => true,
            Sort::Collection => matches!(self, Place::Collection(_)),
            Sort::Trashed { .. } => self == Place::Trash,
        }
    }

    /// The condition for an item to be in the place, its terms those of the place's partial
    /// index, for the planner to match.
    fn condition(self, place_parameter: &str) -> String {
        match self {
            Place::All => "items.trashed_at IS NULL AND items.processing = 0".into(),
            Place::Inbox => {
                "items.trashed_at IS NULL AND items.inbox = 1 AND items.processing = 0".into()
            }
            Place::Trash => "items.trashed_at IS NOT NULL AND items.processing = 0".into(),
            Place::Tag(_) => format!(
                "items.trashed_at IS NULL AND items.processing = 0 \
                 AND items.id IN (SELECT item_id FROM item_tags WHERE tag_id = {place_parameter})"
            ),
            Place::Collection(_) => format!(
                "items.trashed_at IS NULL AND items.processing = 0 \
                 AND items.id IN (SELECT item_id FROM collection_items WHERE collection_id = {place_parameter})"
            ),
        }
    }

    /// The ID of the tag or collection, which is bound as a parameter.
    fn bound_id(self) -> Option<i64> {
        match self {
            Place::Tag(tag) => Some(tag.0),
            Place::Collection(collection) => Some(collection.0),
            Place::All | Place::Inbox | Place::Trash => None,
        }
    }
}

/// What a range asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridRequest {
    pub place: Place,
    /// The sort; the place's default when `None`.
    pub sort: Option<Sort>,
    pub offset: u32,
    /// 1 to [`MAX_LIMIT`], or to [`MAX_IDS`] with `only`.
    pub limit: Option<u32>,
    /// The snapshot of an earlier range of the same grid.
    pub until: Option<i64>,
    /// The IDs alone, not the items.
    pub only: Option<GridOnly>,
}

/// The statements of a grid in one place and sort, as `sees_sensitive` sees it. The
/// placeholders are those bound for the place's ID, the snapshot, the range's limit and
/// offset; the ordering's are in its SQL.
struct Statements<'a> {
    place: Place,
    snapshot: Snapshot,
    sees_sensitive: bool,
    place_parameter: Option<&'a str>,
}

impl Statements<'_> {
    /// The column the snapshot reads.
    fn snapshot_column(&self) -> &'static str {
        match self.snapshot {
            Snapshot::Added => "items.added_at",
            Snapshot::Trashed => "items.trashed_at",
            Snapshot::Position => "collection_items.position",
        }
    }

    /// The `FROM` and `WHERE` clauses shared by the range, the count and the snapshot's
    /// query, of [`Statements::conditions`]. In a collection's own order, over
    /// `collection_items` joined to `items`.
    fn clauses(&self, join: &str, bound: Option<&str>) -> String {
        let from = if self.snapshot == Snapshot::Position {
            "collection_items JOIN items ON items.id = collection_items.item_id"
        } else {
            "items"
        };
        format!("FROM {from}{join} WHERE {}", self.conditions(bound))
    }

    /// What holds for an item of the grid: the place, the sensitive filter, and when
    /// `bound` the snapshot.
    fn conditions(&self, bound: Option<&str>) -> String {
        let place_parameter = self.place_parameter.unwrap_or_default();
        let mut text = if self.snapshot == Snapshot::Position {
            format!(
                "collection_items.collection_id = {place_parameter} \
                 AND items.trashed_at IS NULL AND items.processing = 0"
            )
        } else {
            self.place.condition(place_parameter)
        };
        if !self.sees_sensitive {
            text.push_str(" AND items.sensitive = 0");
        }
        if let Some(parameter) = bound {
            text.push_str(&format!(" AND {} <= {parameter}", self.snapshot_column()));
        }
        text
    }

    fn newest(&self) -> String {
        format!(
            "SELECT {column} {} ORDER BY {column} DESC LIMIT 1",
            self.clauses("", None),
            column = self.snapshot_column(),
        )
    }

    fn count(&self, bound: &str) -> String {
        format!("SELECT count(*) {}", self.clauses("", Some(bound)))
    }

    /// The range's query: `columns` of each row, the ordering's value after them unless
    /// they are [`ID_COLUMNS`].
    fn range(
        &self,
        columns: &str,
        ordering: &Ordering,
        bound: &str,
        limit: &str,
        offset: &str,
    ) -> String {
        format!(
            "{} LIMIT {limit} OFFSET {offset}",
            self.ordered(columns, ordering, bound, "")
        )
    }

    /// The range's query without its limit, `and` following its conditions.
    fn ordered(&self, columns: &str, ordering: &Ordering, bound: &str, and: &str) -> String {
        let value = if columns == ID_COLUMNS {
            String::new()
        } else {
            format!(", {}", ordering.value)
        };
        format!(
            "SELECT {columns}{value} {}{and} ORDER BY {}",
            self.clauses(&ordering.join, Some(bound)),
            ordering.order_by,
        )
    }
}

/// The snapshot of a grid in `place` in the sort `resolved`: the Trash's is the newest
/// trashed date in every sort, so that the Trash's index serves its count and its
/// snapshot whatever the sort; the other places' is the sort's own.
fn snapshot_of(place: Place, resolved: &order::Resolved) -> Snapshot {
    if place == Place::Trash {
        Snapshot::Trashed
    } else {
        resolved.snapshot()
    }
}

/// Checks that `place` is there and offers `sort`, or its default when `None`, and
/// answers the sort resolved.
pub(super) fn check(
    connection: &Connection,
    place: Place,
    sort: Option<&Sort>,
) -> Result<order::Resolved, Error> {
    match place {
        Place::Tag(tag) => {
            let exists: bool = connection.query_row(
                "SELECT EXISTS (SELECT 1 FROM tags WHERE id = ?1)",
                [tag.0],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(Error::NoSuchTag);
            }
        }
        Place::Collection(collection) => {
            let smart: Option<bool> = connection
                .query_row(
                    "SELECT smart FROM collections WHERE id = ?1",
                    [collection.0],
                    |row| row.get(0),
                )
                .optional()?;
            match smart {
                None => return Err(Error::NoSuchCollection),
                Some(true) => {
                    return Err(Error::Invalid(
                        "a smart collection's items come from its query".into(),
                    ));
                }
                Some(false) => {}
            }
        }
        Place::All | Place::Inbox | Place::Trash => {}
    }
    let default_sort = place.default_sort();
    let sort = sort.unwrap_or(&default_sort);
    if !place.offers(sort) {
        return Err(Error::Invalid(format!(
            "this place does not offer `{sort}`"
        )));
    }
    order::resolve(connection, sort)?.map_err(Error::Invalid)
}

/// The condition over `items` that holds for exactly what the grid of `place` in `sort`
/// holds for `actor` within the snapshot `until`, its values bound in `parameters`. The
/// place and the sort are checked as [`grid`] checks them.
pub(super) fn holds(
    connection: &Connection,
    place: Place,
    sort: Option<&Sort>,
    until: i64,
    actor: Actor,
    parameters: &mut Vec<Value>,
) -> Result<String, Error> {
    let resolved = check(connection, place, sort)?;
    let place_parameter = place
        .bound_id()
        .map(|id| bind(parameters, Value::Integer(id)));
    let statements = Statements {
        place,
        snapshot: snapshot_of(place, &resolved),
        sees_sensitive: actor.sees_sensitive,
        place_parameter: place_parameter.as_deref(),
    };
    let bound = bind(parameters, Value::Integer(until));
    Ok(if statements.snapshot == Snapshot::Position {
        format!(
            "items.id IN (SELECT items.id {})",
            statements.clauses("", Some(&bound))
        )
    } else {
        statements.conditions(Some(&bound))
    })
}

/// Of the items for which `among`, a condition over `items`, holds, those that the grid of
/// `place` in `sort` holds within the snapshot `until`, in its order. The place and the
/// sort are checked as [`grid`] checks them.
pub(super) fn ids_among(
    connection: &Connection,
    place: Place,
    sort: Option<&Sort>,
    until: i64,
    actor: Actor,
    among: &str,
) -> Result<Vec<ItemId>, Error> {
    let resolved = check(connection, place, sort)?;
    let mut parameters = Vec::new();
    let place_parameter = place
        .bound_id()
        .map(|id| bind(&mut parameters, Value::Integer(id)));
    let statements = Statements {
        place,
        snapshot: snapshot_of(place, &resolved),
        sees_sensitive: actor.sees_sensitive,
        place_parameter: place_parameter.as_deref(),
    };
    let bound = bind(&mut parameters, Value::Integer(until));
    let ordering = resolved.sql(&mut parameters);
    let sql = statements.ordered(ID_COLUMNS, &ordering, &bound, &format!(" AND {among}"));
    Ok(connection
        .prepare(&sql)?
        .query_map(params_from_iter(&parameters), |row| id_from(row, 0))?
        .collect::<Result<_, _>>()?)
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
) -> Result<GridAnswer, Error> {
    let place = request.place;
    let resolved = check(connection, place, request.sort.as_ref())?;
    let limit = checked_limit(request.only, request.limit).map_err(Error::Invalid)?;

    let mut parameters = Vec::new();
    let place_parameter = place
        .bound_id()
        .map(|id| bind(&mut parameters, Value::Integer(id)));
    let statements = Statements {
        place,
        snapshot: snapshot_of(place, &resolved),
        sees_sensitive: actor.sees_sensitive,
        place_parameter: place_parameter.as_deref(),
    };
    let until = match request.until {
        Some(until) => Some(until),
        None => connection
            .prepare_cached(&statements.newest())?
            .query_map(params_from_iter(&parameters), |row| row.get::<_, i64>(0))?
            .next()
            .transpose()?,
    };
    let mut range = GridRange {
        total: 0,
        offset: request.offset,
        sort: resolved.sort.to_string(),
        default_sort: place.default_sort().to_string(),
        until,
        items: vec![],
        unseen: None,
        query: None,
    };
    // No snapshot: the place is empty.
    let Some(until) = until else {
        return Ok(match request.only {
            None => GridAnswer::Range(range),
            Some(GridOnly::Ids) => GridAnswer::Ids(GridIds {
                total: 0,
                offset: request.offset,
                until: None,
                ids: vec![],
            }),
        });
    };

    let bound = bind(&mut parameters, Value::Integer(until));
    let total: i64 = connection
        .prepare_cached(&statements.count(&bound))?
        .query_row(params_from_iter(&parameters), |row| row.get(0))?;
    range.total = u64::try_from(total).unwrap_or(0);

    let ordering = resolved.sql(&mut parameters);
    let limit = bind(&mut parameters, i64::from(limit).into());
    let offset = bind(&mut parameters, i64::from(request.offset).into());
    let parameters = params_from_iter(&parameters);
    if let Some(GridOnly::Ids) = request.only {
        let ids = connection
            .prepare_cached(&statements.range(ID_COLUMNS, &ordering, &bound, &limit, &offset))?
            .query_map(parameters, |row| id_from(row, 0))?
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(GridAnswer::Ids(GridIds {
            total: range.total,
            offset: range.offset,
            until: range.until,
            ids,
        }));
    }
    let rows = connection
        .prepare_cached(&statements.range(ITEM_COLUMNS, &ordering, &bound, &limit, &offset))?
        .query_map(parameters, |row| {
            Ok((
                id_from(row, 0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, bool>(2)?,
                ordering.read(row.get(3)?),
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    range.items = grid_items(connection, rows)?;
    Ok(GridAnswer::Range(range))
}

fn unseen_sql() -> String {
    format!(
        "SELECT EXISTS (SELECT 1 FROM items WHERE {} AND sensitive = 1)",
        Place::Trash.condition("")
    )
}

/// Whether the Trash holds a ready sensitive item that `actor` does not see. It is not
/// bounded by `until`, because an emptying is not. An emptying also deletes processing
/// items, which are not counted here, because no place shows one yet.
pub fn unseen(connection: &Connection, actor: Actor) -> rusqlite::Result<bool> {
    if actor.sees_sensitive {
        return Ok(false);
    }
    connection.query_row(&unseen_sql(), [], |row| row.get(0))
}

/// The grid's items for `rows` of an item's ID, title, sensitivity and sort value, in
/// their order: each with its page count and its first page's default version's kind,
/// file name, duration and blob, and whether that page keeps an original.
pub(crate) fn grid_items(
    connection: &Connection,
    rows: Vec<(ItemId, Option<String>, bool, Option<FieldValue>)>,
) -> rusqlite::Result<Vec<GridItem>> {
    let mut count = connection
        .prepare_cached("SELECT count(*) FROM pages WHERE item_id = ?1 AND pending = 0")?;
    let mut first = connection.prepare_cached(
        "SELECT versions.kind, versions.file_name, versions.duration_ms, versions.blob_id, \
         EXISTS (SELECT 1 FROM versions AS original \
         WHERE original.page_id = pages.id AND original.is_original = 1) \
         FROM pages JOIN versions ON versions.page_id = pages.id AND versions.is_default = 1 \
         WHERE pages.item_id = ?1 ORDER BY pages.position LIMIT 1",
    )?;
    let mut items = Vec::with_capacity(rows.len());
    for (id, title, sensitive, sort_value) in rows {
        let key = id.as_bytes().as_slice();
        let page_count: i64 = count.query_row([key], |row| row.get(0))?;
        let (kind, file_name, duration_ms, file, has_original) = first
            .query_row([key], |row| {
                let kind: String = row.get(0)?;
                Ok((
                    kind_from_column(&kind),
                    row.get::<_, Option<String>>(1)?,
                    optional_unsigned::<u64>(row, 2)?,
                    Some(row.get::<_, String>(3)?),
                    row.get::<_, bool>(4)?,
                ))
            })
            // An item always has a page with a default version; one that does not shows
            // as a bare file rather than failing the whole range.
            .unwrap_or((Kind::Image, None, None, None, false));
        items.push(GridItem {
            id,
            kind,
            title,
            file_name,
            duration_ms,
            file,
            page_count: u32::try_from(page_count).unwrap_or(u32::MAX),
            has_original,
            sensitive,
            sort_value,
        });
    }
    Ok(items)
}

pub(crate) fn id_from(row: &Row<'_>, column: usize) -> rusqlite::Result<ItemId> {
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

    /// [`super::grid`] for a range of items.
    fn grid(
        connection: &Connection,
        request: &GridRequest,
        actor: Actor,
    ) -> Result<GridRange, Error> {
        match super::grid(connection, request, actor)? {
            GridAnswer::Range(range) => Ok(range),
            GridAnswer::Ids(ids) => panic!("IDs answered: {ids:?}"),
        }
    }

    /// The same range as `request`, its IDs alone.
    fn ids(connection: &Connection, request: &GridRequest, actor: Actor) -> GridIds {
        let request = GridRequest {
            only: Some(GridOnly::Ids),
            ..request.clone()
        };
        match super::grid(connection, &request, actor).unwrap() {
            GridAnswer::Ids(ids) => ids,
            GridAnswer::Range(range) => panic!("items answered: {range:?}"),
        }
    }

    /// Asserts that the IDs-only range of `request` is the whole range's, without its
    /// items.
    fn assert_ids_are_the_ranges(connection: &Connection, request: &GridRequest, actor: Actor) {
        let range = grid(connection, request, actor).unwrap();
        let answered = ids(connection, request, actor);
        assert_eq!(
            answered,
            GridIds {
                total: range.total,
                offset: range.offset,
                until: range.until,
                ids: range.items.iter().map(|item| item.id).collect(),
            },
            "{request:?}"
        );
    }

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
        items::make_ready(&tx, id).unwrap();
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

    fn ask(place: Place, sort: &str, offset: u32, limit: u32, until: Option<i64>) -> GridRequest {
        GridRequest {
            place,
            sort: Some(sort.parse().unwrap()),
            offset,
            limit: Some(limit),
            until,
            only: None,
        }
    }

    fn int(value: i64) -> Option<FieldValue> {
        Some(FieldValue::Integer(value))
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
        let all = grid(&db, &ask(Place::All, "added:desc", 0, 10, None), SEES).unwrap();
        assert_eq!((titles(&all), all.total), (vec!["b", "a"], 2));
        let inbox = grid(&db, &ask(Place::Inbox, "added:desc", 0, 10, None), SEES).unwrap();
        assert_eq!((titles(&inbox), inbox.total), (vec!["a"], 1));
        let trash = grid(&db, &ask(Place::Trash, "trashed:desc", 0, 10, None), SEES).unwrap();
        assert_eq!((titles(&trash), trash.total), (vec!["c"], 1));
        assert_eq!(trash.items[0].sort_value, int(40));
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
        let range = grid(&db, &ask(Place::All, "added:desc", 0, 10, None), SEES).unwrap();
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
            (item.duration_ms, item.page_count, item.sort_value.clone()),
            (Some(4500), 2, int(10))
        );
        assert_eq!(item.file, Some(BlobId::of(b"a").to_string()));
    }

    #[test]
    fn a_grid_item_names_no_file_when_it_has_no_page() {
        let mut db = new_database();
        add(&mut db, "a", 10);
        db.execute("DELETE FROM pages", []).unwrap();
        let range = grid(&db, &ask(Place::All, "added:desc", 0, 10, None), SEES).unwrap();
        assert_eq!(range.items[0].file, None);
    }

    #[test]
    fn the_orders_are_total_with_ties_broken_by_id_in_the_same_direction() {
        let mut db = new_database();
        let mut ids = vec![];
        for title in ["a", "b", "c"] {
            ids.push(add(&mut db, title, 10));
        }
        ids.sort();
        let newest = grid(&db, &ask(Place::All, "added:desc", 0, 10, None), SEES).unwrap();
        let mut expected = ids.clone();
        expected.reverse();
        assert_eq!(
            newest.items.iter().map(|i| i.id).collect::<Vec<_>>(),
            expected
        );
        let oldest = grid(&db, &ask(Place::All, "added:asc", 0, 10, None), SEES).unwrap();
        assert_eq!(oldest.items.iter().map(|i| i.id).collect::<Vec<_>>(), ids);
    }

    #[test]
    fn ranges_are_by_position_and_past_the_end_they_are_empty() {
        let mut db = new_database();
        for (i, title) in ["a", "b", "c", "d", "e"].into_iter().enumerate() {
            add(&mut db, title, i as i64);
        }
        let range = grid(&db, &ask(Place::All, "added:asc", 1, 2, None), SEES).unwrap();
        assert_eq!(
            (titles(&range), range.total, range.offset),
            (vec!["b", "c"], 5, 1)
        );
        let range = grid(&db, &ask(Place::All, "added:asc", 4, 10, None), SEES).unwrap();
        assert_eq!(titles(&range), vec!["e"]);
        let range = grid(&db, &ask(Place::All, "added:asc", 9, 10, None), SEES).unwrap();
        assert_eq!((titles(&range), range.total), (vec![], 5));
        assert_eq!(
            (range.sort.as_str(), range.default_sort.as_str()),
            ("added:asc", "added:desc")
        );
    }

    #[test]
    fn the_snapshot_is_the_newest_sort_value_and_leaves_out_what_came_after() {
        let mut db = new_database();
        add(&mut db, "a", 10);
        add(&mut db, "b", 20);
        let first = grid(&db, &ask(Place::All, "added:desc", 0, 1, None), SEES).unwrap();
        assert_eq!((first.until, first.total), (Some(20), 2));
        add(&mut db, "c", 30);
        let later = grid(&db, &ask(Place::All, "added:desc", 1, 1, first.until), SEES).unwrap();
        assert_eq!(
            (titles(&later), later.total, later.until),
            (vec!["a"], 2, Some(20))
        );
        let reload = grid(&db, &ask(Place::All, "added:desc", 0, 5, None), SEES).unwrap();
        assert_eq!((reload.total, reload.until), (3, Some(30)));
        // An empty place has no snapshot, and one that is sent is kept.
        let empty = grid(&db, &ask(Place::Trash, "trashed:desc", 0, 5, None), SEES).unwrap();
        assert_eq!((empty.total, empty.until), (0, None));
        let kept = grid(&db, &ask(Place::Trash, "trashed:desc", 0, 5, Some(7)), SEES).unwrap();
        assert_eq!(kept.until, Some(7));
    }

    #[test]
    fn in_the_trash_the_snapshot_is_of_when_items_were_trashed() {
        let mut db = new_database();
        let a = add(&mut db, "a", 10);
        let b = add(&mut db, "b", 20);
        update(&db, a, "trashed_at = 100");
        let first = grid(&db, &ask(Place::Trash, "trashed:desc", 0, 5, None), SEES).unwrap();
        assert_eq!(first.until, Some(100));
        // b is trashed after the snapshot, though it was added long before.
        update(&db, b, "trashed_at = 200");
        let later = grid(
            &db,
            &ask(Place::Trash, "trashed:desc", 0, 5, first.until),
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
        for (place, sort) in [(Place::All, "added:desc"), (Place::Inbox, "added:desc")] {
            let blind = grid(&db, &ask(place, sort, 0, 5, None), BLIND).unwrap();
            assert_eq!(
                (titles(&blind), blind.total, blind.until),
                (vec!["a"], 1, Some(10))
            );
            let seeing = grid(&db, &ask(place, sort, 0, 5, None), SEES).unwrap();
            assert_eq!(
                (titles(&seeing), seeing.total, seeing.until),
                (vec!["b", "a"], 2, Some(20))
            );
        }
        update(&db, hidden, "trashed_at = 50");
        let blind = grid(&db, &ask(Place::Trash, "trashed:desc", 0, 5, None), BLIND).unwrap();
        assert_eq!((blind.total, blind.until), (0, None));
        let seeing = grid(&db, &ask(Place::Trash, "trashed:desc", 0, 5, None), SEES).unwrap();
        assert_eq!((seeing.total, seeing.until), (1, Some(50)));
    }

    #[test]
    fn an_item_says_whether_it_is_sensitive() {
        let mut db = new_database();
        add(&mut db, "a", 10);
        let hidden = add(&mut db, "b", 20);
        update(&db, hidden, "sensitive = 1");
        let said = |actor| -> Vec<bool> {
            grid(&db, &ask(Place::All, "added:asc", 0, 5, None), actor)
                .unwrap()
                .items
                .iter()
                .map(|item| item.sensitive)
                .collect()
        };
        assert_eq!(said(SEES), [false, true]);
        assert_eq!(said(BLIND), [false]);
    }

    #[test]
    fn unseen_is_of_ready_sensitive_items_in_the_trash_that_the_actor_does_not_see() {
        let mut db = new_database();
        let a = add(&mut db, "a", 10);
        let b = add(&mut db, "b", 20);
        // Sensitive and not trashed, and trashed and not sensitive.
        update(&db, a, "sensitive = 1");
        update(&db, b, "trashed_at = 30");
        assert!(!unseen(&db, BLIND).unwrap());
        // Sensitive and trashed, but still processing.
        update(&db, a, "trashed_at = 40, processing = 1");
        assert!(!unseen(&db, BLIND).unwrap());
        update(&db, a, "processing = 0");
        assert!(unseen(&db, BLIND).unwrap());
        assert!(!unseen(&db, SEES).unwrap());
    }

    #[test]
    fn unseen_is_served_by_the_trashs_index() {
        let db = new_database();
        let plan: Vec<String> = db
            .prepare(&format!("EXPLAIN QUERY PLAN {}", unseen_sql()))
            .unwrap()
            .query_map([], |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            plan.iter()
                .any(|line| line.contains("items_trash_by_trashed")),
            "{plan:?}"
        );
    }

    #[test]
    fn the_ids_of_a_range_are_the_whole_ranges() {
        let mut db = new_database();
        let items: Vec<ItemId> = ["c", "a", "d", "b", "e"]
            .into_iter()
            .enumerate()
            .map(|(i, title)| add(&mut db, title, i as i64))
            .collect();
        update(&db, items[3], "sensitive = 1");
        let tx = db.transaction().unwrap();
        let collection = crate::collections::create(
            &tx,
            &hoard_api::NewCollection {
                name: "c".into(),
                parent: None,
                smart: None,
            },
            1,
        )
        .unwrap();
        tx.commit().unwrap();
        for (position, item) in items.iter().rev().enumerate() {
            file(&db, collection, *item, position as i64);
        }
        // A custom field, which one item has no value for.
        db.execute(
            "INSERT INTO fields (id, key, key_folded, name, name_folded, type, created_at) \
             VALUES (1, 'note', 'note', 'Note', 'note', 'text', 1)",
            [],
        )
        .unwrap();
        for (item, note) in items.iter().zip(["m", "z", "a", "k"]) {
            db.execute(
                "INSERT INTO item_fields (item_id, field_id, text_value) VALUES (?1, 1, ?2)",
                rusqlite::params![item.as_bytes().as_slice(), note],
            )
            .unwrap();
        }
        for actor in [SEES, BLIND] {
            for (place, sort) in [
                (Place::All, "added:desc"),
                (Place::All, "title:asc"),
                (Place::All, "random:5"),
                (Place::All, "note:asc"),
                (Place::Collection(collection), "collection"),
            ] {
                for request in [
                    ask(place, sort, 0, 10, None),
                    ask(place, sort, 1, 2, Some(3)),
                    ask(place, sort, 9, 2, None),
                ] {
                    assert_ids_are_the_ranges(&db, &request, actor);
                }
            }
            // An empty place answers no snapshot and no IDs.
            assert_ids_are_the_ranges(&db, &ask(Place::Trash, "trashed:desc", 0, 5, None), actor);
        }
    }

    #[test]
    fn the_limit_depends_on_what_is_asked_for() {
        assert_eq!(checked_limit(None, None), Ok(100));
        assert_eq!(checked_limit(None, Some(500)), Ok(500));
        assert!(checked_limit(None, Some(501)).is_err());
        assert!(checked_limit(None, Some(0)).is_err());
        let only = Some(GridOnly::Ids);
        assert_eq!(checked_limit(only, None), Ok(1_000));
        assert_eq!(checked_limit(only, Some(10_000)), Ok(10_000));
        assert!(checked_limit(only, Some(10_001)).is_err());
        assert!(checked_limit(only, Some(0)).is_err());
    }

    /// A database of `count` ready items with no pages, which a range of IDs does not
    /// read.
    fn many(count: u32) -> Connection {
        let db = new_database();
        db.execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1) \
             INSERT INTO items (id, added_at, changed_at) \
             SELECT CAST(printf('%016d', i) AS BLOB), i, i FROM n",
            [count],
        )
        .unwrap();
        db
    }

    #[test]
    fn a_range_of_ids_is_longer_than_a_range_of_items_can_be() {
        let db = many(1_200);
        for (limit, answered) in [(None, 1_000), (Some(1_100), 1_100)] {
            let request = GridRequest {
                limit,
                ..ask(Place::All, "added:desc", 0, 1, None)
            };
            let range = ids(&db, &request, SEES);
            assert_eq!((range.ids.len(), range.total), (answered, 1_200));
        }
    }

    #[test]
    fn a_searchs_range_of_ids_is_longer_than_a_range_of_items_can_be() {
        let db = many(1_200);
        for (limit, answered) in [(None, 1_000), (Some(1_100), 1_100)] {
            let request = crate::search::SearchRequest {
                query: String::new(),
                scope: hoard_api::SearchScope::All,
                utc_offset: 0,
                sort: None,
                saved_sort: None,
                offset: 0,
                limit,
                until: None,
                only: Some(GridOnly::Ids),
            };
            let GridAnswer::Ids(range) = crate::search::search(&db, &request, SEES).unwrap() else {
                panic!("items answered");
            };
            assert_eq!((range.ids.len(), range.total), (answered, 1_200));
        }
    }

    #[test]
    fn what_is_not_valid_is_refused() {
        let db = new_database();
        for bad in [
            ask(Place::All, "added:desc", 0, 0, None),
            ask(Place::All, "added:desc", 0, 501, None),
            ask(Place::All, "trashed:desc", 0, 5, None),
            ask(Place::Trash, "collection", 0, 5, None),
            ask(Place::All, "nope:asc", 0, 5, None),
            ask(Place::All, "text:asc", 0, 5, None),
        ] {
            assert!(
                matches!(grid(&db, &bad, SEES), Err(Error::Invalid(_))),
                "{bad:?}"
            );
        }
        assert!(grid(&db, &ask(Place::All, "added:desc", 0, 500, None), SEES).is_ok());
    }

    /// The statements of a grid of `place` in `sort` as `sees` sees it, the snapshot's,
    /// the count's and the range's, each with its plan.
    fn plans(db: &Connection, place: Place, sort: &str, sees: bool) -> Vec<(String, Vec<String>)> {
        let resolved = order::resolve(db, &sort.parse().unwrap()).unwrap().unwrap();
        let mut parameters = Vec::new();
        let place_parameter = place
            .bound_id()
            .map(|id| bind(&mut parameters, Value::Integer(id)));
        let statements = Statements {
            place,
            snapshot: snapshot_of(place, &resolved),
            sees_sensitive: sees,
            place_parameter: place_parameter.as_deref(),
        };
        let bound = bind(&mut parameters, Value::Integer(0));
        let ordering = resolved.sql(&mut parameters);
        let limit = bind(&mut parameters, Value::Integer(1));
        let offset = bind(&mut parameters, Value::Integer(0));
        [
            statements.newest(),
            statements.count(&bound),
            statements.range(ITEM_COLUMNS, &ordering, &bound, &limit, &offset),
            statements.range(ID_COLUMNS, &ordering, &bound, &limit, &offset),
        ]
        .into_iter()
        .map(|sql| {
            let mut statement = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            // Each statement binds a first part of the parameters, each once.
            let used = &parameters[..sql.matches('?').count()];
            let plan: Vec<String> = statement
                .query_map(params_from_iter(used), |row| row.get(3))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            (sql, plan)
        })
        .collect()
    }

    /// Every query of All, the Inbox and the Trash in its default sorts is served by an
    /// index of migration 0012: nothing scans `items` without one, and no order is made
    /// in a temporary B-tree.
    #[test]
    fn every_query_in_a_default_sort_is_served_by_an_index() {
        let db = new_database();
        let mut checked = 0;
        for (place, sorts, index) in [
            (
                Place::All,
                ["added:desc", "added:asc"],
                "items_all_by_added",
            ),
            (
                Place::Inbox,
                ["added:desc", "added:asc"],
                "items_inbox_by_added",
            ),
            (
                Place::Trash,
                ["trashed:desc", "trashed:asc"],
                "items_trash_by_trashed",
            ),
        ] {
            for sort in sorts {
                for sees in [false, true] {
                    for (sql, plan) in plans(&db, place, sort, sees) {
                        assert!(!plan.is_empty(), "{sql}");
                        for line in &plan {
                            assert!(!line.contains("TEMP B-TREE"), "{sql}\n{plan:?}");
                            assert!(line.contains("USING"), "{sql}\n{plan:?}");
                            assert!(line.contains(index), "{sql}\n{plan:?}");
                        }
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(checked, 3 * 2 * 2 * 4);
    }

    /// The Trash's snapshot and count in a field sort are served by the Trash's index
    /// (issue #93), whatever the sort.
    #[test]
    fn the_trashs_snapshot_and_count_in_a_field_sort_use_its_index() {
        let db = new_database();
        for sort in ["title:asc", "random:5", "added:desc"] {
            let plans = plans(&db, Place::Trash, sort, false);
            for (sql, plan) in &plans[..2] {
                assert!(sql.contains("trashed_at"), "{sql}");
                assert!(!sql.contains("added_at"), "{sql}");
                assert!(
                    plan.iter()
                        .any(|line| line.contains("items_trash_by_trashed")),
                    "{sql}\n{plan:?}"
                );
                for line in plan {
                    assert!(!line.contains("TEMP B-TREE"), "{sql}\n{plan:?}");
                    assert!(!line.starts_with("SCAN"), "{sql}\n{plan:?}");
                }
            }
        }
    }

    /// Any other sort is ordered in a temporary B-tree, which is accepted (issue #85),
    /// and still reads a place's items by its index.
    #[test]
    fn another_sort_takes_a_temporary_b_tree() {
        let db = new_database();
        for sort in ["title:asc", "random:5", "added:desc"] {
            for (sql, plan) in &plans(&db, Place::Trash, sort, false)[2..] {
                assert!(
                    plan.iter().any(|line| line.contains("TEMP B-TREE")),
                    "{sql}\n{plan:?}"
                );
                assert!(
                    plan.iter()
                        .any(|line| line.contains("items_trash_by_trashed")),
                    "{sql}\n{plan:?}"
                );
            }
        }
    }

    /// A tag's queries start from the tag's pairs in the key of `item_tags`, and read no
    /// row of `items` that does not carry the tag. Ordering them takes a temporary B-tree,
    /// which this place accepts (docs/design/server.md, "Grids").
    #[test]
    fn a_tags_queries_are_served_by_the_key_of_its_pairs() {
        let db = new_database();
        let place = Place::Tag(TagId(7));
        for sort in ["added:desc", "added:asc"] {
            for sees in [false, true] {
                for (sql, plan) in plans(&db, place, sort, sees) {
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
        let request = |tag, sort| ask(Place::Tag(tag), sort, 0, 10, None);
        let seeing = grid(&db, &request(parent, "added:desc"), SEES).unwrap();
        assert_eq!(
            (titles(&seeing), seeing.total, seeing.until),
            (vec!["d", "b", "a"], 3, Some(40))
        );
        let blind = grid(&db, &request(parent, "added:asc"), BLIND).unwrap();
        assert_eq!(
            (titles(&blind), blind.total, blind.until),
            (vec!["a", "b"], 2, Some(20))
        );
        assert_eq!(blind.default_sort, "added:desc");
        let child_only = grid(&db, &request(child, "added:desc"), SEES).unwrap();
        assert_eq!(titles(&child_only), ["a"]);
        let bounded = grid(
            &db,
            &ask(Place::Tag(parent), "added:desc", 0, 10, Some(10)),
            SEES,
        )
        .unwrap();
        assert_eq!((titles(&bounded), bounded.total), (vec!["a"], 1));
        assert!(matches!(
            grid(&db, &request(TagId(99), "added:desc"), SEES),
            Err(Error::NoSuchTag)
        ));
        assert!(matches!(
            grid(&db, &request(parent, "trashed:desc"), SEES),
            Err(Error::Invalid(_))
        ));
    }

    /// The plan of every query of a collection's grid in each of `sorts`.
    fn collection_plans(sorts: &[&str]) -> Vec<(String, Vec<String>)> {
        let db = new_database();
        let place = Place::Collection(CollectionId(7));
        let mut all = vec![];
        for sort in sorts {
            for sees in [false, true] {
                all.extend(plans(&db, place, sort, sees));
            }
        }
        all
    }

    /// A collection's own order reads the pairs of the collection by the order index, in
    /// order, with no temporary B-tree, and `items` only by its ID.
    #[test]
    fn a_collections_own_order_is_served_by_the_order_index() {
        for (sql, plan) in collection_plans(&["collection"]) {
            assert!(
                plan.iter()
                    .any(|line| line.starts_with("SEARCH collection_items USING")
                        && (line.contains("collection_items_in_order")
                            || line.contains("PRIMARY KEY"))),
                "{sql}\n{plan:?}"
            );
            for line in &plan {
                assert!(!line.contains("TEMP B-TREE"), "{sql}\n{plan:?}");
                assert!(!line.starts_with("SCAN"), "{sql}\n{plan:?}");
            }
        }
    }

    /// In the added orders a collection's queries start from its pairs in the key of
    /// `collection_items` (by its key or its order index) and read no row of `items` that is not in it. Ordering them
    /// takes a temporary B-tree, accepted as for a tag.
    #[test]
    fn a_collections_added_orders_start_from_the_key_of_its_pairs() {
        for (sql, plan) in collection_plans(&["added:desc", "added:asc"]) {
            assert!(
                plan.iter()
                    .any(|line| line.starts_with("SEARCH collection_items USING")
                        && line.ends_with("(collection_id=?)")),
                "{sql}\n{plan:?}"
            );
            for line in &plan {
                assert!(!line.starts_with("SCAN"), "{sql}\n{plan:?}");
            }
        }
    }

    fn file(connection: &Connection, collection: CollectionId, item: ItemId, position: i64) {
        connection
            .execute(
                "INSERT INTO collection_items (collection_id, item_id, position, added_at) \
                 VALUES (?1, ?2, ?3, 0)",
                rusqlite::params![collection.0, item.as_bytes().as_slice(), position],
            )
            .unwrap();
    }

    #[test]
    fn a_collections_grid_holds_its_own_untrashed_items_in_its_own_order() {
        let mut db = new_database();
        let a = add(&mut db, "a", 10);
        let b = add(&mut db, "b", 20);
        let c = add(&mut db, "c", 30);
        let d = add(&mut db, "d", 40);
        let e = add(&mut db, "e", 50);
        update(&db, c, "trashed_at = 60");
        update(&db, d, "sensitive = 1");
        let tx = db.transaction().unwrap();
        let top = crate::collections::create(
            &tx,
            &hoard_api::NewCollection {
                name: "top".into(),
                parent: None,
                smart: None,
            },
            1,
        )
        .unwrap();
        let inner = crate::collections::create(
            &tx,
            &hoard_api::NewCollection {
                name: "inner".into(),
                parent: Some(top),
                smart: None,
            },
            1,
        )
        .unwrap();
        let smart = crate::collections::create(
            &tx,
            &hoard_api::NewCollection {
                name: "smart".into(),
                parent: None,
                smart: Some(hoard_api::SmartQuery {
                    query: String::new(),
                    sort: None,
                }),
            },
            1,
        )
        .unwrap();
        tx.commit().unwrap();
        // Filed out of the order they were added in.
        for (item, position) in [(e, 1000), (a, 2000), (c, 3000), (d, 4000), (b, 5000)] {
            file(&db, top, item, position);
        }
        file(&db, inner, a, 1000);
        let request = |sort| ask(Place::Collection(top), sort, 0, 10, None);
        let own = grid(&db, &request("collection"), SEES).unwrap();
        assert_eq!(
            (titles(&own), own.total, own.until),
            (vec!["e", "a", "d", "b"], 4, Some(5000))
        );
        assert_eq!(
            own.items
                .iter()
                .map(|item| item.sort_value.clone())
                .collect::<Vec<_>>(),
            [int(1000), int(2000), int(4000), int(5000)]
        );
        assert_eq!(
            (own.sort.as_str(), own.default_sort.as_str()),
            ("collection", "collection")
        );
        let blind = grid(&db, &request("collection"), BLIND).unwrap();
        assert_eq!(
            (titles(&blind), blind.total, blind.until),
            (vec!["e", "a", "b"], 3, Some(5000))
        );
        let newest = grid(&db, &request("added:desc"), SEES).unwrap();
        assert_eq!(
            (titles(&newest), newest.until),
            (vec!["e", "d", "b", "a"], Some(50))
        );
        let oldest = grid(&db, &request("added:asc"), BLIND).unwrap();
        assert_eq!(titles(&oldest), ["a", "b", "e"]);
        // The collection itself, not the ones beneath it.
        let child = grid(
            &db,
            &ask(Place::Collection(inner), "collection", 0, 10, None),
            SEES,
        )
        .unwrap();
        assert_eq!(titles(&child), ["a"]);
        // The snapshot leaves out what is filed after it, and a range is a range.
        let first = grid(
            &db,
            &ask(Place::Collection(top), "collection", 0, 2, None),
            SEES,
        )
        .unwrap();
        assert_eq!((titles(&first), first.until), (vec!["e", "a"], Some(5000)));
        let f = add(&mut db, "f", 70);
        file(&db, top, f, 6000);
        let later = grid(
            &db,
            &ask(Place::Collection(top), "collection", 2, 5, first.until),
            SEES,
        )
        .unwrap();
        assert_eq!((titles(&later), later.total), (vec!["d", "b"], 4));
        // Errors.
        assert!(matches!(
            grid(
                &db,
                &ask(
                    Place::Collection(CollectionId(99)),
                    "collection",
                    0,
                    5,
                    None
                ),
                SEES
            ),
            Err(Error::NoSuchCollection)
        ));
        assert!(matches!(
            grid(
                &db,
                &ask(Place::Collection(smart), "collection", 0, 5, None),
                SEES
            ),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            grid(&db, &request("trashed:desc"), SEES),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            grid(&db, &ask(Place::All, "collection", 0, 5, None), SEES),
            Err(Error::Invalid(_))
        ));
    }
}
