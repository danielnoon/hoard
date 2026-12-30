//! Collections: a tree of regular ones, which hold items in a manual order, and smart ones,
//! which store a query and a sort (docs/design/data-model.md, "Collections"). The queries
//! run inside `Database::read` and `Database::write`, as docs/design/server.md describes,
//! and every one that counts or changes items applies the sensitive filter
//! (docs/design/auth.md#sensitive-items).
//!
//! Collections and the items of a collection are both kept in an order of integer
//! positions with gaps ([`GAP`]); see [`place`].

use std::collections::HashSet;
use std::fmt;
use std::hash::Hash;

use hoard_api::{
    Collection, CollectionChange, CollectionId, CollectionItemsChange, CollectionKind,
    CollectionRange, CollectionRef, CollectionSummary, ErrorCode, ItemId, NewCollection,
    QueryMistake,
};
use rusqlite::types::FromSql;
use rusqlite::{Connection, OptionalExtension, ToSql, Transaction, params};

use crate::api::ApiFailure;
use crate::items::{self, Actor, State};
use crate::names::{Invalid as InvalidName, fold};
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
            Error::NameTaken => f.write_str("another collection in that place has that name"),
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

/// Puts `moved`, rows of `of` in `scope`, in the order given, before the row `before`, or
/// after every other row when it is `None`. Answers whether the order changed; when the
/// rows are in that place already, nothing is written.
///
/// The positions are taken between the row before and `before`; when there is no room
/// there, every row of the scope is renumbered with the gap, in its new order.
fn place<K>(
    tx: &Connection,
    of: &Ordered,
    scope: Option<i64>,
    moved: &[K],
    before: Option<&K>,
) -> rusqlite::Result<bool>
where
    K: ToSql + FromSql + Clone + Eq + Hash,
{
    let count = moved.len();
    if count == 0 {
        return Ok(false);
    }
    let (table, key, scope_column) = (of.table, of.key, of.scope);
    let limit = i64::try_from(count + 1).unwrap_or(i64::MAX);

    // The rows just before the place, nearest first: `count` of them in the moved order
    // means the rows are there already, and the nearest that is not moved bounds the new
    // positions below.
    let (above, nearest): (Option<i64>, Vec<(i64, K)>) = match before {
        Some(before) => {
            let above: i64 = tx.query_row(
                &format!("SELECT position FROM {table} WHERE {scope_column} IS ?1 AND {key} = ?2"),
                params![scope, before],
                |row| row.get(0),
            )?;
            let rows = tx
                .prepare(&format!(
                    "SELECT position, {key} FROM {table} WHERE {scope_column} IS ?1 \
                     AND (position, {key}) < (?2, ?3) \
                     ORDER BY position DESC, {key} DESC LIMIT ?4"
                ))?
                .query_map(params![scope, above, before, limit], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            (Some(above), rows)
        }
        None => {
            let rows = tx
                .prepare(&format!(
                    "SELECT position, {key} FROM {table} WHERE {scope_column} IS ?1 \
                     ORDER BY position DESC, {key} DESC LIMIT ?2"
                ))?
                .query_map(params![scope, limit], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            (None, rows)
        }
    };
    let already = nearest.len() >= count
        && nearest[..count]
            .iter()
            .rev()
            .map(|(_, key)| key)
            .eq(moved.iter());
    if already {
        return Ok(false);
    }
    let is_moved: HashSet<&K> = moved.iter().collect();
    let below = nearest
        .iter()
        .find(|(_, key)| !is_moved.contains(key))
        .map(|(position, _)| *position);

    let positions = match above {
        Some(above) => between(below, above, count),
        None => {
            let below = below.unwrap_or(0);
            Some((1..).map(|n| below + GAP * n).take(count).collect())
        }
    };
    let update =
        format!("UPDATE {table} SET position = ?3 WHERE {scope_column} IS ?1 AND {key} = ?2");
    if let Some(positions) = positions {
        for (key, position) in moved.iter().zip(positions) {
            tx.execute(&update, params![scope, key, position])?;
        }
        return Ok(true);
    }

    // No room: the rows before the target are renumbered downward from it, the moved rows
    // among them, so that no row after the target is touched and no row that is not moved
    // ever takes a greater position (a snapshot's bound is a position).
    let (Some(above), Some(before)) = (above, before) else {
        unreachable!("a move to the end always has room")
    };
    let others = tx
        .prepare(&format!(
            "SELECT position, {key} FROM {table} WHERE {scope_column} IS ?1 \
             AND (position, {key}) < (?2, ?3) ORDER BY position DESC, {key} DESC"
        ))?
        .query_map(params![scope, above, before], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, K>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    // Nearest the target first: the moved rows, last of them first, then the others.
    let mut below = above;
    for key in moved.iter().rev() {
        below -= GAP;
        tx.execute(&update, params![scope, key, below])?;
    }
    for (old, key) in others.iter().filter(|(_, key)| !is_moved.contains(key)) {
        below = (*old).min(below - GAP);
        if below != *old {
            tx.execute(&update, params![scope, key, below])?;
        }
    }
    Ok(true)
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

/// Which items a change to a collection's items changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemsChanged {
    /// The items put in the collection, in the order they were put.
    pub added: Vec<ItemId>,
    /// The items taken out of it.
    pub removed: Vec<ItemId>,
    /// The items whose place in its order changed: those named to move, if any did.
    pub moved: Vec<ItemId>,
    /// Every item of the three, once, with its state, for the notice.
    pub touched: Vec<(ItemId, State)>,
}

/// `ids` without the repeats, in the order of their first appearance.
fn unique(ids: &[ItemId]) -> Vec<ItemId> {
    let mut seen = HashSet::new();
    ids.iter().copied().filter(|id| seen.insert(*id)).collect()
}

fn holds(tx: &Connection, collection: CollectionId, item: ItemId) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM collection_items WHERE collection_id = ?1 AND item_id = ?2)",
        params![collection.0, item.as_bytes().as_slice()],
        |row| row.get(0),
    )
}

