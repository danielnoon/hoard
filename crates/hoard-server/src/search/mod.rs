//! Running a query within a scope (docs/design/server.md, "Search"): parsed by
//! `hoard-query`, checked against the library ([`validate`]), compiled to a condition over
//! `items` whose values are all bound ([`compile`]), and answered as a grid's range, with
//! its total and snapshot, through the sensitive filter.

pub mod compile;
pub mod names;
pub mod validate;
pub mod values;

use std::fmt;

use hoard_api::{
    ErrorCode, GridAnswer, GridIds, GridOnly, GridRange, ItemId, QueryMistake, SearchScope,
    SearchWithin, Sort,
};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params_from_iter};

use crate::api::ApiFailure;
use crate::items::Actor;
use crate::items::grid::{checked_limit, grid_items, id_from};
use crate::items::order::{self, Ordering, Resolved};
use crate::{collections, tags};
use compile::bind;
use validate::Checked;
use values::MAX_UTC_OFFSET;

/// The longest query, in bytes.
pub const MAX_QUERY_BYTES: usize = 4096;

/// What a search asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchRequest {
    pub query: String,
    pub scope: SearchScope,
    /// The client's offset from UTC in minutes, in which dates are read.
    pub utc_offset: i32,
    /// The sort, any field sort or random; the default when `None`.
    pub sort: Option<Sort>,
    /// A smart collection's saved sort, as it was given: the default while it is one a
    /// search offers and its key names a field; `added:desc` otherwise.
    pub saved_sort: Option<String>,
    pub offset: u32,
    /// As [`GridRequest::limit`](crate::items::grid::GridRequest::limit).
    pub limit: Option<u32>,
    /// The snapshot of an earlier range of the same search.
    pub until: Option<i64>,
    /// The IDs alone, not the items.
    pub only: Option<GridOnly>,
}

