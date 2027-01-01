//! Collections: a tree of regular ones, which hold items in a manual order, and smart ones,
//! which store a query and a sort (docs/design/data-model.md, "Collections"). The queries
//! run inside `Database::read` and `Database::write`, as docs/design/server.md describes,
//! and every one that counts or changes items applies the sensitive filter
//! (docs/design/auth.md#sensitive-items).
//!
//! Collections and the items of a collection are both kept in an order of integer
//! positions with gaps ([`GAP`]); see [`place`].

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::Hash;

use hoard_api::{
    Collection, CollectionChange, CollectionId, CollectionItemsChange, CollectionItemsChanged,
    CollectionKind, CollectionPlace, CollectionRange, CollectionRef, CollectionSummary,
    CollectionsMove, ErrorCode, FileItems, ItemId, ItemPosition, ItemsMove, MoveTo, NewCollection,
    POSITIONS, QueryMistake, Refile, SELECTION_IDS, Selection,
};
use rusqlite::types::{FromSql, Value};
use rusqlite::{Connection, OptionalExtension, ToSql, Transaction, params};

use crate::api::ApiFailure;
use crate::items::grid::id_from;
use crate::items::selection::{
    self, Changed, Edited, Resolved, edited_in_named_order, edited_in_order, seen,
};
use crate::items::{self, Actor, State};
use crate::names::{Invalid as InvalidName, fold};
use crate::search::compile::bind;
use crate::search::{self, names};

/// The distance between neighbouring positions when they are made or renumbered.
pub const GAP: i64 = 1024;

/// The greatest `limit` of a range of collections.
pub const MAX_LIMIT: u32 = 500;

/// Why a change to collections was refused, or failed.
#[derive(Debug)]
pub enum Error {
    /// No such collection.
    NotFound,
    /// The change is not valid, as the message says.
    Invalid(String),
    /// Another collection in the same parent has the name, ignoring case.
    NameTaken,
    /// The name of this collection, one of those a move of several moved, is taken in
    /// the parent it was moved to.
    Taken(CollectionId),
    /// A smart collection's query has these mistakes.
    Mistakes(Vec<QueryMistake>),
    Database(rusqlite::Error),
}