/// Applies `remove`, then `add`, then `move` to the items of the regular collection `id`,
/// and answers which items were added, removed or moved. Adding and removing set the
/// items' changed date and changed by; moving does not. Each item named must be one
/// `actor` sees, and a trashed one only when `may_triage`; one that is not is
/// `Invalid("no such item")`. The caller's transaction makes it all or none.
pub fn change_items(
    tx: &Transaction<'_>,
    id: CollectionId,
    change: &CollectionItemsChange,
    actor: Actor,
    may_triage: bool,
) -> Result<ItemsChanged, Error> {
    match row(tx, id)? {
        None => return Err(Error::NotFound),
        Some((true, _)) => {
            return Err(Error::Invalid(
                "a smart collection's items come from its query".into(),
            ));
        }
        Some((false, _)) => {}
    }
    let now = crate::accounts::now();
    let mut states = std::collections::HashMap::new();
    let mut see = |tx: &Connection, item: ItemId| -> Result<(), Error> {
        let state = items::state(tx, item, actor)?
            .filter(|state| state.trashed_at.is_none() || may_triage)
            .ok_or_else(|| Error::Invalid("no such item".into()))?;
        states.insert(item, state);
        Ok(())
    };
    let remove = unique(&change.remove);
    let add = unique(&change.add);
    let moving = change
        .move_items
        .as_ref()
        .map(|moving| (unique(&moving.items), moving.before));
    for item in remove.iter().chain(&add) {
        see(tx, *item)?;
    }
    if let Some((items, before)) = &moving {
        for item in items.iter().chain(before) {
            see(tx, *item)?;
        }
    }

    let mut changed = ItemsChanged::default();
    for item in remove {
        let removed = tx.execute(
            "DELETE FROM collection_items WHERE collection_id = ?1 AND item_id = ?2",
            params![id.0, item.as_bytes().as_slice()],
        )?;
        if removed > 0 {
            changed.removed.push(item);
        }
    }
    let mut next = end_position(tx, &ITEMS, Some(id.0))?;
    for item in add {
        let added = tx.execute(
            "INSERT INTO collection_items (collection_id, item_id, position, added_at, added_by) \
             VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (collection_id, item_id) DO NOTHING",
            params![id.0, item.as_bytes().as_slice(), next, now, actor.user],
        )?;
        if added > 0 {
            next += GAP;
            changed.added.push(item);
        }
    }
    for item in changed.added.iter().chain(&changed.removed) {
        tx.execute(
            "UPDATE items SET changed_at = ?2, changed_by = ?3 WHERE id = ?1",
            params![item.as_bytes().as_slice(), now, actor.user],
        )?;
    }
    if let Some((items, before)) = moving {
        for item in &items {
            if !holds(tx, id, *item)? {
                return Err(Error::Invalid(
                    "an item to move is not in the collection".into(),
                ));
            }
        }
        if let Some(before) = before
            && (!holds(tx, id, before)? || items.contains(&before))
        {
            return Err(Error::Invalid(
                "the item to go before is not in the collection, or is moved itself".into(),
            ));
        }
        let keys: Vec<[u8; 16]> = items.iter().map(|item| *item.as_bytes()).collect();
        let before = before.map(|before| *before.as_bytes());
        if place(tx, &ITEMS, Some(id.0), &keys, before.as_ref())? {
            changed.moved = items;
        }
    }

    let mut seen = HashSet::new();
    for item in changed
        .added
        .iter()
        .chain(&changed.removed)
        .chain(&changed.moved)
    {
        if seen.insert(*item) {
            changed.touched.push((*item, states[item]));
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use hoard_api::{ItemsMove, Kind, SmartQuery};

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
            }),
            ..CollectionItemsChange::default()
        };
        file(connection, id, &change, SEES)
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
        assert_eq!((changed.removed, order(&db, c)), (vec![x], vec![z, y]));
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
        assert_eq!(changed.moved, [e, a]);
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
                }),
                ..CollectionItemsChange::default()
            },
            CollectionItemsChange {
                add: vec![z],
                move_items: Some(ItemsMove {
                    items: vec![y],
                    before: Some(item_not_in(&mut db)),
                }),
                ..CollectionItemsChange::default()
            },
            CollectionItemsChange {
                add: vec![z],
                move_items: Some(ItemsMove {
                    items: vec![x, y],
                    before: Some(y),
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