/// Why a search was refused, or failed.
#[derive(Debug)]
pub enum Error {
    /// The scope names no tag or collection.
    NotFound(&'static str),
    /// The request is not valid, as the message says.
    Invalid(String),
    /// The query's mistakes, in order of position.
    Mistakes(Vec<QueryMistake>),
    Database(rusqlite::Error),
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Error::Database(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotFound(what) => write!(f, "no such {what}"),
            Error::Invalid(why) => f.write_str(why),
            Error::Mistakes(mistakes) => write!(f, "the query has {} mistakes", mistakes.len()),
            Error::Database(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<Error> for ApiFailure {
    fn from(error: Error) -> Self {
        match error {
            Error::NotFound(_) => ApiFailure::new(ErrorCode::NotFound, error.to_string()),
            Error::Invalid(_) => ApiFailure::new(ErrorCode::InvalidRequest, error.to_string()),
            Error::Mistakes(mistakes) => ApiFailure::invalid_query(mistakes),
            Error::Database(error) => error.into(),
        }
    }
}

/// Parses `query` and checks it against the library, reading dates `utc_offset` minutes
/// ahead of UTC: the checked query, `None` when it matches everything, or its mistakes.
pub fn check(
    connection: &Connection,
    query: &str,
    utc_offset: i32,
) -> Result<Option<Checked>, Error> {
    if query.len() > MAX_QUERY_BYTES {
        return Err(Error::Invalid(format!(
            "a query is at most {MAX_QUERY_BYTES} bytes"
        )));
    }
    if !(-MAX_UTC_OFFSET..=MAX_UTC_OFFSET).contains(&utc_offset) {
        return Err(Error::Invalid(format!(
            "utc_offset is from -{MAX_UTC_OFFSET} to {MAX_UTC_OFFSET} minutes"
        )));
    }
    let parsed = hoard_query::parse(query);
    validate::validate(connection, &parsed, utc_offset)?.map_err(Error::Mistakes)
}

/// The `WHERE` clause of a search: untrashed and ready, the sensitive filter, the scope and the
/// query, its values bound in `parameters`.
fn conditions(
    scope: Option<String>,
    checked: Option<&Checked>,
    actor: Actor,
    parameters: &mut Vec<Value>,
) -> String {
    let mut conditions = vec!["items.trashed_at IS NULL AND items.processing = 0".to_owned()];
    if !actor.sees_sensitive {
        conditions.push("items.sensitive = 0".into());
    }
    conditions.extend(scope);
    if let Some(checked) = checked {
        conditions.push(compile::condition(checked, parameters));
    }
    conditions.join(" AND ")
}

/// The scope's condition, binding the tag's or collection's ID. A tag or collection that
/// is not there is not found; a smart collection is not a scope.
fn scope_condition(
    connection: &Connection,
    scope: SearchScope,
    parameters: &mut Vec<Value>,
) -> Result<Option<String>, Error> {
    Ok(match scope {
        SearchScope::All => None,
        SearchScope::Inbox => Some("items.inbox = 1".into()),
        SearchScope::Tag(tag) => {
            let exists: bool = connection.query_row(
                "SELECT EXISTS (SELECT 1 FROM tags WHERE id = ?1)",
                [tag.0],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(Error::NotFound("tag"));
            }
            Some(tags::carries_sql(
                "items.id",
                &bind(parameters, Value::Integer(tag.0)),
            ))
        }
        SearchScope::Collection(collection) => {
            let smart: Option<bool> = connection
                .query_row(
                    "SELECT smart FROM collections WHERE id = ?1",
                    [collection.0],
                    |row| row.get(0),
                )
                .optional()?;
            match smart {
                None => return Err(Error::NotFound("collection")),
                Some(true) => {
                    return Err(Error::Invalid(
                        "a smart collection is not a search's scope".into(),
                    ));
                }
                Some(false) => Some(collections::holds_sql(
                    "items.id",
                    &bind(parameters, Value::Integer(collection.0)),
                )),
            }
        }
    })
}

/// The condition over `items` of the query's matches in the scope, as `actor` sees them,
/// once the scope and the query are checked, its values bound in `parameters`.
fn matches(
    connection: &Connection,
    query: &str,
    scope: SearchScope,
    utc_offset: i32,
    actor: Actor,
    parameters: &mut Vec<Value>,
) -> Result<String, Error> {
    let scope = scope_condition(connection, scope, parameters)?;
    let checked = check(connection, query, utc_offset)?;
    Ok(conditions(scope, checked.as_ref(), actor, parameters))
}

/// What follows [`matches`] to leave out what the snapshot `until` does.
fn bounded(until: i64, parameters: &mut Vec<Value>) -> String {
    format!(" AND items.added_at <= {}", bind(parameters, until.into()))
}

/// The condition over `items` that holds for exactly what [`search`] answers of the same
/// request within the snapshot `until`, whatever its range, its values bound in
/// `parameters`. The sort is checked as [`search`] checks it; it changes nothing, since
/// a search's snapshot is of the added date in every sort.
pub(crate) fn holds(
    connection: &Connection,
    within: &SearchWithin,
    sort: Option<&Sort>,
    until: i64,
    actor: Actor,
    parameters: &mut Vec<Value>,
) -> Result<String, Error> {
    if let Some(sort) = sort {
        resolve_sort(connection, sort)?.map_err(Error::Invalid)?;
    }
    let matches = matches(
        connection,
        &within.q,
        within.scope,
        within.utc_offset,
        actor,
        parameters,
    )?;
    Ok(matches + &bounded(until, parameters))
}

/// Of the items for which `among`, a condition over `items`, holds, those that [`search`]
/// answers of the same request within the snapshot `until`, in its order: by `sort`, or by
/// its default, which `saved_sort` is of a smart collection.
pub(crate) fn ids_among(
    connection: &Connection,
    within: &SearchWithin,
    sort: Option<&Sort>,
    saved_sort: Option<&str>,
    until: i64,
    actor: Actor,
    among: &str,
) -> Result<Vec<ItemId>, Error> {
    let resolved = match sort {
        Some(sort) => resolve_sort(connection, sort)?.map_err(Error::Invalid)?,
        None => default_sort(connection, saved_sort)?,
    };
    let mut parameters = Vec::new();
    let held = holds(connection, within, sort, until, actor, &mut parameters)?;
    let ordering = resolved.sql(&mut parameters);
    let sql = ordered("items.id", &ordering, &format!("{held} AND {among}"));
    Ok(connection
        .prepare(&sql)?
        .query_map(params_from_iter(&parameters), |row| id_from(row, 0))?
        .collect::<Result<_, _>>()?)
}

/// The query of `columns` of the items `conditions` holds for, in the order `ordering`.
fn ordered(columns: &str, ordering: &Ordering, conditions: &str) -> String {
    format!(
        "SELECT {columns} FROM items{} WHERE {conditions} ORDER BY {}",
        ordering.join, ordering.order_by,
    )
}

/// `sort` resolved as a search offers it: any field sort or random, a key the library
/// has. The reason when it is not.
pub fn resolve_sort(
    connection: &Connection,
    sort: &Sort,
) -> rusqlite::Result<Result<Resolved, String>> {
    if matches!(sort, Sort::Collection | Sort::Trashed { .. }) {
        return Ok(Err(format!("a search does not offer `{sort}`")));
    }
    order::resolve(connection, sort)
}

/// A search's default sort: a smart collection's saved sort while it still resolves,
/// `added:desc` otherwise.
fn default_sort(connection: &Connection, saved: Option<&str>) -> rusqlite::Result<Resolved> {
    if let Some(sort) = saved.and_then(|saved| saved.parse::<Sort>().ok())
        && let Ok(resolved) = resolve_sort(connection, &sort)?
    {
        return Ok(resolved);
    }
    Ok(order::resolve(connection, &Sort::added_newest())?.expect("`added` is a built-in key"))
}

/// A range of the query's matches in the scope, as `actor` sees them, in the sort asked
/// for or the default: the sensitive filter applies to the range, the total and the
/// snapshot, which is the newest added date among the matches at the first read.
///
/// Run it inside one read transaction, as `Database::read` does, so that the snapshot,
/// the total and the range are of one state.
pub fn search(
    connection: &Connection,
    request: &SearchRequest,
    actor: Actor,
) -> Result<GridAnswer, Error> {
    let limit = checked_limit(request.only, request.limit).map_err(Error::Invalid)?;
    let default_sort = default_sort(connection, request.saved_sort.as_deref())?;
    let resolved = match &request.sort {
        Some(sort) => resolve_sort(connection, sort)?.map_err(Error::Invalid)?,
        None => default_sort.clone(),
    };
    let mut parameters = Vec::new();
    let conditions = matches(
        connection,
        &request.query,
        request.scope,
        request.utc_offset,
        actor,
        &mut parameters,
    )?;

    // The statements' text varies with the query, so they are not cached.
    let until = match request.until {
        Some(until) => Some(until),
        None => connection.query_row(
            &format!("SELECT max(items.added_at) FROM items WHERE {conditions}"),
            params_from_iter(&parameters),
            |row| row.get::<_, Option<i64>>(0),
        )?,
    };
    let mut range = GridRange {
        total: 0,
        offset: request.offset,
        sort: resolved.sort.to_string(),
        default_sort: default_sort.sort.to_string(),
        until,
        items: vec![],
        unseen: None,
        query: None,
    };
    // No snapshot: nothing matches.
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
    let bound = bounded(until, &mut parameters);
    let total: i64 = connection.query_row(
        &format!("SELECT count(*) FROM items WHERE {conditions}{bound}"),
        params_from_iter(&parameters),
        |row| row.get(0),
    )?;
    range.total = u64::try_from(total).unwrap_or(0);
    let ordering = resolved.sql(&mut parameters);
    let limit = bind(&mut parameters, i64::from(limit).into());
    let offset = bind(&mut parameters, i64::from(request.offset).into());
    let select = |columns: &str| {
        format!(
            "{} LIMIT {limit} OFFSET {offset}",
            ordered(columns, &ordering, &format!("{conditions}{bound}")),
        )
    };
    let parameters = params_from_iter(&parameters);
    if let Some(GridOnly::Ids) = request.only {
        let ids = connection
            .prepare(&select("items.id"))?
            .query_map(parameters, |row| id_from(row, 0))?
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(GridAnswer::Ids(GridIds {
            total: range.total,
            offset: range.offset,
            until: range.until,
            ids,
        }));
    }
    let columns = format!("items.id, items.title, items.sensitive, {}", ordering.value);
    let rows = connection
        .prepare(&select(&columns))?
        .query_map(parameters, |row| {
            Ok((
                id_from(row, 0)?,
                row.get(1)?,
                row.get(2)?,
                ordering.read(row.get(3)?),
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    range.items = grid_items(connection, rows)?;
    Ok(GridAnswer::Range(range))
}

/// How many untrashed items `actor` sees match `query`, read in UTC: a smart collection's
/// count. `None` while the query has mistakes.
pub fn count(connection: &Connection, query: &str, actor: Actor) -> rusqlite::Result<Option<u64>> {
    let checked = match check(connection, query, 0) {
        Ok(checked) => checked,
        Err(Error::Database(error)) => return Err(error),
        Err(_) => return Ok(None),
    };
    let mut parameters = Vec::new();
    let conditions = conditions(None, checked.as_ref(), actor, &mut parameters);
    let count: i64 = connection.query_row(
        &format!("SELECT count(*) FROM items WHERE {conditions}"),
        params_from_iter(&parameters),
        |row| row.get(0),
    )?;
    Ok(Some(u64::try_from(count).unwrap_or(0)))
}