impl From<InvalidName> for Error {
    fn from(invalid: InvalidName) -> Self {
        Error::Invalid(invalid.0)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Error::Database(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotFound => f.write_str("no such collection"),
            Error::Invalid(why) => f.write_str(why),
            Error::NameTaken | Error::Taken(_) => {
                f.write_str("another collection in that place has that name")
            }
            Error::Mistakes(_) => f.write_str("the query has mistakes"),
            Error::Database(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<Error> for ApiFailure {
    fn from(error: Error) -> Self {
        match error {
            Error::NotFound => ApiFailure::new(ErrorCode::NotFound, error.to_string()),
            Error::Invalid(_) => ApiFailure::new(ErrorCode::InvalidRequest, error.to_string()),
            Error::NameTaken => ApiFailure::new(ErrorCode::NameTaken, error.to_string()),
            Error::Taken(collection) => {
                ApiFailure::new(ErrorCode::NameTaken, error.to_string()).with_collection(collection)
            }
            Error::Mistakes(mistakes) => ApiFailure::invalid_query(mistakes),
            Error::Database(error) => error.into(),
        }
    }
}

/// A collection's name as it is kept: a name as `names::valid_name` has it, without `/`,
/// which separates the levels of a path in a query's `in:`.
fn valid_name(text: &str) -> Result<String, Error> {
    let name = crate::names::valid_name(text)?;
    if name.contains('/') {
        return Err(Error::Invalid("a collection's name cannot hold /".into()));
    }
    Ok(name)
}

/// Refuses a smart collection's query that has mistakes against the library as it is.
fn check_query(connection: &Connection, query: &str) -> Result<(), Error> {
    match search::check(connection, query, 0) {
        Ok(_) => Ok(()),
        Err(search::Error::Mistakes(mistakes)) => Err(Error::Mistakes(mistakes)),
        Err(search::Error::Database(error)) => Err(Error::Database(error)),
        Err(error) => Err(Error::Invalid(error.to_string())),
    }
}

/// A smart collection's stored query and sort; `None` for a regular collection or none.
pub fn smart_query(
    connection: &Connection,
    id: CollectionId,
) -> rusqlite::Result<Option<(String, Option<String>)>> {
    connection
        .query_row(
            "SELECT query, sort FROM collections WHERE id = ?1 AND smart = 1",
            [id.0],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
}

/// Refuses a smart collection's sort that does not parse, names a key the library does
/// not have, or is one a search does not offer (`collection`, `trashed`). The sort it
/// answers is the one to store, in the library's spelling.
fn check_sort(connection: &Connection, sort: &str) -> Result<String, Error> {
    let sort = sort.parse::<hoard_api::Sort>().map_err(Error::Invalid)?;
    let resolved = search::resolve_sort(connection, &sort)?.map_err(Error::Invalid)?;
    Ok(resolved.sort.to_string())
}

/// Rewrites every smart collection's saved sort that names the field whose key folded
/// to `old_folded` so that it names `new_key`. A sort that does not parse, or names
/// another key, is left alone.
pub fn rename_sort_key(tx: &Connection, old_folded: &str, new_key: &str) -> rusqlite::Result<()> {
    let saved = tx
        .prepare("SELECT id, sort FROM collections WHERE smart = 1 AND sort IS NOT NULL")?
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, text) in saved {
        let Ok(hoard_api::Sort::Field { key, descending }) = text.parse::<hoard_api::Sort>() else {
            continue;
        };
        if fold(&key) != old_folded {
            continue;
        }
        let renamed = hoard_api::Sort::Field {
            key: new_key.to_owned(),
            descending,
        };
        tx.execute(
            "UPDATE collections SET sort = ?2 WHERE id = ?1",
            params![id, renamed.to_string()],
        )?;
    }
    Ok(())
}

// The order.

/// A table whose rows are kept in an order within a scope.
struct Ordered {
    table: &'static str,
    /// The column that names a row within its scope.
    key: &'static str,
    /// The column that says which scope a row is in.
    scope: &'static str,
}

/// The collections, in the order among their siblings; the scope is the parent, null at
/// the top level.
const COLLECTIONS: Ordered = Ordered {
    table: "collections",
    key: "id",
    scope: "parent_id",
};

/// The items of a collection, in the order of the collection; the scope is the collection.
const ITEMS: Ordered = Ordered {
    table: "collection_items",
    key: "item_id",
    scope: "collection_id",
};

/// Rows whose position a write changed, each with the one it had.
type Had<K> = Vec<(K, i64)>;

/// The position after every one of the scope's rows.
fn end_position(tx: &Connection, of: &Ordered, scope: Option<i64>) -> rusqlite::Result<i64> {
    let greatest: Option<i64> = tx.query_row(
        &format!(
            "SELECT max(position) FROM {} WHERE {} IS ?1",
            of.table, of.scope
        ),
        [scope],
        |row| row.get(0),
    )?;
    Ok(greatest.map_or(GAP, |greatest| greatest + GAP))
}

/// `count` positions strictly between `below` and `above`, evenly spaced, or `None` when
/// there is no room for them. With nothing below, they are a gap apart.
fn between(below: Option<i64>, above: i64, count: usize) -> Option<Vec<i64>> {
    let count = i64::try_from(count).ok()?;
    let below = below.unwrap_or(above - GAP * (count + 1));
    let step = (above - below) / (count + 1);
    (step >= 1).then(|| (1..=count).map(|n| below + step * n).collect())
}

/// Reads the scope's rows before the row `at`, given with its position, or all of them when
/// it is `None`, nearest first, each with its position, until `more` answers that it wants
/// no more. It reads as it goes, so `more` writes nothing.
fn rows_before<K>(
    tx: &Connection,
    of: &Ordered,
    scope: Option<i64>,
    at: Option<(i64, &K)>,
    mut more: impl FnMut(i64, K) -> bool,
) -> rusqlite::Result<()>
where
    K: ToSql + FromSql,
{
    let (table, key, scope_column) = (of.table, of.key, of.scope);
    let before = match at {
        Some(_) => format!("AND (position, {key}) < (?2, ?3)"),
        None => String::new(),
    };
    let mut statement = tx.prepare(&format!(
        "SELECT position, {key} FROM {table} WHERE {scope_column} IS ?1 {before} \
         ORDER BY position DESC, {key} DESC"
    ))?;
    let mut rows = match at {
        Some((position, key)) => statement.query(params![scope, position, key])?,
        None => statement.query([scope])?,
    };
    while let Some(row) = rows.next()? {
        if !more(row.get(0)?, row.get(1)?) {
            break;
        }
    }
    Ok(())
}

/// The position of the scope's row `key`.
fn position_of<K: ToSql>(
    tx: &Connection,
    of: &Ordered,
    scope: Option<i64>,
    key: &K,
) -> rusqlite::Result<i64> {
    tx.prepare_cached(&format!(
        "SELECT position FROM {} WHERE {} IS ?1 AND {} = ?2",
        of.table, of.scope, of.key
    ))?
    .query_row(params![scope, key], |row| row.get(0))
}

/// Gives the scope's row `key` the position.
fn set_position<K: ToSql>(
    tx: &Connection,
    of: &Ordered,
    scope: Option<i64>,
    key: &K,
    position: i64,
) -> rusqlite::Result<()> {
    tx.prepare_cached(&format!(
        "UPDATE {} SET position = ?3 WHERE {} IS ?1 AND {} = ?2",
        of.table, of.scope, of.key
    ))?
    .execute(params![scope, key, position])?;
    Ok(())
}

/// Room for `count` rows before the row `at`, given with its position, or after every other
/// row when it is `None`: their positions, in order. The rows of `moving` are taken for
/// gone, being those the room is for, or none when it is for new ones.
///
/// The positions are taken between the row before and `at`; when there is no room there,
/// the rows before `at` are renumbered downward from it, below the room, and answered with
/// the positions they had. They and the room are half a gap apart, so that rows a gap apart
/// take up the shift, and it ends at the first row that is low enough already. So no row
/// after `at` is touched and no row ever takes a greater position (a snapshot's bound is a
/// position).
fn room<K>(
    tx: &Connection,
    of: &Ordered,
    scope: Option<i64>,
    count: usize,
    at: Option<(i64, &K)>,
    moving: &HashSet<&K>,
) -> rusqlite::Result<(Vec<i64>, Had<K>)>
where
    K: ToSql + FromSql + Eq + Hash,
{
    let mut below = None;
    rows_before(tx, of, scope, at, |position, key| {
        let other = !moving.contains(&key);
        if other {
            below = Some(position);
        }
        !other
    })?;
    let Some((above, _)) = at else {
        let below = below.unwrap_or(0);
        let positions = (1..).map(|n| below + GAP * n).take(count).collect();
        return Ok((positions, vec![]));
    };
    if let Some(positions) = between(below, above, count) {
        return Ok((positions, vec![]));
    }

    const STEP: i64 = GAP / 2;
    let mut positions: Vec<i64> = (1..).map(|n| above - STEP * n).take(count).collect();
    positions.reverse();
    let lowest = positions.first().copied().unwrap_or(above);
    let mut below = lowest;
    let mut renumbered = Vec::new();
    rows_before(tx, of, scope, at, |position, key| {
        if moving.contains(&key) {
            return true;
        }
        below -= STEP;
        let lower = below < position;
        if lower {
            renumbered.push((key, position));
        }
        lower
    })?;
    for ((key, _), n) in renumbered.iter().zip(1..) {
        set_position(tx, of, scope, key, lowest - STEP * n)?;
    }
    Ok((positions, renumbered))
}

/// Puts `moved`, rows of `of` in `scope`, in the order given, before the row `before`, or
/// after every other row when it is `None`. Answers every row whose position that changed,
/// those renumbered to make [`room`] among them, each with the position it had: putting
/// those back restores the order. When the rows are in that place already, nothing is
/// written and none is answered.
fn place<K>(
    tx: &Connection,
    of: &Ordered,
    scope: Option<i64>,
    moved: &[K],
    before: Option<&K>,
) -> rusqlite::Result<Had<K>>
where
    K: ToSql + FromSql + Clone + Eq + Hash,
{
    if moved.is_empty() {
        return Ok(vec![]);
    }
    let at = match before {
        Some(before) => Some((position_of(tx, of, scope, before)?, before)),
        None => None,
    };
    // How many of them, from the first, are not found in their place.
    let mut astray = moved.len();
    rows_before(tx, of, scope, at, |_, key| {
        let there = moved[astray - 1] == key;
        astray -= usize::from(there);
        there && astray > 0
    })?;
    if astray == 0 {
        return Ok(vec![]);
    }
    let moving = moved.iter().collect();
    let (positions, mut changed) = room(tx, of, scope, moved.len(), at, &moving)?;
    for (key, position) in moved.iter().zip(positions) {
        let had = position_of(tx, of, scope, key)?;
        if had != position {
            set_position(tx, of, scope, key, position)?;
            changed.push((key.clone(), had));
        }
    }
    Ok(changed)
}

// Collections.

/// What the collection `id` is: whether it is smart, and the collection it is in.
pub(crate) fn row(
    connection: &Connection,
    id: CollectionId,
) -> rusqlite::Result<Option<(bool, Option<i64>)>> {
    connection
        .query_row(
            "SELECT smart, parent_id FROM collections WHERE id = ?1",
            [id.0],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
}

/// Refuses `folded` when a collection other than `except` in `parent` has it as its name.
fn refuse_taken(
    tx: &Connection,
    parent: Option<CollectionId>,
    folded: &str,
    except: Option<CollectionId>,
) -> Result<(), Error> {
    let holder: Option<i64> = tx
        .query_row(
            "SELECT id FROM collections WHERE coalesce(parent_id, 0) = ?1 AND folded = ?2",
            params![parent.map_or(0, |parent| parent.0), folded],
            |row| row.get(0),
        )
        .optional()?;
    match holder {
        Some(holder) if Some(holder) != except.map(|collection| collection.0) => {
            Err(Error::NameTaken)
        }
        _ => Ok(()),
    }
}

/// Checks that `parent` is a collection that may have children: a regular one.
fn check_parent(tx: &Connection, parent: CollectionId) -> Result<(), Error> {
    match row(tx, parent)? {
        None => Err(Error::Invalid("the parent is no collection".into())),
        Some((true, _)) => Err(Error::Invalid(
            "a smart collection holds no collections".into(),
        )),
        Some((false, _)) => Ok(()),
    }
}

/// Makes a collection at the end of those in `new.parent`, or at the top level.
pub fn create(tx: &Transaction<'_>, new: &NewCollection, now: i64) -> Result<CollectionId, Error> {
    let name = valid_name(&new.name)?;
    if let Some(parent) = new.parent {
        check_parent(tx, parent)?;
    }
    let mut sort = None;
    if let Some(smart) = &new.smart {
        check_query(tx, &smart.query)?;
        if let Some(given) = &smart.sort {
            sort = Some(check_sort(tx, given)?);
        }
    }
    refuse_taken(tx, new.parent, &fold(&name), None)?;
    let position = end_position(tx, &COLLECTIONS, new.parent.map(|parent| parent.0))?;
    tx.execute(
        "INSERT INTO collections (parent_id, name, folded, position, smart, query, sort, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            new.parent.map(|parent| parent.0),
            name,
            fold(&name),
            position,
            new.smart.is_some(),
            new.smart.as_ref().map(|smart| &smart.query),
            sort,
            now,
        ],
    )?;
    Ok(CollectionId(tx.last_insert_rowid()))
}

/// How many items the collection holds: those in it or in any collection beneath it, each
/// once, among those not in the Trash that `actor` sees.
fn item_count(connection: &Connection, id: CollectionId, actor: Actor) -> rusqlite::Result<u64> {
    let count: i64 = connection
        .prepare_cached(
            "WITH RECURSIVE sub(id) AS ( \
                 SELECT ?1 UNION SELECT collections.id FROM collections \
                 JOIN sub ON collections.parent_id = sub.id) \
             SELECT count(DISTINCT collection_items.item_id) FROM collection_items \
             JOIN items ON items.id = collection_items.item_id \
             WHERE collection_items.collection_id IN (SELECT id FROM sub) \
               AND items.trashed_at IS NULL AND items.processing = 0 \
               AND (?2 OR NOT items.sensitive)",
        )?
        .query_row(params![id.0, actor.sees_sensitive], |row| row.get(0))?;
    Ok(u64::try_from(count).unwrap_or(0))
}

/// [`item_count`] of each of `ids` in one query: the subtrees of all of them are walked
/// together, and the items counted per collection asked about.
fn item_counts(
    connection: &Connection,
    ids: &[i64],
    actor: Actor,
) -> rusqlite::Result<std::collections::HashMap<i64, u64>> {
    let list = serde_json::to_string(ids).expect("a list of integers is JSON");
    let mut statement = connection.prepare_cached(
        "WITH RECURSIVE sub(root, id) AS ( \
             SELECT value, value FROM json_each(?1) \
             UNION SELECT sub.root, collections.id FROM collections \
             JOIN sub ON collections.parent_id = sub.id) \
         SELECT sub.root, count(DISTINCT collection_items.item_id) FROM sub \
         JOIN collection_items ON collection_items.collection_id = sub.id \
         JOIN items ON items.id = collection_items.item_id \
         WHERE items.trashed_at IS NULL AND items.processing = 0 \
           AND (?2 OR NOT items.sensitive) \
         GROUP BY sub.root",
    )?;
    let rows = statement.query_map(params![list, actor.sees_sensitive], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
    })?;
    let mut counts: std::collections::HashMap<i64, u64> = ids.iter().map(|&id| (id, 0)).collect();
    for row in rows {
        let (id, count) = row?;
        counts.insert(id, u64::try_from(count).unwrap_or(0));
    }
    Ok(counts)
}

fn kind(smart: bool) -> CollectionKind {
    if smart {
        CollectionKind::Smart
    } else {
        CollectionKind::Regular
    }
}

/// The collection, with its path and item count as `actor` sees it.
pub fn find(
    connection: &Connection,
    id: CollectionId,
    actor: Actor,
) -> Result<Option<Collection>, Error> {
    let found = connection
        .query_row(
            "SELECT parent_id, name, smart, query, sort FROM collections WHERE id = ?1",
            [id.0],
            |row| {
                Ok((
                    row.get::<_, Option<i64>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((parent, name, smart, query, sort)) = found else {
        return Ok(None);
    };
    let path = path_of(connection, id)?;
    Ok(Some(Collection {
        id,
        name,
        kind: kind(smart),
        parent: parent.map(CollectionId),
        path,
        item_count: match &query {
            Some(query) => search::count(connection, query, actor)?,
            None => Some(item_count(connection, id, actor)?),
        },
        // The subtree holds the collection itself; a smart one has no children.
        collection_count: subtree(connection, id)?.len().saturating_sub(1) as u64,
        query,
        sort,
    }))
}

/// What a range of collections asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChildrenRequest {
    /// The collection whose children to list; the top-level collections if `None`.
    pub parent: Option<CollectionId>,
    pub offset: u32,
    /// 1 to [`MAX_LIMIT`].
    pub limit: u32,
    /// The snapshot of an earlier range of the same list.
    pub until: Option<i64>,
}

/// A range of a collection's children, or of the top-level collections, in their manual
/// order. The snapshot is the greatest collection ID among them when first read; with it,
/// collections made later are left out of the range and the total.
///
/// Run it inside one read transaction, as `Database::read` does.
pub fn children(
    connection: &Connection,
    request: &ChildrenRequest,
    actor: Actor,
) -> Result<CollectionRange, Error> {
    if request.limit == 0 || request.limit > MAX_LIMIT {
        return Err(Error::Invalid(format!("limit is from 1 to {MAX_LIMIT}")));
    }
    let parent = request.parent.map(|collection| collection.0);
    if let Some(parent) = request.parent
        && row(connection, parent)?.is_none()
    {
        return Err(Error::NotFound);
    }
    let until = match request.until {
        Some(until) => Some(until),
        None => connection.query_row(
            "SELECT max(id) FROM collections WHERE parent_id IS ?1",
            [parent],
            |row| row.get::<_, Option<i64>>(0),
        )?,
    };
    let bound = until.unwrap_or(0);
    let total: i64 = connection.query_row(
        "SELECT count(*) FROM collections WHERE parent_id IS ?1 AND id <= ?2",
        params![parent, bound],
        |row| row.get(0),
    )?;
    let rows = connection
        .prepare(
            "SELECT id, name, smart, query FROM collections \
             WHERE parent_id IS ?1 AND id <= ?2 \
             ORDER BY position, id LIMIT ?3 OFFSET ?4",
        )?
        .query_map(
            params![parent, bound, request.limit, request.offset],
            |row| {
                Ok((
                    CollectionId(row.get(0)?),
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    let regular: Vec<i64> = rows
        .iter()
        .filter(|row| row.3.is_none())
        .map(|row| row.0.0)
        .collect();
    let counts = item_counts(connection, &regular, actor)?;
    let mut collections = Vec::with_capacity(rows.len());
    for (id, name, smart, query) in rows {
        collections.push(CollectionSummary {
            id,
            name,
            kind: kind(smart),
            item_count: match &query {
                Some(query) => search::count(connection, query, actor)?,
                None => Some(counts[&id.0]),
            },
        });
    }
    Ok(CollectionRange {
        total: u64::try_from(total).unwrap_or(0),
        offset: request.offset,
        until,
        collections,
    })
}

/// Applies `change` to the collection: the name, then the move and the order, then the
/// query and sort. Everything is checked before anything is written, and the caller's
/// transaction makes it all or none.
pub fn change(
    tx: &Transaction<'_>,
    id: CollectionId,
    change: &CollectionChange,
) -> Result<bool, Error> {
    let Some((smart, parent)) = row(tx, id)? else {
        return Err(Error::NotFound);
    };
    let parent = parent.map(CollectionId);
    if !smart && (change.query.is_some() || change.sort.is_some()) {
        return Err(Error::Invalid(
            "only a smart collection has a query and a sort".into(),
        ));
    }
    let name = change.name.as_deref().map(valid_name).transpose()?;
    if let Some(query) = &change.query {
        check_query(tx, query)?;
    }
    let sort = match &change.sort {
        Some(Some(sort)) => Some(Some(check_sort(tx, sort)?)),
        Some(None) => Some(None),
        None => None,
    };

    let new_parent = change.parent.unwrap_or(parent);
    let moved = new_parent != parent;
    if moved && let Some(target) = new_parent {
        check_parent(tx, target)?;
        let beneath: bool = tx.query_row(
            "WITH RECURSIVE sub(id) AS ( \
                 SELECT ?1 UNION SELECT collections.id FROM collections \
                 JOIN sub ON collections.parent_id = sub.id) \
             SELECT EXISTS (SELECT 1 FROM sub WHERE id = ?2)",
            params![id.0, target.0],
            |row| row.get(0),
        )?;
        if beneath {
            return Err(Error::Invalid(
                "a collection cannot be moved into itself or a collection beneath it".into(),
            ));
        }
    }
    if let Some(Some(before)) = change.before {
        let sibling: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM collections WHERE id = ?1 AND parent_id IS ?2 AND id != ?3)",
            params![before.0, new_parent.map(|parent| parent.0), id.0],
            |row| row.get(0),
        )?;
        if !sibling {
            return Err(Error::Invalid(
                "the collection to go before is not among its siblings".into(),
            ));
        }
    }
    if name.is_some() || moved {
        let current;
        let name = match &name {
            Some(name) => name,
            None => {
                current = tx.query_row(
                    "SELECT name FROM collections WHERE id = ?1",
                    [id.0],
                    |row| row.get::<_, String>(0),
                )?;
                &current
            }
        };
        refuse_taken(tx, new_parent, &fold(name), Some(id))?;
    }

    // Before the queries are read for their names, so that one given here is read as it
    // is to be stored.
    if let Some(query) = &change.query {
        tx.execute(
            "UPDATE collections SET query = ?2 WHERE id = ?1",
            params![id.0, query],
        )?;
    }
    // Smart collections' queries follow a changed name and a move.
    let named = if name.is_some() || moved {
        names::named(tx)?
    } else {
        Vec::new()
    };

    let scope = new_parent.map(|parent| parent.0);
    // The name and the move are one statement, so that the one-name-per-parent index is
    // checked once, on the result, and not between the two.
    let end = if moved {
        Some(end_position(tx, &COLLECTIONS, scope)?)
    } else {
        None
    };
    if name.is_some() || moved {
        tx.execute(
            "UPDATE collections SET \
                 name = coalesce(?2, name), folded = coalesce(?3, folded), \
                 parent_id = CASE WHEN ?4 THEN ?5 ELSE parent_id END, \
                 position = coalesce(?6, position) \
             WHERE id = ?1",
            params![id.0, name, name.as_deref().map(fold), moved, scope, end],
        )?;
    }
    match change.before {
        Some(Some(before)) => {
            place(tx, &COLLECTIONS, scope, &[id.0], Some(&before.0))?;
        }
        Some(None) => {
            place(tx, &COLLECTIONS, scope, &[id.0], None)?;
        }
        None => {}
    }
    if let Some(sort) = &sort {
        tx.execute(
            "UPDATE collections SET sort = ?2 WHERE id = ?1",
            params![id.0, sort],
        )?;
    }
    Ok(names::follow(tx, named)?)
}

/// Deletes the collection and every collection beneath it, and their pairs with items.
/// The items stay, and so do their changed dates.
pub fn delete(tx: &Transaction<'_>, id: CollectionId) -> Result<(), Error> {
    if row(tx, id)?.is_none() {
        return Err(Error::NotFound);
    }
    // The subtree is deleted here, deepest first, one collection at a time: the foreign
    // key's cascade would nest as deep as the subtree, past SQLite's limit on nested
    // triggers (1000).
    let subtree = tx
        .prepare(
            "WITH RECURSIVE sub(id, depth) AS ( \
                 SELECT ?1, 0 UNION ALL SELECT collections.id, sub.depth + 1 \
                 FROM collections JOIN sub ON collections.parent_id = sub.id) \
             SELECT id FROM sub ORDER BY depth DESC",
        )?
        .query_map([id.0], |row| row.get::<_, i64>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for collection in subtree {
        tx.execute(
            "DELETE FROM collection_items WHERE collection_id = ?1",
            [collection],
        )?;
        tx.execute("DELETE FROM collections WHERE id = ?1", [collection])?;
    }
    Ok(())
}

// Several collections at once.

/// A collection as [`arrange`] reads it, before it writes.
struct Node {
    parent: Option<i64>,
    position: i64,
    smart: bool,
}

/// Every collection, by ID.
type Tree = HashMap<i64, Node>;

/// The collections whose parent a write changes, each with the new one.
type Reparented = Vec<(i64, Option<i64>)>;

fn tree(tx: &Connection) -> rusqlite::Result<Tree> {
    tx.prepare("SELECT id, parent_id, position, smart FROM collections")?
        .query_map([], |row| {
            let node = Node {
                parent: row.get(1)?,
                position: row.get(2)?,
                smart: row.get(3)?,
            };
            Ok((row.get(0)?, node))
        })?
        .collect()
}

fn invalid(why: &str) -> Error {
    Error::Invalid(why.into())
}

/// Carries out a move of several collections, or the `restore` of one, all or none;
/// answers where each collection was whose parent or position changed. The caller's
/// transaction makes it all or none.
pub fn arrange(
    tx: &Transaction<'_>,
    request: &CollectionsMove,
) -> Result<Vec<CollectionPlace>, Error> {
    match request {
        CollectionsMove {
            collections: Some(collections),
            parent: Some(parent),
            before,
            keep,
            to,
            restore: None,
        } => move_many(tx, collections, *parent, *before, *keep, *to),
        CollectionsMove {
            collections: None,
            parent: None,
            before: None,
            keep: false,
            to: None,
            restore: Some(places),
        } => restore(tx, places),
        _ => Err(invalid(
            "either `collections` and `parent`, or `restore` alone",
        )),
    }
}

fn check_count(count: usize) -> Result<(), Error> {
    if count > SELECTION_IDS {
        return Err(Error::Invalid(format!(
            "at most {SELECTION_IDS} collections"
        )));
    }
    Ok(())
}

/// Refuses a parent that is no collection or is smart.
fn check_new_parent(tree: &Tree, parent: Option<i64>) -> Result<(), Error> {
    let Some(parent) = parent else {
        return Ok(());
    };
    let node = tree.get(&parent).ok_or(Error::NotFound)?;
    if node.smart {
        return Err(invalid("a smart collection holds no collections"));
    }
    Ok(())
}

/// Refuses a tree, as `reparented` leaves it, that has a collection beneath itself or two
/// names in one parent. Answers the folded name of each of `reparented`, in its order.
fn check_outcome(
    tx: &Connection,
    tree: &Tree,
    reparented: &Reparented,
) -> Result<Vec<String>, Error> {
    let new: HashMap<i64, Option<i64>> = reparented.iter().copied().collect();
    // Only a changed parent can close a circle. Those found to reach the top level are
    // not walked again.
    let mut clear = HashSet::new();
    for (id, _) in reparented {
        let mut walked = HashSet::new();
        let mut next = Some(*id);
        while let Some(at) = next.filter(|at| !clear.contains(at)) {
            if !walked.insert(at) {
                return Err(invalid(
                    "a collection cannot be moved into itself or a collection beneath it",
                ));
            }
            next = new.get(&at).copied().unwrap_or_else(|| tree[&at].parent);
        }
        clear.extend(walked);
    }

    let mut name_of = tx.prepare("SELECT folded FROM collections WHERE id = ?1")?;
    let mut holder =
        tx.prepare("SELECT id FROM collections WHERE coalesce(parent_id, 0) = ?1 AND folded = ?2")?;
    let mut arriving = HashSet::new();
    let mut names = Vec::with_capacity(reparented.len());
    for (id, parent) in reparented {
        let folded: String = name_of.query_row([id], |row| row.get(0))?;
        let parent = parent.unwrap_or(0);
        let holder: Option<i64> = holder
            .query_row(params![parent, folded], |row| row.get(0))
            .optional()?;
        let stays = holder.is_some_and(|holder| !new.contains_key(&holder));
        if stays || !arriving.insert((parent, folded.clone())) {
            return Err(Error::Taken(CollectionId(*id)));
        }
        names.push(folded);
    }
    Ok(names)
}

/// Gives each of `reparented` its new parent; `names` are their folded names.
fn reparent(tx: &Connection, reparented: &Reparented, names: &[String]) -> rusqlite::Result<()> {
    // The names are out of the way first, as `/`, which no name holds, and the ID, so
    // that the index of one name per parent never meets a state between.
    let mut aside = tx.prepare("UPDATE collections SET folded = '/' || id WHERE id = ?1")?;
    for (id, _) in reparented {
        aside.execute([id])?;
    }
    let mut put = tx.prepare("UPDATE collections SET parent_id = ?2, folded = ?3 WHERE id = ?1")?;
    for ((id, parent), folded) in reparented.iter().zip(names) {
        put.execute(params![id, parent, folded])?;
    }
    Ok(())
}

fn move_many(
    tx: &Transaction<'_>,
    collections: &[CollectionId],
    parent: Option<CollectionId>,
    before: Option<CollectionId>,
    keep: bool,
    to: Option<MoveTo>,
) -> Result<Vec<CollectionPlace>, Error> {
    check_count(collections.len())?;
    if to.is_some() && (!keep || before.is_some()) {
        return Err(invalid("`to` goes with `keep`, in place of `before`"));
    }
    let parent = parent.map(|parent| parent.0);
    let before = before.map(|before| before.0);
    let tree = tree(tx)?;
    let mut moving = HashSet::new();
    let mut ordered: Vec<i64> = collections
        .iter()
        .map(|collection| collection.0)
        .filter(|id| moving.insert(*id))
        .collect();
    if ordered.iter().any(|id| !tree.contains_key(id)) {
        return Err(Error::NotFound);
    }
    check_new_parent(&tree, parent)?;
    if to.is_some() && ordered.iter().any(|id| tree[id].parent != parent) {
        return Err(invalid("`to` moves collections that are in `parent`"));
    }
    let reparented: Reparented = ordered
        .iter()
        .filter(|id| tree[id].parent != parent)
        .map(|id| (*id, parent))
        .collect();
    let folded = check_outcome(tx, &tree, &reparented)?;
    if keep {
        // Those of one parent in their order there, the parents as they are first named.
        let mut parents = HashMap::new();
        for id in &ordered {
            let next = parents.len();
            parents.entry(tree[id].parent).or_insert(next);
        }
        ordered.sort_by_key(|id| (parents[&tree[id].parent], tree[id].position, *id));
    }

    // The collections in `parent` now, in their order.
    let mut siblings: Vec<i64> = tree
        .iter()
        .filter(|(_, node)| node.parent == parent)
        .map(|(id, _)| *id)
        .collect();
    siblings.sort_unstable_by_key(|id| (tree[id].position, *id));
    let stays = |id: &&i64| !moving.contains(*id);
    let at = |id: i64| siblings.iter().position(|sibling| *sibling == id);
    let after = |id: i64| {
        let at = at(id).map_or(siblings.len(), |at| at + 1);
        siblings[at..].iter().find(stays).copied()
    };
    let mut target = before;
    if let Some(before) = before {
        // One that is moved says where only when it is there to begin with.
        let sibling = tree.get(&before).is_some_and(|node| node.parent == parent);
        if !sibling || (!keep && moving.contains(&before)) {
            return Err(invalid(
                "the collection to go before is not among its siblings",
            ));
        }
        if moving.contains(&before) {
            target = after(before);
        }
    }
    if let (Some(to), Some(&first), Some(&last)) = (to, ordered.first(), ordered.last()) {
        let found = match to {
            MoveTo::Start => siblings
                .iter()
                .find(stays)
                .filter(|other| at(**other) < at(last))
                .map(|other| Some(*other)),
            MoveTo::End => siblings
                .iter()
                .rfind(stays)
                .filter(|other| at(**other) > at(first))
                .map(|_| None),
            MoveTo::Earlier => siblings[..at(first).unwrap_or(0)]
                .iter()
                .rfind(stays)
                .map(|other| Some(*other)),
            MoveTo::Later => after(last).map(after),
        };
        let Some(found) = found else {
            return Ok(vec![]);
        };
        target = found;
    }

    let named = if reparented.is_empty() {
        Vec::new()
    } else {
        names::named(tx)?
    };
    let end = end_position(tx, &COLLECTIONS, parent)?;
    reparent(tx, &reparented, &folded)?;
    let arrived = ordered.iter().filter(|id| tree[id].parent != parent);
    for (id, position) in arrived.zip((0..).map(|n| end + GAP * n)) {
        set_position(tx, &COLLECTIONS, parent, id, position)?;
    }
    let placed = place(tx, &COLLECTIONS, parent, &ordered, target.as_ref())?;
    let mut was = Vec::new();
    for id in &ordered {
        let had = &tree[id];
        if had.parent != parent || had.position != position_of(tx, &COLLECTIONS, parent, id)? {
            was.push(had_place(*id, had.parent, had.position));
        }
    }
    // The siblings renumbered to make room, which `place` alone moved.
    for (id, position) in placed {
        if !moving.contains(&id) {
            was.push(had_place(id, parent, position));
        }
    }
    names::follow(tx, named)?;
    Ok(was)
}

fn had_place(id: i64, parent: Option<i64>, position: i64) -> CollectionPlace {
    CollectionPlace {
        id: CollectionId(id),
        parent: parent.map(CollectionId),
        position,
    }
}

/// Puts each collection under the parent and at the position named.
fn restore(
    tx: &Transaction<'_>,
    places: &[CollectionPlace],
) -> Result<Vec<CollectionPlace>, Error> {
    check_count(places.len())?;
    let mut named_once = HashSet::new();
    for place in places {
        if !named_once.insert(place.id) {
            return Err(invalid("a collection is named twice in `restore`"));
        }
        if !(-POSITIONS..=POSITIONS).contains(&place.position) {
            return Err(invalid("a position is out of range"));
        }
    }
    let tree = tree(tx)?;
    for place in places {
        if !tree.contains_key(&place.id.0) {
            return Err(Error::NotFound);
        }
        check_new_parent(&tree, place.parent.map(|parent| parent.0))?;
    }
    let mut reparented = Reparented::new();
    let mut changed = Vec::new();
    for place in places {
        let had = &tree[&place.id.0];
        let parent = place.parent.map(|parent| parent.0);
        if had.parent != parent {
            reparented.push((place.id.0, parent));
        }
        if had.parent != parent || had.position != place.position {
            changed.push(place);
        }
    }
    let folded = check_outcome(tx, &tree, &reparented)?;

    let named = if reparented.is_empty() {
        Vec::new()
    } else {
        names::named(tx)?
    };
    reparent(tx, &reparented, &folded)?;
    let mut was = Vec::with_capacity(changed.len());
    for place in changed {
        let id = place.id.0;
        let parent = place.parent.map(|parent| parent.0);
        set_position(tx, &COLLECTIONS, parent, &id, place.position)?;
        was.push(had_place(id, tree[&id].parent, tree[&id].position));
    }
    names::follow(tx, named)?;
    Ok(was)
}

/// Deletes each of `collections` as [`delete`] does; one that is no collection, gone with
/// one named before it included, is passed over. Answers whether any was deleted.
pub fn delete_many(tx: &Transaction<'_>, collections: &[CollectionId]) -> Result<bool, Error> {
    check_count(collections.len())?;
    let mut deleted = false;
    for collection in collections {
        match delete(tx, *collection) {
            Ok(()) => deleted = true,
            Err(Error::NotFound) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(deleted)
}

/// The collection's ancestors from the top level, nearest last; empty at the top level.
pub(crate) fn path_of(
    connection: &Connection,
    id: CollectionId,
) -> rusqlite::Result<Vec<CollectionRef>> {
    connection
        .prepare(
            "WITH RECURSIVE up(id, parent_id, depth) AS ( \
                 SELECT id, parent_id, 0 FROM collections WHERE id = ?1 \
                 UNION ALL SELECT collections.id, collections.parent_id, up.depth + 1 \
                 FROM collections JOIN up ON collections.id = up.parent_id) \
             SELECT up.id, collections.name FROM up \
             JOIN collections ON collections.id = up.id \
             WHERE up.depth > 0 ORDER BY up.depth DESC",
        )?
        .query_map([id.0], |row| {
            Ok(CollectionRef {
                id: CollectionId(row.get(0)?),
                name: row.get(1)?,
            })
        })?
        .collect()
}

/// The regular collections an item is in, ordered by lowercase name.
pub fn of_item(connection: &Connection, item: ItemId) -> rusqlite::Result<Vec<CollectionRef>> {
    connection
        .prepare_cached(
            "SELECT collections.id, collections.name FROM collection_items \
             JOIN collections ON collections.id = collection_items.collection_id \
             WHERE collection_items.item_id = ?1 ORDER BY collections.folded, collections.id",
        )?
        .query_map([item.as_bytes().as_slice()], |row| {
            Ok(CollectionRef {
                id: CollectionId(row.get(0)?),
                name: row.get(1)?,
            })
        })?
        .collect()
}

/// The regular collections an item is in, each with its path, ordered by lowercase name.
pub fn of_item_with_paths(
    connection: &Connection,
    item: ItemId,
) -> rusqlite::Result<Vec<hoard_api::ItemCollection>> {
    of_item(connection, item)?
        .into_iter()
        .map(|collection| {
            Ok(hoard_api::ItemCollection {
                path: path_of(connection, collection.id)?,
                id: collection.id,
                name: collection.name,
            })
        })
        .collect()
}

/// The collection and every collection beneath it, by ID: what a search's `in:` term
/// matches, resolved before the statement so that each term costs no recursive query of
/// its own.
pub fn subtree(connection: &Connection, id: CollectionId) -> rusqlite::Result<Vec<i64>> {
    connection
        .prepare_cached(
            "WITH RECURSIVE sub(id) AS ( \
                 SELECT ?1 UNION SELECT collections.id FROM collections \
                 JOIN sub ON collections.parent_id = sub.id) \
             SELECT id FROM sub",
        )?
        .query_map([id.0], |row| row.get(0))?
        .collect()
}

/// SQL that is true when the item in `item_column` is in the collection bound to
/// `collection_parameter` or any collection beneath it, which is what a search scoped to a
/// collection matches.
pub fn holds_sql(item_column: &str, collection_parameter: &str) -> String {
    format!(
        "{item_column} IN (SELECT collection_items.item_id FROM collection_items \
         WHERE collection_items.collection_id IN (WITH RECURSIVE sub(id) AS ( \
             SELECT {collection_parameter} UNION SELECT collections.id FROM collections \
             JOIN sub ON collections.parent_id = sub.id) SELECT id FROM sub))"
    )
}

// A collection's items.

/// The key of an item in [`ITEMS`].
type ItemKey = [u8; 16];

/// What a change to a collection's items did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemsChanged {
    /// The items put in the collection, in the order they were put.
    pub added: Vec<ItemId>,
    /// The items taken out of it, each with the position it had.
    pub removed: Vec<ItemPosition>,
    /// The items the move gave another position, each with the one it had, but those added:
    /// some of those named to move and some renumbered to make room, the latter only when
    /// the actor sees them.
    pub moved: Vec<ItemPosition>,
    /// Every item added, removed, or named to move when the order changed, once, with its
    /// state, for the notice. An item renumbered kept its place among the others.
    pub touched: Vec<(ItemId, State)>,
}

impl ItemsChanged {
    /// What is answered of it, `moved` only when it is at most `limit` items: more could not
    /// be sent back.
    pub fn answer(self, limit: usize) -> CollectionItemsChanged {
        CollectionItemsChanged {
            added: self.added,
            removed: self.removed,
            moved: (self.moved.len() <= limit).then_some(self.moved),
        }
    }
}

/// `ids` without the repeats, in the order of their first appearance.
fn unique(ids: &[ItemId]) -> Vec<ItemId> {
    let mut seen = HashSet::new();
    ids.iter().copied().filter(|id| seen.insert(*id)).collect()
}

/// The item's position in the collection; `None` when it is not in it.
fn item_position(
    tx: &Connection,
    collection: CollectionId,
    item: ItemId,
) -> rusqlite::Result<Option<i64>> {
    position_of(tx, &ITEMS, Some(collection.0), item.as_bytes()).optional()
}

/// Takes the item out of the collection: the position it had, `None` when it was not in it.
fn take_out(
    tx: &Connection,
    collection: CollectionId,
    item: ItemId,
) -> rusqlite::Result<Option<i64>> {
    tx.prepare_cached(
        "DELETE FROM collection_items WHERE collection_id = ?1 AND item_id = ?2 \
         RETURNING position",
    )?
    .query_row(params![collection.0, item.as_bytes()], |row| row.get(0))
    .optional()
}

/// Puts the item, which is not in the collection, in it.
fn put_in(
    tx: &Connection,
    collection: CollectionId,
    item: ItemId,
    position: i64,
    at: i64,
    actor: Actor,
) -> rusqlite::Result<()> {
    tx.prepare_cached(
        "INSERT INTO collection_items (collection_id, item_id, position, added_at, added_by) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![
        collection.0,
        item.as_bytes(),
        position,
        at,
        actor.user
    ])?;
    Ok(())
}

/// Refuses a collection that is none, and a smart one, which items are not filed in.
fn check_regular(tx: &Connection, id: CollectionId) -> Result<(), Error> {
    match row(tx, id)? {
        None => Err(Error::NotFound),
        Some((true, _)) => Err(Error::Invalid(
            "a smart collection's items come from its query".into(),
        )),
        Some((false, _)) => Ok(()),
    }
}

/// Of `items`, those that are there and that `actor` sees, trashed ones only when
/// `may_triage`.
fn seen_of(
    tx: &Connection,
    items: impl IntoIterator<Item = ItemId>,
    actor: Actor,
    may_triage: bool,
) -> rusqlite::Result<HashSet<ItemId>> {
    let mut sees = tx.prepare(&format!(
        "SELECT 1 FROM items WHERE items.id = ?1{}",
        seen(actor, may_triage)
    ))?;
    let mut found = HashSet::new();
    for item in items {
        if sees.exists([item.as_bytes()])? {
            found.insert(item);
        }
    }
    Ok(found)
}

/// Of the rows of [`ITEMS`] a write gave another position, those whose items `actor` sees,
/// trashed ones only when `may_triage`, as they are answered.
fn seen_positions(
    tx: &Connection,
    had: Had<ItemKey>,
    actor: Actor,
    may_triage: bool,
) -> rusqlite::Result<Vec<ItemPosition>> {
    let mut had: Vec<ItemPosition> = had
        .into_iter()
        .map(|(key, position)| ItemPosition {
            item: ItemId::from_bytes(key),
            position,
        })
        .collect();
    let seen = seen_of(tx, had.iter().map(|had| had.item), actor, may_triage)?;
    had.retain(|had| seen.contains(&had.item));
    Ok(had)
}

/// Applies `remove`, then `add`, then `move` to the items of the regular collection `id`,
/// and answers what that did. Adding and removing set the items' changed date and changed
/// by; moving does not. Each item named must be one `actor` sees, and a trashed one only
/// when `may_triage`; one that is not is `Invalid("no such item")`, but passed over among
/// those a move with `keep` names. The caller's transaction makes it all or none.
pub fn change_items(
    tx: &Transaction<'_>,
    id: CollectionId,
    change: &CollectionItemsChange,
    actor: Actor,
    may_triage: bool,
) -> Result<ItemsChanged, Error> {
    check_regular(tx, id)?;
    let named = change.move_items.as_ref().map(|moving| &moving.items);
    for (part, items) in [
        ("add", Some(&change.add)),
        ("remove", Some(&change.remove)),
        ("move", named),
    ] {
        if items.is_some_and(|items| items.len() > SELECTION_IDS) {
            return Err(Error::Invalid(format!(
                "{part} takes at most {SELECTION_IDS} items"
            )));
        }
    }
    if let Some(moving) = &change.move_items
        && moving.to.is_some()
        && (!moving.keep || moving.before.is_some())
    {
        return Err(Error::Invalid(
            "`to` goes with `keep`, in place of `before`".into(),
        ));
    }
    let now = crate::accounts::now();
    let mut states = HashMap::new();
    let mut sees = |item: ItemId| -> rusqlite::Result<bool> {
        let state =
            items::state(tx, item, actor)?.filter(|state| state.trashed_at.is_none() || may_triage);
        if let Some(state) = state {
            states.insert(item, state);
        }
        Ok(state.is_some())
    };
    let remove = unique(&change.remove);
    let add = unique(&change.add);
    let mut moving = Vec::new();
    for item in remove.iter().chain(&add) {
        if !sees(*item)? {
            return Err(Error::Invalid("no such item".into()));
        }
    }
    if let Some(change) = &change.move_items {
        for item in unique(&change.items) {
            if sees(item)? {
                moving.push(item);
            } else if !change.keep {
                return Err(Error::Invalid("no such item".into()));
            }
        }
        if let Some(before) = change.before
            && !sees(before)?
        {
            return Err(Error::Invalid("no such item".into()));
        }
    }

    let mut changed = ItemsChanged::default();
    for item in remove {
        if let Some(position) = take_out(tx, id, item)? {
            changed.removed.push(ItemPosition { item, position });
        }
    }
    let mut next = end_position(tx, &ITEMS, Some(id.0))?;
    for item in add {
        if item_position(tx, id, item)?.is_none() {
            put_in(tx, id, item, next, now, actor)?;
            next += GAP;
            changed.added.push(item);
        }
    }
    let removed = changed.removed.iter().map(|removed| removed.item);
    let mut touched: Vec<ItemId> = changed.added.iter().copied().chain(removed).collect();
    for item in &touched {
        tx.prepare_cached("UPDATE items SET changed_at = ?2, changed_by = ?3 WHERE id = ?1")?
            .execute(params![item.as_bytes(), now, actor.user])?;
    }
    if let Some(change) = &change.move_items
        && let Some((items, before)) = destination(tx, id, change, moving, actor)?
    {
        let keys: Vec<ItemKey> = items.iter().map(|item| *item.as_bytes()).collect();
        let before = before.map(|before| *before.as_bytes());
        let placed = place(tx, &ITEMS, Some(id.0), &keys, before.as_ref())?;
        // A renumbering can leave an item that was moved the position it had, so every one
        // named is told of when any position changed.
        if !placed.is_empty() {
            touched.extend(&items);
        }
        let added: HashSet<&ItemId> = changed.added.iter().collect();
        changed.moved = seen_positions(tx, placed, actor, may_triage)?;
        changed.moved.retain(|moved| !added.contains(&moved.item));
    }
    changed.touched = unique(&touched)
        .into_iter()
        .map(|item| (item, states[&item]))
        .collect();
    Ok(changed)
}

/// Items in the order they are to take, and the item to go before, `None` being the end.
type Destination = (Vec<ItemId>, Option<ItemId>);

/// Where `change` moves `items`, those it names that the actor sees; `None` when they have
/// nowhere to go.
fn destination(
    tx: &Connection,
    id: CollectionId,
    change: &ItemsMove,
    items: Vec<ItemId>,
    actor: Actor,
) -> Result<Option<Destination>, Error> {
    let mut held = Vec::with_capacity(items.len());
    for item in items {
        match item_position(tx, id, item)? {
            Some(position) => held.push((position, *item.as_bytes())),
            None if change.keep => {}
            None => {
                return Err(Error::Invalid(
                    "an item to move is not in the collection".into(),
                ));
            }
        }
    }
    let moving: HashSet<ItemKey> = held.iter().map(|(_, key)| *key).collect();
    let mut before = match change.before {
        None => None,
        Some(before) => {
            let position = item_position(tx, id, before)?;
            let position = position.filter(|_| change.keep || !moving.contains(before.as_bytes()));
            let position = position.ok_or_else(|| {
                Error::Invalid(
                    "the item to go before is not in the collection, or is moved itself".into(),
                )
            })?;
            Some((position, *before.as_bytes()))
        }
    };
    if change.keep {
        held.sort_unstable();
        let (Some(first), Some(last)) = (held.first().copied(), held.last().copied()) else {
            return Ok(None);
        };
        let next = |from, side, shown| neighbour(tx, id, from, side, shown, &moving);
        let shown = Some(actor);
        before = match change.to {
            None => match before {
                Some(before) if moving.contains(&before.1) => {
                    next(Some(before), Side::After, None)?
                }
                before => before,
            },
            // The others that the grid shows say whether there is anywhere to go, so that
            // an answer betrays none that it does not.
            Some(MoveTo::Start) => match next(None, Side::After, shown)? {
                Some(other) if other < last => next(None, Side::After, None)?,
                _ => return Ok(None),
            },
            Some(MoveTo::End) => match next(None, Side::Before, shown)? {
                Some(other) if other > first => None,
                _ => return Ok(None),
            },
            Some(MoveTo::Earlier) => match next(Some(first), Side::Before, shown)? {
                Some(other) => Some(other),
                None => return Ok(None),
            },
            Some(MoveTo::Later) => match next(Some(last), Side::After, shown)? {
                Some(other) => next(Some(other), Side::After, None)?,
                None => return Ok(None),
            },
        };
    }
    let items = held.into_iter().map(|(_, key)| ItemId::from_bytes(key));
    let before = before.map(|(_, key)| ItemId::from_bytes(key));
    Ok(Some((items.collect(), before)))
}

/// Which way of a row to look.
#[derive(Clone, Copy)]
enum Side {
    Before,
    After,
}

/// The nearest item of the collection on that side of the row `from`, or from the far end
/// when it is `None`, that is not in `except`; with `shown`, of those the collection's grid
/// shows that actor.
fn neighbour(
    tx: &Connection,
    id: CollectionId,
    from: Option<(i64, ItemKey)>,
    side: Side,
    shown: Option<Actor>,
    except: &HashSet<ItemKey>,
) -> rusqlite::Result<Option<(i64, ItemKey)>> {
    let (beyond, direction) = match side {
        Side::Before => ("<", "DESC"),
        Side::After => (">", "ASC"),
    };
    let mut sql = "SELECT position, item_id FROM collection_items".to_owned();
    if let Some(actor) = shown {
        sql.push_str(
            " CROSS JOIN items ON items.id = item_id \
             AND items.trashed_at IS NULL AND items.processing = 0",
        );
        if !actor.sees_sensitive {
            sql.push_str(" AND items.sensitive = 0");
        }
    }
    sql.push_str(" WHERE collection_id = ?1");
    if from.is_some() {
        sql.push_str(&format!(" AND (position, item_id) {beyond} (?2, ?3)"));
    }
    sql.push_str(&format!(
        " ORDER BY position {direction}, item_id {direction}"
    ));
    let mut statement = tx.prepare(&sql)?;
    let mut rows = match from {
        Some((position, key)) => statement.query(params![id.0, position, key])?,
        None => statement.query([id.0])?,
    };
    while let Some(row) = rows.next()? {
        let key = row.get(1)?;
        if !except.contains(&key) {
            return Ok(Some((row.get(0)?, key)));
        }
    }
    Ok(None)
}

// Filing a selection.

/// What a filing over a selection did.
#[derive(Clone, Debug)]
pub struct Filed {
    pub changed: Changed,
    /// The items added, as [`hoard_api::ItemsChanged::added`] answers them.
    pub added: Option<Option<Vec<ItemId>>>,
    /// The items taken out, as [`hoard_api::ItemsChanged::taken`] answers them.
    pub taken: Option<Option<Vec<ItemPosition>>>,
    /// The items renumbered, as [`hoard_api::ItemsChanged::moved`] answers them.
    pub moved: Option<Option<Vec<ItemPosition>>>,
}

/// SQL that is true when the row of `items` is in the collection itself.
fn held_itself(id: CollectionId, parameters: &mut Vec<Value>) -> String {
    let id = bind(parameters, id.0.into());
    format!(
        "EXISTS (SELECT 1 FROM collection_items \
         WHERE collection_items.collection_id = {id} AND collection_items.item_id = items.id)"
    )
}

/// The edited items that are in the collection, each with its position there.
fn edited_positions(tx: &Connection, id: CollectionId) -> rusqlite::Result<Vec<ItemPosition>> {
    tx.prepare(
        "SELECT item_id, position FROM temp.edited CROSS JOIN collection_items \
         ON collection_id = ?1 AND item_id = edited.id ORDER BY position, item_id",
    )?
    .query_map([id.0], |row| {
        Ok(ItemPosition {
            item: id_from(row, 0)?,
            position: row.get(1)?,
        })
    })?
    .collect()
}

/// Takes the edited items out of the collection.
fn take_edited(tx: &Connection, id: CollectionId) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM collection_items \
         WHERE collection_id = ?1 AND item_id IN (SELECT id FROM temp.edited)",
        [id.0],
    )?;
    Ok(())
}

/// Adds every item of `of`, resolved as `selection`, that is not in `file.into` to it, and
/// takes every one that is in `file.out_of` out of that.
pub fn file_over(
    tx: &Transaction<'_>,
    of: &Selection,
    selection: Resolved,
    file: &FileItems,
    actor: Actor,
    may_triage: bool,
) -> Result<Filed, selection::Error> {
    file_over_naming(tx, of, selection, file, actor, may_triage, SELECTION_IDS)
}

/// [`file_over`], its answer naming at most `limit` items.
fn file_over_naming(
    tx: &Transaction<'_>,
    of: &Selection,
    selection: Resolved,
    file: &FileItems,
    actor: Actor,
    may_triage: bool,
    limit: usize,
) -> Result<Filed, selection::Error> {
    if matches!(of, Selection::All(_)) && file.order.is_some() {
        let why = "`all` is added in its own grid's order, and takes no `order`";
        return Err(Error::Invalid(why.into()).into());
    }
    let into = file.into;
    check_regular(tx, into)?;
    if let Some(out_of) = file.out_of {
        check_regular(tx, out_of)?;
        if out_of == into {
            return Err(Error::Invalid("`into` and `out_of` are the same".into()).into());
        }
    }
    if let Some(before) = file.before
        && (item_position(tx, into, before)?.is_none()
            || seen_of(tx, [before], actor, may_triage)?.is_empty())
    {
        let why = "the item to go before is not in the collection";
        return Err(Error::Invalid(why.into()).into());
    }

    let edited = Edited::of(tx, selection, actor, limit, |parameters| {
        let there = held_itself(into, parameters);
        match file.out_of {
            None => format!("NOT {there}"),
            Some(out_of) => format!("(NOT {there} OR {})", held_itself(out_of, parameters)),
        }
    })?;
    let mut adding = tx
        .prepare(
            "SELECT id FROM temp.edited WHERE NOT EXISTS (SELECT 1 FROM collection_items \
             WHERE collection_id = ?1 AND item_id = edited.id)",
        )?
        .query_map([into.0], |row| id_from(row, 0))?
        .collect::<rusqlite::Result<HashSet<ItemId>>>()?;
    // The order is read before anything is written, since its grid may be of either
    // collection.
    let ordered = match (of, &file.order) {
        (Selection::All(all), _) => {
            let sort = all.sort.as_deref();
            edited_in_order(tx, &all.r#in, sort, all.until, actor, may_triage)?
        }
        (Selection::Items(_), Some(order)) => edited_in_named_order(tx, order, actor, may_triage)?,
        (Selection::Items(items), None) => items.clone(),
    };
    let mut added: Vec<ItemId> = ordered
        .into_iter()
        .filter(|item| adding.remove(item))
        .collect();
    let mut rest: Vec<ItemId> = adding.into_iter().collect();
    rest.sort_unstable();
    added.extend(rest);
    let named = edited.count <= limit;
    let taken = match file.out_of {
        Some(out_of) if named => Some(Some(edited_positions(tx, out_of)?)),
        out_of => out_of.map(|_| None),
    };

    if let Some(out_of) = file.out_of {
        take_edited(tx, out_of)?;
    }
    let mut renumbered = Vec::new();
    if !added.is_empty() {
        let before = file.before.as_ref().map(ItemId::as_bytes);
        let at = match before {
            Some(before) => Some((position_of(tx, &ITEMS, Some(into.0), before)?, before)),
            None => None,
        };
        let positions;
        (positions, renumbered) = room(
            tx,
            &ITEMS,
            Some(into.0),
            added.len(),
            at,
            &HashSet::<&ItemKey>::new(),
        )?;
        for (item, position) in added.iter().zip(positions) {
            put_in(tx, into, *item, position, edited.at, actor)?;
        }
    }
    let moved = match file.before {
        Some(_) => {
            let moved = seen_positions(tx, renumbered, actor, may_triage)?;
            // One in `into` already is changed only by being taken out of the other.
            let taken: HashSet<ItemId> = taken
                .iter()
                .flatten()
                .flatten()
                .map(|was| was.item)
                .collect();
            let others = moved
                .iter()
                .filter(|had| !taken.contains(&had.item))
                .count();
            Some((edited.count + others <= limit).then_some(moved))
        }
        None => None,
    };
    Ok(Filed {
        changed: edited.changed(|_| String::new())?,
        added: Some(named.then_some(added)),
        taken,
        moved,
    })
}

/// Takes every item of the selection that is in the collection out of it.
pub fn unfile_over(
    tx: &Transaction<'_>,
    selection: Resolved,
    out_of: CollectionId,
    actor: Actor,
) -> Result<Filed, Error> {
    unfile_over_naming(tx, selection, out_of, actor, SELECTION_IDS)
}

/// [`unfile_over`], its answer naming at most `limit` items.
fn unfile_over_naming(
    tx: &Transaction<'_>,
    selection: Resolved,
    out_of: CollectionId,
    actor: Actor,
    limit: usize,
) -> Result<Filed, Error> {
    check_regular(tx, out_of)?;
    let edited = Edited::of(tx, selection, actor, limit, |parameters| {
        held_itself(out_of, parameters)
    })?;
    let taken = if edited.count <= limit {
        Some(edited_positions(tx, out_of)?)
    } else {
        None
    };
    take_edited(tx, out_of)?;
    Ok(Filed {
        changed: edited.changed(|_| String::new())?,
        added: None,
        taken: Some(taken),
        moved: None,
    })
}

/// Undoes a filing or a reorder: takes the items `refile.take` names out of its collection,
/// then gives each item `refile.put` names its position in each collection there, filing it
/// where it is not in it. Items that are not there or that `actor` does not see, trashed ones
/// unless `may_triage`, are passed over, and so are those already as asked.
pub fn refile(
    tx: &Transaction<'_>,
    refile: &Refile,
    actor: Actor,
    may_triage: bool,
) -> Result<Changed, Error> {
    if refile.put.is_empty() && refile.take.is_none() {
        return Err(Error::Invalid("`refile` has `put`, `take` or both".into()));
    }
    let (mut named, mut places) = (HashSet::new(), HashSet::new());
    for put in &refile.put {
        if !places.insert(put.collection.0) {
            let why = "`put` names a collection twice";
            return Err(Error::Invalid(why.into()));
        }
        let mut here = HashSet::new();
        for was in &put.was {
            if !here.insert(was.item) {
                let item = was.item;
                return Err(Error::Invalid(format!("the item {item} is named twice")));
            }
            if !(-POSITIONS..=POSITIONS).contains(&was.position) {
                return Err(Error::Invalid(format!(
                    "a position is from -{POSITIONS} to {POSITIONS}"
                )));
            }
        }
        named.extend(here);
    }
    named.extend(refile.take.iter().flat_map(|take| &take.items));
    if named.len() > SELECTION_IDS {
        return Err(Error::Invalid(format!(
            "`refile` names at most {SELECTION_IDS} items"
        )));
    }
    let put = refile.put.iter().map(|put| put.collection);
    let take = refile.take.as_ref().map(|take| take.collection);
    for collection in take.into_iter().chain(put) {
        check_regular(tx, collection)?;
    }

    let seen = seen_of(tx, named, actor, may_triage)?;
    let now = crate::accounts::now();
    // Whether each item changed was only moved.
    let mut written: HashMap<ItemId, bool> = HashMap::new();
    if let Some(take) = &refile.take {
        for item in take.items.iter().filter(|item| seen.contains(item)) {
            if take_out(tx, take.collection, *item)?.is_some() {
                written.insert(*item, false);
            }
        }
    }
    for put in &refile.put {
        for was in put.was.iter().filter(|was| seen.contains(&was.item)) {
            match item_position(tx, put.collection, was.item)? {
                None => {
                    put_in(tx, put.collection, was.item, was.position, now, actor)?;
                    written.insert(was.item, false);
                }
                Some(position) if position != was.position => {
                    let key = was.item.as_bytes();
                    set_position(tx, &ITEMS, Some(put.collection.0), key, was.position)?;
                    written.entry(was.item).or_insert(true);
                }
                Some(_) => {}
            }
        }
    }
    Ok(Edited::written(tx, written, actor)?.changed(|_| String::new())?)
}

#[cfg(test)]
mod tests {
    use hoard_api::{Kind, SmartQuery};

    use super::*;
    use crate::accounts::new_database;
    use crate::blobs::{self, BlobId};
    use crate::items::{NewItem, NewVersion};

    const SEES: Actor = Actor {
        user: 1,
        sees_sensitive: true,
    };
    const BLIND: Actor = Actor {
        user: 1,
        sees_sensitive: false,
    };

    fn make(connection: &mut Connection, new: &NewCollection) -> Result<CollectionId, Error> {
        let tx = connection.transaction().unwrap();
        let id = create(&tx, new, 1)?;
        tx.commit().unwrap();
        Ok(id)
    }

    fn collection(
        connection: &mut Connection,
        name: &str,
        parent: Option<CollectionId>,
    ) -> CollectionId {
        make(
            connection,
            &NewCollection {
                name: name.into(),
                parent,
                smart: None,
            },
        )
        .unwrap()
    }

    fn smart(
        connection: &mut Connection,
        name: &str,
        parent: Option<CollectionId>,
    ) -> CollectionId {
        make(
            connection,
            &NewCollection {
                name: name.into(),
                parent,
                smart: Some(SmartQuery {
                    query: "title:cats".into(),
                    sort: None,
                }),
            },
        )
        .unwrap()
    }

    fn item(connection: &mut Connection, seed: u8) -> ItemId {
        let tx = connection.transaction().unwrap();
        let id = items::create(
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
        items::make_ready(&tx, id).unwrap();
        tx.commit().unwrap();
        id
    }

    fn patch(
        connection: &mut Connection,
        id: CollectionId,
        change: &CollectionChange,
    ) -> Result<(), Error> {
        let tx = connection.transaction().unwrap();
        self::change(&tx, id, change)?;
        tx.commit().unwrap();
        Ok(())
    }

    fn move_to(
        connection: &mut Connection,
        id: CollectionId,
        parent: Option<Option<CollectionId>>,
        before: Option<Option<CollectionId>>,
    ) -> Result<(), Error> {
        patch(
            connection,
            id,
            &CollectionChange {
                parent,
                before,
                ..CollectionChange::default()
            },
        )
    }

    fn file(
        connection: &mut Connection,
        id: CollectionId,
        change: &CollectionItemsChange,
        actor: Actor,
    ) -> Result<ItemsChanged, Error> {
        let tx = connection.transaction().unwrap();
        let changed = change_items(&tx, id, change, actor, true)?;
        tx.commit().unwrap();
        Ok(changed)
    }

    fn add(connection: &mut Connection, id: CollectionId, items: &[ItemId]) {
        let change = CollectionItemsChange {
            add: items.to_vec(),
            ..CollectionItemsChange::default()
        };
        file(connection, id, &change, SEES).unwrap();
    }

    fn move_items(
        connection: &mut Connection,
        id: CollectionId,
        items: &[ItemId],
        before: Option<ItemId>,
    ) -> Result<ItemsChanged, Error> {
        let change = CollectionItemsChange {
            move_items: Some(ItemsMove {
                items: items.to_vec(),
                before,
                ..ItemsMove::default()
            }),
            ..CollectionItemsChange::default()
        };
        file(connection, id, &change, SEES)
    }

    fn items_of(positions: &[ItemPosition]) -> Vec<ItemId> {
        positions.iter().map(|position| position.item).collect()
    }

    /// The items of the collection in its order.
    fn order(connection: &Connection, id: CollectionId) -> Vec<ItemId> {
        connection
            .prepare(
                "SELECT item_id FROM collection_items WHERE collection_id = ?1 \
                 ORDER BY position, item_id",
            )
            .unwrap()
            .query_map([id.0], |row| {
                let bytes: Vec<u8> = row.get(0)?;
                Ok(ItemId::from_bytes(bytes.try_into().unwrap()))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn ask(
        parent: Option<CollectionId>,
        offset: u32,
        limit: u32,
        until: Option<i64>,
    ) -> ChildrenRequest {
        ChildrenRequest {
            parent,
            offset,
            limit,
            until,
        }
    }

    fn names(range: &CollectionRange) -> Vec<&str> {
        range
            .collections
            .iter()
            .map(|collection| collection.name.as_str())
            .collect()
    }

    fn children_of(connection: &Connection, parent: Option<CollectionId>) -> Vec<String> {
        children(connection, &ask(parent, 0, 500, None), SEES)
            .unwrap()
            .collections
            .into_iter()
            .map(|collection| collection.name)
            .collect()
    }

    fn count(connection: &Connection, id: CollectionId, actor: Actor) -> Option<u64> {
        find(connection, id, actor).unwrap().unwrap().item_count
    }

    #[test]
    fn a_name_is_unique_among_siblings_compared_as_tags_are() {
        let mut db = new_database();
        let travel = collection(&mut db, "Travel", None);
        let work = collection(&mut db, "Work", None);
        for (name, taken) in [
            ("Travel", " travel "),
            ("Straße", "STRASSE"),
            ("ΟΔΟΣ", "οδος"),
        ] {
            collection(&mut db, name, Some(work));
            let again = make(
                &mut db,
                &NewCollection {
                    name: taken.into(),
                    parent: Some(work),
                    smart: None,
                },
            );
            assert!(matches!(again, Err(Error::NameTaken)), "{taken}");
        }
        let at_top = make(
            &mut db,
            &NewCollection {
                name: "TRAVEL".into(),
                parent: None,
                smart: None,
            },
        );
        assert!(matches!(at_top, Err(Error::NameTaken)));
        // The same name in another parent, and at the top level and inside one, is fine.
        collection(&mut db, "Work", Some(travel));
        for bad in ["", "  ", "a\nb", &"x".repeat(200)] {
            let result = make(
                &mut db,
                &NewCollection {
                    name: bad.into(),
                    parent: None,
                    smart: None,
                },
            );
            assert!(matches!(result, Err(Error::Invalid(_))), "{bad:?}");
        }
    }

    #[test]
    fn a_name_is_kept_in_nfc_without_invisible_characters_and_compared_so() {
        let mut db = new_database();
        let a = collection(&mut db, "Poke\u{301}mon\u{200b}", None);
        assert_eq!(find(&db, a, SEES).unwrap().unwrap().name, "Pok\u{e9}mon");
        let again = make(
            &mut db,
            &NewCollection {
                name: "Pok\u{e9}mon".into(),
                parent: None,
                smart: None,
            },
        );
        assert!(matches!(again, Err(Error::NameTaken)));
    }

    #[test]
    fn renaming_to_another_case_changes_the_spelling_and_a_sibling_name_is_taken() {
        let mut db = new_database();
        let a = collection(&mut db, "Holidays", None);
        collection(&mut db, "Work", None);
        let rename = |name: &str| CollectionChange {
            name: Some(name.into()),
            ..CollectionChange::default()
        };
        patch(&mut db, a, &rename("HOLIDAYS")).unwrap();
        assert_eq!(find(&db, a, SEES).unwrap().unwrap().name, "HOLIDAYS");
        assert!(matches!(
            patch(&mut db, a, &rename("work")),
            Err(Error::NameTaken)
        ));
        assert_eq!(find(&db, a, SEES).unwrap().unwrap().name, "HOLIDAYS");
    }

    #[test]
    fn a_smart_collection_has_no_children_and_a_parent_must_be_a_collection() {
        let mut db = new_database();
        let regular = collection(&mut db, "R", None);
        let smarty = smart(&mut db, "S", Some(regular));
        for parent in [smarty, CollectionId(999)] {
            let result = make(
                &mut db,
                &NewCollection {
                    name: "child".into(),
                    parent: Some(parent),
                    smart: None,
                },
            );
            assert!(matches!(result, Err(Error::Invalid(_))), "{parent:?}");
        }
        // Nor can a collection be moved under one.
        let other = collection(&mut db, "Other", None);
        assert!(matches!(
            move_to(&mut db, other, Some(Some(smarty)), None),
            Err(Error::Invalid(_))
        ));
        let found = find(&db, smarty, SEES).unwrap().unwrap();
        assert_eq!(
            (found.kind, found.item_count, found.query.as_deref()),
            (CollectionKind::Smart, Some(0), Some("title:cats"))
        );
        assert_eq!(found.parent, Some(regular));
        let range = children(&db, &ask(Some(smarty), 0, 10, None), SEES).unwrap();
        assert_eq!((range.total, range.until), (0, None));
    }

    #[test]
    fn collections_are_made_at_the_end_in_their_manual_order() {
        let mut db = new_database();
        let b = collection(&mut db, "b", None);
        collection(&mut db, "a", None);
        collection(&mut db, "c", None);
        assert_eq!(children_of(&db, None), ["b", "a", "c"]);
        let inner = collection(&mut db, "x", Some(b));
        assert_eq!(children_of(&db, Some(b)), ["x"]);
        assert_eq!(find(&db, inner, SEES).unwrap().unwrap().parent, Some(b));
    }

    #[test]
    fn reordering_moves_a_collection_before_a_sibling_or_to_the_end() {
        let mut db = new_database();
        let a = collection(&mut db, "a", None);
        let b = collection(&mut db, "b", None);
        let c = collection(&mut db, "c", None);
        let d = collection(&mut db, "d", None);
        move_to(&mut db, d, None, Some(Some(b))).unwrap();
        assert_eq!(children_of(&db, None), ["a", "d", "b", "c"]);
        move_to(&mut db, a, None, Some(None)).unwrap();
        assert_eq!(children_of(&db, None), ["d", "b", "c", "a"]);
        // To the front, where there is no one before.
        move_to(&mut db, c, None, Some(Some(d))).unwrap();
        assert_eq!(children_of(&db, None), ["c", "d", "b", "a"]);
        // Before itself, or a non-sibling, is refused.
        let inner = collection(&mut db, "inner", Some(a));
        for before in [c, inner, CollectionId(999)] {
            let result = move_to(&mut db, c, None, Some(Some(before)));
            assert!(matches!(result, Err(Error::Invalid(_))), "{before:?}");
        }
        assert_eq!(children_of(&db, None), ["c", "d", "b", "a"]);
    }

    #[test]
    fn many_moves_into_one_gap_renumber_the_siblings_and_keep_the_order() {
        let mut db = new_database();
        collection(&mut db, "first", None);
        let last = collection(&mut db, "last", None);
        let mut expected = vec![];
        // Each is made at the end, then moved just before `last`: halving the gap each
        // time, until none is left.
        for n in 0..14 {
            let id = collection(&mut db, &format!("m{n}"), None);
            move_to(&mut db, id, None, Some(Some(last))).unwrap();
            expected.push(format!("m{n}"));
        }
        let mut all = vec!["first".to_owned()];
        all.extend(expected);
        all.push("last".into());
        assert_eq!(children_of(&db, None), all);
        let positions: Vec<i64> = db
            .prepare("SELECT position FROM collections ORDER BY position, id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let mut distinct = positions.clone();
        distinct.dedup();
        assert_eq!(distinct, positions);
    }

    #[test]
    fn a_collection_moves_to_another_parent_at_the_end_or_before_a_sibling() {
        let mut db = new_database();
        let a = collection(&mut db, "A", None);
        let b = collection(&mut db, "B", None);
        let x = collection(&mut db, "x", Some(a));
        let y = collection(&mut db, "y", Some(b));
        let z = collection(&mut db, "z", Some(b));
        move_to(&mut db, x, Some(Some(b)), None).unwrap();
        assert_eq!(children_of(&db, Some(b)), ["y", "z", "x"]);
        assert!(children_of(&db, Some(a)).is_empty());
        move_to(&mut db, z, Some(Some(a)), None).unwrap();
        move_to(&mut db, z, Some(Some(b)), Some(Some(y))).unwrap();
        assert_eq!(children_of(&db, Some(b)), ["z", "y", "x"]);
        // To the top level, at the end.
        move_to(&mut db, y, Some(None), None).unwrap();
        assert_eq!(children_of(&db, None), ["A", "B", "y"]);
        // The same parent and no `before` leaves it where it is.
        move_to(&mut db, z, Some(Some(b)), None).unwrap();
        assert_eq!(children_of(&db, Some(b)), ["z", "x"]);
    }

    #[test]
    fn a_move_into_itself_beneath_or_to_no_collection_is_refused_and_a_name_clash_too() {
        let mut db = new_database();
        let a = collection(&mut db, "A", None);
        let b = collection(&mut db, "B", Some(a));
        let c = collection(&mut db, "C", Some(b));
        for (id, parent) in [(a, a), (a, c), (a, b), (b, c), (a, CollectionId(999))] {
            let result = move_to(&mut db, id, Some(Some(parent)), None);
            assert!(
                matches!(result, Err(Error::Invalid(_))),
                "{id:?} {parent:?}"
            );
        }
        assert!(matches!(
            patch(&mut db, CollectionId(999), &CollectionChange::default()),
            Err(Error::NotFound)
        ));
        // A name the new parent has: the move fails.
        let top_b = collection(&mut db, "B", None);
        let result = move_to(&mut db, top_b, Some(Some(a)), None);
        assert!(matches!(result, Err(Error::NameTaken)));
        // A rename that came along with a move that fails is not applied either.
        let result = patch(
            &mut db,
            top_b,
            &CollectionChange {
                name: Some("Renamed".into()),
                parent: Some(Some(CollectionId(999))),
                ..CollectionChange::default()
            },
        );
        assert!(matches!(result, Err(Error::Invalid(_))));
        let result = patch(
            &mut db,
            top_b,
            &CollectionChange {
                name: Some("Renamed".into()),
                parent: Some(Some(a)),
                before: Some(Some(CollectionId(999))),
                ..CollectionChange::default()
            },
        );
        assert!(matches!(result, Err(Error::Invalid(_))));
        let found = find(&db, top_b, SEES).unwrap().unwrap();
        assert_eq!((found.name.as_str(), found.parent), ("B", None));
        // A rename to avoid the clash, in the same change, works.
        patch(
            &mut db,
            top_b,
            &CollectionChange {
                name: Some("B2".into()),
                parent: Some(Some(a)),
                ..CollectionChange::default()
            },
        )
        .unwrap();
        assert_eq!(children_of(&db, Some(a)), ["B", "B2"]);
    }

    /// Carries out a move of several, or a restore.
    fn arranged(
        connection: &mut Connection,
        request: &CollectionsMove,
    ) -> Result<Vec<CollectionPlace>, Error> {
        let tx = connection.transaction().unwrap();
        let was = arrange(&tx, request)?;
        tx.commit().unwrap();
        Ok(was)
    }

    fn restoring(places: Vec<CollectionPlace>) -> CollectionsMove {
        CollectionsMove {
            restore: Some(places),
            ..CollectionsMove::default()
        }
    }

    #[test]
    fn a_restore_that_would_close_a_circle_between_two_is_refused() {
        let mut db = new_database();
        let a = collection(&mut db, "a", None);
        let b = collection(&mut db, "b", None);
        let places = vec![had_place(a.0, Some(b.0), 1), had_place(b.0, Some(a.0), 1)];
        let result = arranged(&mut db, &restoring(places));
        assert!(matches!(result, Err(Error::Invalid(_))), "{result:?}");
    }

    #[test]
    fn two_that_share_a_name_swap_parents() {
        let mut db = new_database();
        let one = collection(&mut db, "one", None);
        let two = collection(&mut db, "two", None);
        let first = collection(&mut db, "Same", Some(one));
        let second = collection(&mut db, "same", Some(two));
        let places = vec![
            had_place(first.0, Some(two.0), GAP),
            had_place(second.0, Some(one.0), GAP),
        ];
        arranged(&mut db, &restoring(places)).unwrap();
        assert_eq!(children_of(&db, Some(one)), ["same"]);
        assert_eq!(children_of(&db, Some(two)), ["Same"]);
    }

    #[test]
    fn a_move_that_renumbers_is_put_back_exactly() {
        let mut db = new_database();
        let ids: Vec<CollectionId> = ["a", "b", "c"]
            .iter()
            .map(|name| collection(&mut db, name, None))
            .collect();
        for (position, id) in ids.iter().enumerate() {
            db.execute(
                "UPDATE collections SET position = ?2 WHERE id = ?1",
                params![id.0, position as i64],
            )
            .unwrap();
        }
        let request = CollectionsMove {
            collections: Some(vec![ids[2]]),
            parent: Some(None),
            before: Some(ids[1]),
            ..CollectionsMove::default()
        };
        let was = arranged(&mut db, &request).unwrap();
        assert_eq!(children_of(&db, None), ["a", "c", "b"]);
        assert_eq!(was.len(), 2, "`a` is renumbered to make room: {was:?}");
        arranged(&mut db, &restoring(was)).unwrap();
        assert_eq!(children_of(&db, None), ["a", "b", "c"]);
        for (position, id) in ids.iter().enumerate() {
            assert_eq!(
                position_of(&db, &COLLECTIONS, None, &id.0).unwrap(),
                position as i64
            );
        }
    }

    fn smart_sorted(db: &mut Connection, name: &str, sort: &str) -> CollectionId {
        let id = smart(db, name, None);
        db.execute(
            "UPDATE collections SET sort = ?2 WHERE id = ?1",
            params![id.0, sort],
        )
        .unwrap();
        id
    }

    fn saved_sort(db: &Connection, id: CollectionId) -> Option<String> {
        db.query_row(
            "SELECT sort FROM collections WHERE id = ?1",
            [id.0],
            |row| row.get(0),
        )
        .unwrap()
    }

    #[test]
    fn renaming_a_sort_key_rewrites_only_the_sorts_that_name_it() {
        let mut db = new_database();
        let garbage = smart_sorted(&mut db, "G", "no sort at all");
        let spaced = smart_sorted(&mut db, "S", " mood :DESC");
        let plain = smart_sorted(&mut db, "P", "Mood:asc");
        let built_in = smart_sorted(&mut db, "B", "title:asc");
        let other = smart_sorted(&mut db, "O", "Other:desc");
        let regular = collection(&mut db, "R", None);
        rename_sort_key(&db, "mood", "Feeling").unwrap();
        assert_eq!(saved_sort(&db, garbage).as_deref(), Some("no sort at all"));
        assert_eq!(saved_sort(&db, spaced).as_deref(), Some("Feeling:desc"));
        assert_eq!(saved_sort(&db, plain).as_deref(), Some("Feeling:asc"));
        assert_eq!(saved_sort(&db, built_in).as_deref(), Some("title:asc"));
        assert_eq!(saved_sort(&db, other).as_deref(), Some("Other:desc"));
        assert_eq!(saved_sort(&db, regular), None);

        // A rename that only changes case.
        rename_sort_key(&db, "feeling", "FEELING").unwrap();
        assert_eq!(saved_sort(&db, plain).as_deref(), Some("FEELING:asc"));
    }

    #[test]
    fn a_query_and_sort_belong_to_smart_collections_only() {
        let mut db = new_database();
        let regular = collection(&mut db, "R", None);
        let smarty = smart(&mut db, "S", None);
        for bad in [
            CollectionChange {
                query: Some("x".into()),
                ..CollectionChange::default()
            },
            CollectionChange {
                sort: Some(None),
                ..CollectionChange::default()
            },
        ] {
            assert!(matches!(
                patch(&mut db, regular, &bad),
                Err(Error::Invalid(_))
            ));
        }
        patch(
            &mut db,
            smarty,
            &CollectionChange {
                query: Some("title:dogs".into()),
                sort: Some(Some("Title:asc".into())),
                ..CollectionChange::default()
            },
        )
        .unwrap();
        let found = find(&db, smarty, SEES).unwrap().unwrap();
        assert_eq!(
            (found.query.as_deref(), found.sort.as_deref()),
            (Some("title:dogs"), Some("title:asc"))
        );
        patch(
            &mut db,
            smarty,
            &CollectionChange {
                sort: Some(None),
                ..CollectionChange::default()
            },
        )
        .unwrap();
        assert_eq!(find(&db, smarty, SEES).unwrap().unwrap().sort, None);
        // An empty query is stored.
        patch(
            &mut db,
            smarty,
            &CollectionChange {
                query: Some(String::new()),
                ..CollectionChange::default()
            },
        )
        .unwrap();
        assert_eq!(
            find(&db, smarty, SEES).unwrap().unwrap().query.as_deref(),
            Some("")
        );
    }

    #[test]
    fn a_collection_has_its_path_from_the_top_level() {
        let mut db = new_database();
        let a = collection(&mut db, "A", None);
        let b = collection(&mut db, "B", Some(a));
        let c = collection(&mut db, "C", Some(b));
        let found = find(&db, c, SEES).unwrap().unwrap();
        let path: Vec<_> = found
            .path
            .iter()
            .map(|step| (step.id, step.name.as_str()))
            .collect();
        assert_eq!(path, [(a, "A"), (b, "B")]);
        assert!(find(&db, a, SEES).unwrap().unwrap().path.is_empty());
        assert!(find(&db, CollectionId(99), SEES).unwrap().is_none());
    }

    #[test]
    fn children_are_ranged_with_a_snapshot_that_leaves_out_later_collections() {
        let mut db = new_database();
        collection(&mut db, "one", None);
        collection(&mut db, "two", None);
        let three = collection(&mut db, "three", None);
        let first = children(&db, &ask(None, 0, 2, None), SEES).unwrap();
        assert_eq!((names(&first), first.total), (vec!["one", "two"], 3));
        assert_eq!(first.until, Some(three.0));
        collection(&mut db, "four", None);
        let later = children(&db, &ask(None, 2, 5, first.until), SEES).unwrap();
        assert_eq!((names(&later), later.total), (vec!["three"], 3));
        let reload = children(&db, &ask(None, 0, 10, None), SEES).unwrap();
        assert_eq!(names(&reload), ["one", "two", "three", "four"]);
        assert!(matches!(
            children(&db, &ask(Some(CollectionId(999)), 0, 10, None), SEES),
            Err(Error::NotFound)
        ));
        for limit in [0, 501] {
            assert!(matches!(
                children(&db, &ask(None, 0, limit, None), SEES),
                Err(Error::Invalid(_))
            ));
        }
    }

    #[test]
    fn deleting_removes_the_subtree_and_its_pairs_and_no_items() {
        let mut db = new_database();
        let a = collection(&mut db, "A", None);
        let b = collection(&mut db, "B", Some(a));
        let c = collection(&mut db, "C", Some(b));
        let other = collection(&mut db, "Other", None);
        let x = item(&mut db, 1);
        let y = item(&mut db, 2);
        add(&mut db, a, &[x]);
        add(&mut db, c, &[x, y]);
        add(&mut db, other, &[x]);
        db.execute("UPDATE items SET changed_at = 5", []).unwrap();
        let tx = db.transaction().unwrap();
        delete(&tx, a).unwrap();
        tx.commit().unwrap();
        for gone in [a, b, c] {
            assert!(find(&db, gone, SEES).unwrap().is_none(), "{gone:?}");
        }
        assert_eq!(order(&db, other), [x]);
        let pairs: i64 = db
            .query_row("SELECT count(*) FROM collection_items", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(pairs, 1);
        let items: i64 = db
            .query_row("SELECT count(*) FROM items", [], |row| row.get(0))
            .unwrap();
        assert_eq!(items, 2);
        let changed: Vec<i64> = db
            .prepare("SELECT changed_at FROM items")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(changed, [5, 5]);
        let tx = db.transaction().unwrap();
        assert!(matches!(delete(&tx, a), Err(Error::NotFound)));
    }

    #[test]
    fn a_collection_id_is_not_given_again() {
        let mut db = new_database();
        let a = collection(&mut db, "A", None);
        let tx = db.transaction().unwrap();
        delete(&tx, a).unwrap();
        tx.commit().unwrap();
        let b = collection(&mut db, "B", None);
        assert!(b > a);
    }

    #[test]
    fn items_are_added_at_the_end_in_the_order_given_and_what_is_there_stays() {
        let mut db = new_database();
        let c = collection(&mut db, "C", None);
        let (x, y, z) = (item(&mut db, 1), item(&mut db, 2), item(&mut db, 3));
        let changed = file(
            &mut db,
            c,
            &CollectionItemsChange {
                add: vec![z, x, z],
                ..CollectionItemsChange::default()
            },
            SEES,
        )
        .unwrap();
        assert_eq!(
            (changed.added.clone(), order(&db, c)),
            (vec![z, x], vec![z, x])
        );
        let unfiled = item(&mut db, 9);
        let changed = file(
            &mut db,
            c,
            &CollectionItemsChange {
                add: vec![x, y],
                remove: vec![unfiled],
                ..CollectionItemsChange::default()
            },
            SEES,
        )
        .unwrap();
        assert_eq!(
            (changed.added, changed.removed, order(&db, c)),
            (vec![y], vec![], vec![z, x, y])
        );
        let changed = file(
            &mut db,
            c,
            &CollectionItemsChange {
                remove: vec![x, x],
                ..CollectionItemsChange::default()
            },
            SEES,
        )
        .unwrap();
        assert_eq!(
            (items_of(&changed.removed), order(&db, c)),
            (vec![x], vec![z, y])
        );
        assert_eq!(of_item(&db, y).unwrap()[0].id, c);
    }

    #[test]
    fn adding_and_removing_set_the_changed_date_and_a_request_that_changes_nothing_does_not() {
        let mut db = new_database();
        let c = collection(&mut db, "C", None);
        let (x, y) = (item(&mut db, 1), item(&mut db, 2));
        let reset = |db: &Connection| {
            db.execute("UPDATE items SET changed_at = 5, changed_by = NULL", [])
                .unwrap();
        };
        let marks = |db: &Connection, id: ItemId| -> (i64, Option<i64>) {
            db.query_row(
                "SELECT changed_at, changed_by FROM items WHERE id = ?1",
                [id.as_bytes().as_slice()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
        };
        reset(&db);
        add(&mut db, c, &[x]);
        let (at, by) = marks(&db, x);
        assert!(at > 5);
        assert_eq!(by, Some(1));
        assert_eq!(marks(&db, y), (5, None));
        // Nothing differs.
        reset(&db);
        let changed = file(
            &mut db,
            c,
            &CollectionItemsChange {
                add: vec![x],
                remove: vec![y],
                ..CollectionItemsChange::default()
            },
            SEES,
        )
        .unwrap();
        assert_eq!(changed, ItemsChanged::default());
        assert_eq!(marks(&db, x), (5, None));
        // Removing.
        file(
            &mut db,
            c,
            &CollectionItemsChange {
                remove: vec![x],
                ..CollectionItemsChange::default()
            },
            SEES,
        )
        .unwrap();
        assert!(marks(&db, x).0 > 5);
    }

    #[test]
    fn moving_items_before_another_or_to_the_end_keeps_the_order_given() {
        let mut db = new_database();
        let c = collection(&mut db, "C", None);
        let ids: Vec<ItemId> = (1..=6).map(|seed| item(&mut db, seed)).collect();
        add(&mut db, c, &ids);
        db.execute("UPDATE items SET changed_at = 5", []).unwrap();
        let (a, b, cc, d, e, f) = (ids[0], ids[1], ids[2], ids[3], ids[4], ids[5]);
        let changed = move_items(&mut db, c, &[e, a], Some(cc)).unwrap();
        assert_eq!(items_of(&changed.moved), [e, a]);
        assert_eq!(order(&db, c), [b, e, a, cc, d, f]);
        // The moved items' changed dates do not change.
        let dates: Vec<i64> = db
            .prepare("SELECT changed_at FROM items")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(dates.iter().all(|date| *date == 5));
        move_items(&mut db, c, &[a, b], None).unwrap();
        assert_eq!(order(&db, c), [e, cc, d, f, a, b]);
        // To the front.
        move_items(&mut db, c, &[b], Some(e)).unwrap();
        assert_eq!(order(&db, c), [b, e, cc, d, f, a]);
        // Repeats count once.
        move_items(&mut db, c, &[f, f, d], Some(b)).unwrap();
        assert_eq!(order(&db, c), [f, d, b, e, cc, a]);
    }

    /// The collection's items with their positions, in its order.
    fn positions(db: &Connection, id: CollectionId) -> Vec<(ItemId, i64)> {
        db.prepare(
            "SELECT item_id, position FROM collection_items WHERE collection_id = ?1 \
             ORDER BY position, item_id",
        )
        .unwrap()
        .query_map([id.0], |row| Ok((id_from(row, 0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    }

    /// What a reorder answers is every position it changed, so that putting them back
    /// leaves the collection as it was, whether or not there was room and with ties.
    #[test]
    fn putting_back_what_a_reorder_answered_restores_every_position() {
        let mut db = new_database();
        let c = collection(&mut db, "C", None);
        let ids: Vec<ItemId> = (1..=6).map(|seed| item(&mut db, seed)).collect();
        add(&mut db, c, &ids);
        for (at, renumbers) in [
            ([1024, 2048, 3072, 4096, 5120, 6144], false),
            ([1, 2, 3, 4, 5, 6], true),
            ([512, 1023, 1024, 1025, 1026, 1027], true),
            ([7, 7, 7, 7, 7, 7], true),
            ([1, 5, 5, 5, 9000, 9000], true),
        ] {
            for (n, position) in at.into_iter().enumerate() {
                db.execute(
                    "UPDATE collection_items SET position = ?2 WHERE item_id = ?1",
                    params![ids[n].as_bytes(), position],
                )
                .unwrap();
            }
            let before = positions(&db, c);
            let start: Vec<ItemId> = before.iter().map(|(item, _)| *item).collect();
            let mut any_renumbered = false;
            for (moved, to) in [
                (vec![0], Some(2)),
                (vec![4, 1], Some(3)),
                (vec![5], Some(0)),
                (vec![0, 3], None),
            ] {
                let what = format!("{at:?}: {moved:?} before {to:?}");
                let named: Vec<ItemId> = moved.iter().map(|n| start[*n]).collect();
                let changed = move_items(&mut db, c, &named, to.map(|n: usize| start[n])).unwrap();
                let after = positions(&db, c);
                let mut expected: Vec<ItemId> = start.clone();
                expected.retain(|item| !named.contains(item));
                let place = match to {
                    Some(n) => expected.iter().position(|item| *item == start[n]).unwrap(),
                    None => expected.len(),
                };
                expected.splice(place..place, named.iter().copied());
                assert_eq!(order(&db, c), expected, "{what}");

                let differing: HashMap<ItemId, i64> = before
                    .iter()
                    .filter(|row| !after.contains(row))
                    .copied()
                    .collect();
                let answered: HashMap<ItemId, i64> = changed
                    .moved
                    .iter()
                    .map(|moved| (moved.item, moved.position))
                    .collect();
                assert_eq!(answered, differing, "{what}");
                any_renumbered |= answered.keys().any(|item| !named.contains(item));
                // Those named are told of, also where a renumbering left one its position.
                let told: Vec<ItemId> = changed.touched.iter().map(|(item, _)| *item).collect();
                assert_eq!(told, named, "{what}");

                let undo = Refile {
                    put: vec![hoard_api::PutItems {
                        collection: c,
                        was: changed.moved,
                    }],
                    take: None,
                };
                let tx = db.transaction().unwrap();
                let undone = refile(&tx, &undo, SEES, true).unwrap();
                tx.commit().unwrap();
                assert_eq!(undone.count, differing.len() as u64, "{what}");
                assert_eq!(positions(&db, c), before, "{what}");
            }
            assert_eq!(any_renumbered, renumbers, "{at:?}");
        }
    }

    /// A renumbering ends where the rows a gap apart have taken up the shift, however many
    /// rows are before them.
    #[test]
    fn a_renumbering_changes_as_many_rows_as_it_makes_room_for() {
        let mut db = new_database();
        let c = collection(&mut db, "C", None);
        db.execute_batch(
            "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < 20000)
             INSERT INTO items (id, added_at, changed_at)
                 SELECT unhex(printf('%032x', n)), n, n FROM seq;
             INSERT INTO collection_items (collection_id, item_id, position, added_at)
                 SELECT 1, id, 1024 * added_at, 0 FROM items;
             UPDATE collection_items SET position = 1024 * 20000 - 1
                 WHERE position = 1024 * 19999;",
        )
        .unwrap();
        assert_eq!(c, CollectionId(1));
        let before = positions(&db, c);
        let start = order(&db, c);
        let last = start[19_999];
        for (count, bound) in [(1, 8), (1_024, 2 * 1_024 + 8)] {
            let named = &start[..count];
            let moved = move_items(&mut db, c, named, Some(last)).unwrap().moved;
            assert!(moved.len() > count, "{count}: it renumbered");
            assert!(moved.len() <= bound, "{count}: {} changed", moved.len());
            let expected = [&start[count..19_999], named, &[last]].concat();
            assert_eq!(order(&db, c), expected, "{count}");
            let put = Refile {
                put: vec![hoard_api::PutItems {
                    collection: c,
                    was: moved,
                }],
                take: None,
            };
            let tx = db.transaction().unwrap();
            refile(&tx, &put, SEES, true).unwrap();
            tx.commit().unwrap();
            assert_eq!(positions(&db, c), before, "{count}");
        }

        // Drop after drop in one spot.
        let mut expected = start;
        for round in 0..300 {
            let moved = expected.remove(0);
            expected.insert(19_998, moved);
            move_items(&mut db, c, &[moved], Some(last)).unwrap();
            if round % 10 == 9 {
                assert_eq!(order(&db, c), expected, "round {round}");
            }
        }
    }

    /// Refused before the selection is read, which may be of a whole library.
    #[test]
    fn everything_with_an_order_is_refused_before_it_is_read() {
        let mut db = new_database();
        let c = collection(&mut db, "C", None);
        let within = hoard_api::Within::Place {
            place: hoard_api::Place::All,
        };
        let of = Selection::All(hoard_api::Everything {
            r#in: within.clone(),
            sort: None,
            until: 5,
            except: vec![],
        });
        let file = FileItems {
            into: c,
            out_of: None,
            before: None,
            order: Some(hoard_api::GridOrder {
                r#in: within,
                sort: None,
            }),
        };
        let tx = db.transaction().unwrap();
        let resolved = selection::resolve(&tx, &of, SEES, true).unwrap();
        let refused = file_over(&tx, &of, resolved, &file, SEES, true);
        assert!(matches!(
            refused,
            Err(selection::Error::Collections(Error::Invalid(_)))
        ));
        assert!(tx.prepare("SELECT 1 FROM temp.edited").is_err());
    }

    /// Every role that files may triage, so only here: an `order` of the Trash is refused,
    /// not taken as one of a grid that cannot be read.
    #[test]
    fn an_order_of_the_trash_is_refused_without_triage() {
        let mut db = new_database();
        let c = collection(&mut db, "C", None);
        let of = Selection::Items(vec![item(&mut db, 1)]);
        let file = FileItems {
            into: c,
            out_of: None,
            before: None,
            order: Some(hoard_api::GridOrder {
                r#in: hoard_api::Within::Place {
                    place: hoard_api::Place::Trash,
                },
                sort: None,
            }),
        };
        let tx = db.transaction().unwrap();
        let resolved = selection::resolve(&tx, &of, SEES, false).unwrap();
        let refused = file_over(&tx, &of, resolved, &file, SEES, false);
        assert!(matches!(refused, Err(selection::Error::Trash)));
    }

    #[test]
    fn a_reorder_of_more_than_the_limit_answers_no_positions() {
        let mut db = new_database();
        let c = collection(&mut db, "C", None);
        let ids: Vec<ItemId> = (1..=3).map(|seed| item(&mut db, seed)).collect();
        add(&mut db, c, &ids);
        let changed = move_items(&mut db, c, &[ids[2], ids[1]], Some(ids[0])).unwrap();
        assert_eq!(changed.clone().answer(2).moved, Some(changed.moved.clone()));
        assert_eq!(changed.answer(1).moved, None);
    }

    #[test]
    fn a_filing_of_more_than_the_limit_counts_and_names_none() {
        let mut db = new_database();
        let (from, to) = (
            collection(&mut db, "From", None),
            collection(&mut db, "To", None),
        );
        let ids: Vec<ItemId> = (1..=3).map(|seed| item(&mut db, seed)).collect();
        add(&mut db, from, &ids);
        let of = Selection::Items(ids.clone());
        for (limit, named) in [(3, true), (2, false)] {
            let tx = db.transaction().unwrap();
            let resolve = || selection::resolve(&tx, &of, SEES, true).unwrap();
            let into = FileItems {
                into: to,
                out_of: Some(from),
                before: None,
                order: None,
            };
            let filed = file_over_naming(&tx, &of, resolve(), &into, SEES, true, limit).unwrap();
            assert_eq!(filed.changed.count, 3);
            assert_eq!(filed.changed.ids.is_some(), named);
            assert_eq!(filed.added, Some(named.then(|| ids.clone())));
            let taken = filed.taken.unwrap();
            assert_eq!(
                taken.map(|taken| items_of(&taken)),
                named.then(|| ids.clone())
            );
            assert_eq!((order(&tx, to), order(&tx, from)), (ids.clone(), vec![]));

            let unfiled = unfile_over_naming(&tx, resolve(), to, SEES, limit).unwrap();
            assert_eq!(unfiled.changed.count, 3);
            assert_eq!(unfiled.changed.ids.is_some(), named);
            assert_eq!(unfiled.added, None);
            assert_eq!(unfiled.taken.unwrap().is_some(), named);
            assert_eq!(order(&tx, to), []);
            tx.rollback().unwrap();
        }
    }

    /// What was renumbered is named while it and the items changed can be sent back
    /// together, an item that is both counted once.
    #[test]
    fn a_filing_names_what_it_renumbered_up_to_the_limit() {
        let mut db = new_database();
        let (from, to) = (
            collection(&mut db, "From", None),
            collection(&mut db, "To", None),
        );
        let ids: Vec<ItemId> = (1..=5).map(|seed| item(&mut db, seed)).collect();
        add(&mut db, to, &ids[..3]);
        // The first is in both: taken out of one, and renumbered in the other.
        add(&mut db, from, &[ids[0], ids[3], ids[4]]);
        db.execute_batch("UPDATE collection_items SET position = position / 1024")
            .unwrap();
        let before = positions(&db, to);
        let of = Selection::Items(vec![ids[0], ids[3], ids[4]]);
        let file = FileItems {
            into: to,
            out_of: Some(from),
            before: Some(ids[2]),
            order: None,
        };
        for (limit, named) in [(4, true), (3, false)] {
            let tx = db.transaction().unwrap();
            let resolved = selection::resolve(&tx, &of, SEES, true).unwrap();
            let filed = file_over_naming(&tx, &of, resolved, &file, SEES, true, limit).unwrap();
            assert_eq!(filed.changed.count, 3);
            assert!(filed.changed.ids.is_some());
            assert_eq!(filed.added, Some(Some(ids[3..].to_vec())));
            let moved = filed.moved.expect("it was filed before an item");
            let moved: Option<HashSet<(ItemId, i64)>> =
                moved.map(|moved| moved.iter().map(|had| (had.item, had.position)).collect());
            let expected = before[..2].iter().copied().collect();
            assert_eq!(moved, named.then_some(expected), "{limit}");
            tx.rollback().unwrap();
        }
    }

    /// No role edits without `triage`, so what one who may not triage reaches is checked
    /// here and not through the API.
    #[test]
    fn a_trashed_item_is_filed_and_named_only_for_who_may_triage() {
        let mut db = new_database();
        let c = collection(&mut db, "C", None);
        let ids: Vec<ItemId> = (1..=4).map(|seed| item(&mut db, seed)).collect();
        add(&mut db, c, &ids[..3]);
        let trashed = ids[1];
        db.execute(
            "UPDATE items SET trashed_at = 5 WHERE id = ?1",
            [trashed.as_bytes()],
        )
        .unwrap();
        db.execute_batch("UPDATE collection_items SET position = position / 1024")
            .unwrap();
        let before = positions(&db, c);
        for may_triage in [true, false] {
            let tx = db.transaction().unwrap();
            // It is renumbered with the others, and answered only to who sees it.
            let change = CollectionItemsChange {
                move_items: Some(ItemsMove {
                    items: vec![ids[0]],
                    before: Some(ids[2]),
                    ..ItemsMove::default()
                }),
                ..CollectionItemsChange::default()
            };
            let moved = change_items(&tx, c, &change, SEES, may_triage)
                .unwrap()
                .moved;
            assert_ne!(positions(&tx, c)[0], before[1]);
            assert_eq!(items_of(&moved).contains(&trashed), may_triage);

            let take = Refile {
                put: vec![],
                take: Some(hoard_api::TakeItems {
                    collection: c,
                    items: vec![trashed],
                }),
            };
            let of = Selection::Items(vec![ids[3]]);
            let file = FileItems {
                into: c,
                out_of: None,
                before: Some(trashed),
                order: None,
            };
            let resolved = selection::resolve(&tx, &of, SEES, may_triage).unwrap();
            let filed = file_over(&tx, &of, resolved, &file, SEES, may_triage);
            assert_eq!(filed.is_ok(), may_triage);
            let taken = refile(&tx, &take, SEES, may_triage).unwrap();
            assert_eq!(taken.count, u64::from(may_triage));
            tx.rollback().unwrap();
        }
    }

    #[test]
    fn a_move_that_leaves_the_order_as_it_is_changes_nothing() {
        let mut db = new_database();
        let c = collection(&mut db, "C", None);
        let ids: Vec<ItemId> = (1..=4).map(|seed| item(&mut db, seed)).collect();
        add(&mut db, c, &ids);
        let positions = |db: &Connection| -> Vec<i64> {
            db.prepare("SELECT position FROM collection_items ORDER BY item_id")
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        let before = positions(&db);
        for (items, to) in [
            (vec![ids[1], ids[2]], Some(ids[3])),
            (vec![ids[3]], None),
            (vec![ids[2], ids[3]], None),
            (vec![ids[0]], Some(ids[1])),
        ] {
            let changed = move_items(&mut db, c, &items, to).unwrap();
            assert!(changed.moved.is_empty(), "{items:?}");
        }
        assert_eq!(positions(&db), before);
        assert_eq!(order(&db, c), ids);
    }

    #[test]
    fn moves_into_a_gap_that_is_used_up_renumber_and_keep_the_order() {
        let mut db = new_database();
        let c = collection(&mut db, "C", None);
        let ids: Vec<ItemId> = (1..=40).map(|seed| item(&mut db, seed)).collect();
        add(&mut db, c, &ids[..2]);
        let (first, last) = (ids[0], ids[1]);
        let mut middle = vec![];
        for id in &ids[2..] {
            add(&mut db, c, &[*id]);
            // Always just before the last: the gap before it halves each time.
            move_items(&mut db, c, &[*id], Some(last)).unwrap();
            middle.push(*id);
        }
        let mut expected = vec![first];
        expected.extend(middle);
        expected.push(last);
        assert_eq!(order(&db, c), expected);
        let positions: Vec<i64> = db
            .prepare("SELECT position FROM collection_items ORDER BY position")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
        // More items moved at once than the gap has room for.
        let c2 = collection(&mut db, "D", None);
        add(&mut db, c2, &ids);
        let many: Vec<ItemId> = ids[3..].iter().rev().copied().collect();
        move_items(&mut db, c2, &many, Some(ids[1])).unwrap();
        let mut expected: Vec<ItemId> = vec![ids[0]];
        expected.extend(&many);
        expected.extend([ids[1], ids[2]]);
        assert_eq!(order(&db, c2), expected);
    }

    #[test]
    fn what_cannot_be_filed_or_moved_is_invalid_and_applies_none_of_it() {
        let mut db = new_database();
        let c = collection(&mut db, "C", None);
        let other = collection(&mut db, "Other", None);
        let smarty = smart(&mut db, "S", None);
        let (x, y, z) = (item(&mut db, 1), item(&mut db, 2), item(&mut db, 3));
        add(&mut db, c, &[x, y]);
        add(&mut db, other, &[z]);
        let missing = ItemId::new_v7(1, [0; 10]);
        let attempts = [
            // An item that is no item.
            CollectionItemsChange {
                add: vec![z, missing],
                ..CollectionItemsChange::default()
            },
            CollectionItemsChange {
                remove: vec![missing],
                ..CollectionItemsChange::default()
            },
            // A moved item that is not in the collection, or a `before` that is not, or
            // is among the moved.
            CollectionItemsChange {
                add: vec![z],
                move_items: Some(ItemsMove {
                    items: vec![y, item_not_in(&mut db)],
                    before: None,
                    ..ItemsMove::default()
                }),
                ..CollectionItemsChange::default()
            },
            CollectionItemsChange {
                add: vec![z],
                move_items: Some(ItemsMove {
                    items: vec![y],
                    before: Some(item_not_in(&mut db)),
                    ..ItemsMove::default()
                }),
                ..CollectionItemsChange::default()
            },
            CollectionItemsChange {
                add: vec![z],
                move_items: Some(ItemsMove {
                    items: vec![x, y],
                    before: Some(y),
                    ..ItemsMove::default()
                }),
                ..CollectionItemsChange::default()
            },
        ];
        for attempt in attempts {
            let result = file(&mut db, c, &attempt, SEES);
            assert!(matches!(result, Err(Error::Invalid(_))), "{attempt:?}");
            assert_eq!(order(&db, c), [x, y]);
        }
        let add_z = CollectionItemsChange {
            add: vec![z],
            ..CollectionItemsChange::default()
        };
        assert!(matches!(
            file(&mut db, smarty, &add_z, SEES),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            file(&mut db, CollectionId(999), &add_z, SEES),
            Err(Error::NotFound)
        ));
    }

    fn item_not_in(connection: &mut Connection) -> ItemId {
        item(connection, 200)
    }

    #[test]
    fn an_item_the_actor_does_not_see_is_no_item_and_a_trashed_one_needs_triage() {
        let mut db = new_database();
        let c = collection(&mut db, "C", None);
        let (hidden, trashed) = (item(&mut db, 1), item(&mut db, 2));
        db.execute(
            "UPDATE items SET sensitive = 1 WHERE id = ?1",
            [hidden.as_bytes().as_slice()],
        )
        .unwrap();
        db.execute(
            "UPDATE items SET trashed_at = 9 WHERE id = ?1",
            [trashed.as_bytes().as_slice()],
        )
        .unwrap();
        let add_item = |item| CollectionItemsChange {
            add: vec![item],
            ..CollectionItemsChange::default()
        };
        assert!(matches!(
            file(&mut db, c, &add_item(hidden), BLIND),
            Err(Error::Invalid(_))
        ));
        let tx = db.transaction().unwrap();
        let result = change_items(&tx, c, &add_item(trashed), SEES, false);
        assert!(matches!(result, Err(Error::Invalid(_))));
        drop(tx);
        file(&mut db, c, &add_item(hidden), SEES).unwrap();
        file(&mut db, c, &add_item(trashed), SEES).unwrap();
        assert_eq!(order(&db, c), [hidden, trashed]);
    }

    #[test]
    fn counts_cover_the_subtree_leave_out_trashed_and_unseen_items_and_count_each_once() {
        let mut db = new_database();
        let top = collection(&mut db, "Top", None);
        let sub = collection(&mut db, "Sub", Some(top));
        smart(&mut db, "Smart", Some(top));
        let both = item(&mut db, 1);
        let plain = item(&mut db, 2);
        let trashed = item(&mut db, 3);
        let sensitive = item(&mut db, 4);
        add(&mut db, top, &[both, sensitive]);
        add(&mut db, sub, &[both, plain, trashed]);
        db.execute(
            "UPDATE items SET trashed_at = 9 WHERE id = ?1",
            [trashed.as_bytes().as_slice()],
        )
        .unwrap();
        db.execute(
            "UPDATE items SET sensitive = 1 WHERE id = ?1",
            [sensitive.as_bytes().as_slice()],
        )
        .unwrap();
        assert_eq!(
            (count(&db, top, SEES), count(&db, sub, SEES)),
            (Some(3), Some(2))
        );
        assert_eq!(
            (count(&db, top, BLIND), count(&db, sub, BLIND)),
            (Some(2), Some(2))
        );
        let range = children(&db, &ask(Some(top), 0, 10, None), SEES).unwrap();
        let counts: Vec<_> = range
            .collections
            .iter()
            .map(|child| (child.name.as_str(), child.kind, child.item_count))
            .collect();
        assert_eq!(
            counts,
            [
                ("Sub", CollectionKind::Regular, Some(2)),
                ("Smart", CollectionKind::Smart, Some(0))
            ]
        );
    }

    #[test]
    fn an_item_lists_its_collections_by_lowercase_name() {
        let mut db = new_database();
        let b = collection(&mut db, "beta", None);
        let a = collection(&mut db, "Alpha", Some(b));
        let c = collection(&mut db, "Gamma", None);
        let x = item(&mut db, 1);
        for id in [c, b, a] {
            add(&mut db, id, &[x]);
        }
        let names: Vec<_> = of_item(&db, x)
            .unwrap()
            .into_iter()
            .map(|r| r.name)
            .collect();
        assert_eq!(names, ["Alpha", "beta", "Gamma"]);
        let unfiled = item(&mut db, 2);
        assert!(of_item(&db, unfiled).unwrap().is_empty());
    }

    #[test]
    fn a_renumber_never_raises_the_position_of_a_row_that_is_not_moved() {
        let mut db = new_database();
        let c = collection(&mut db, "C", None);
        let ids: Vec<ItemId> = (1..=6).map(|seed| item(&mut db, seed)).collect();
        add(&mut db, c, &ids);
        let positions = |db: &Connection| -> Vec<(ItemId, i64)> {
            db.prepare("SELECT item_id, position FROM collection_items")
                .unwrap()
                .query_map([], |row| {
                    let bytes: Vec<u8> = row.get(0)?;
                    Ok((ItemId::from_bytes(bytes.try_into().unwrap()), row.get(1)?))
                })
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        // The first two swap places over and over until their gap is used up.
        let (a, b) = (ids[0], ids[1]);
        for round in 0..40 {
            let (moved, before) = if round % 2 == 0 { (b, a) } else { (a, b) };
            let was = positions(&db);
            let changed = move_items(&mut db, c, &[moved], Some(before)).unwrap();
            assert!(!changed.moved.is_empty());
            let now = positions(&db);
            for (item, old) in was {
                let new = now.iter().find(|(id, _)| *id == item).unwrap().1;
                assert!(
                    item == moved || new <= old,
                    "round {round}: {item} {old} -> {new}"
                );
            }
            let mut sorted = now.iter().map(|(_, p)| *p).collect::<Vec<_>>();
            sorted.sort();
            sorted.dedup();
            assert_eq!(sorted.len(), ids.len());
        }
    }

    #[test]
    fn deleting_a_subtree_deeper_than_sqlites_trigger_depth_works() {
        let mut db = new_database();
        let top = collection(&mut db, "top", None);
        let x = item(&mut db, 1);
        // A chain, each under the one made last.
        for n in 1..=1100 {
            db.execute(
                "INSERT INTO collections (parent_id, name, folded, position, smart, created_at) \
                 VALUES ((SELECT max(id) FROM collections), ?1, ?1, 1, 0, 0)",
                [format!("c{n}")],
            )
            .unwrap();
        }
        let deepest: i64 = db
            .query_row("SELECT max(id) FROM collections", [], |row| row.get(0))
            .unwrap();
        add(&mut db, CollectionId(deepest), &[x]);
        let tx = db.transaction().unwrap();
        delete(&tx, top).unwrap();
        tx.commit().unwrap();
        let left: i64 = db
            .query_row("SELECT count(*) FROM collections", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
        assert!(of_item(&db, x).unwrap().is_empty());
    }

    #[test]
    fn holds_matches_items_in_the_collection_or_any_beneath_it() {
        let mut db = new_database();
        let top = collection(&mut db, "Top", None);
        let sub = collection(&mut db, "Sub", Some(top));
        let sibling = collection(&mut db, "Sibling", None);
        let (a, b, c) = (item(&mut db, 1), item(&mut db, 2), item(&mut db, 3));
        add(&mut db, top, &[a]);
        add(&mut db, sub, &[b]);
        add(&mut db, sibling, &[c]);
        let sql = format!(
            "SELECT id FROM items WHERE {} ORDER BY id",
            holds_sql("items.id", "?1")
        );
        let holding = |collection: CollectionId| -> Vec<ItemId> {
            db.prepare(&sql)
                .unwrap()
                .query_map([collection.0], |row| {
                    let bytes: Vec<u8> = row.get(0)?;
                    Ok(ItemId::from_bytes(bytes.try_into().unwrap()))
                })
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        let mut both = vec![a, b];
        both.sort();
        assert_eq!(holding(top), both);
        assert_eq!(holding(sub), [b]);
        assert_eq!(holding(sibling), [c]);
    }

    /// A scope's collection condition reads the collection's pairs by key and looks the
    /// items up.
    #[test]
    fn a_collections_scope_reads_its_pairs_by_key() {
        let db = new_database();
        let sql = format!(
            "EXPLAIN QUERY PLAN SELECT id FROM items WHERE {}",
            holds_sql("items.id", "?1")
        );
        let plan: Vec<String> = db
            .prepare(&sql)
            .unwrap()
            .query_map([1], |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            plan.iter()
                .any(|line| line.starts_with("SEARCH collection_items")),
            "{plan:?}"
        );
        assert!(
            !plan.iter().any(|line| line.starts_with("SCAN items")),
            "{plan:?}"
        );
    }

    /// The batch counts equal each collection's own `item_count`, for a caller who sees
    /// sensitive items and one who does not, over trashed, processing and sensitive
    /// items and a nested subtree.
    #[test]
    fn counts_of_a_batch_equal_the_counts_one_by_one() {
        let mut db = new_database();
        let top = collection(&mut db, "Top", None);
        let middle = collection(&mut db, "Middle", Some(top));
        let bottom = collection(&mut db, "Bottom", Some(middle));
        let side = collection(&mut db, "Side", Some(top));
        let empty = collection(&mut db, "Empty", None);
        let items: Vec<ItemId> = (1..=7).map(|seed| item(&mut db, seed)).collect();
        add(&mut db, top, &[items[0]]);
        add(&mut db, middle, &[items[1], items[2], items[0]]);
        add(&mut db, bottom, &[items[2], items[3], items[4]]);
        add(&mut db, side, &[items[5], items[6], items[3]]);
        for (position, column) in [
            (2, "trashed_at = 9"),
            (3, "sensitive = 1"),
            (5, "processing = 1"),
        ] {
            db.execute(
                &format!("UPDATE items SET {column} WHERE id = ?1"),
                [items[position].as_bytes().as_slice()],
            )
            .unwrap();
        }
        let all = [top, middle, bottom, side, empty];
        let ids: Vec<i64> = all.iter().map(|id| id.0).collect();
        for actor in [SEES, BLIND] {
            let batch = item_counts(&db, &ids, actor).unwrap();
            for id in all {
                assert_eq!(
                    batch[&id.0],
                    item_count(&db, id, actor).unwrap(),
                    "{id:?} {actor:?}"
                );
            }
        }
        assert_eq!(item_count(&db, top, SEES).unwrap(), 5);
        assert_eq!(item_count(&db, top, BLIND).unwrap(), 4);
    }
}
