//! Running a query within a scope (docs/design/server.md, "Search"): parsed by
//! `hoard-query`, checked against the library ([`validate`]), compiled to a condition over
//! `items` whose values are all bound ([`compile`]), and answered as a grid's range, with
//! its total and snapshot, through the sensitive filter.

pub mod compile;
pub mod validate;
pub mod values;

use std::fmt;

use hoard_api::{ErrorCode, GridRange, Order, QueryMistake, SearchScope};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params_from_iter};

use crate::api::ApiFailure;
use crate::items::Actor;
use crate::items::grid::{MAX_LIMIT, grid_items, id_from};
use crate::{collections, tags};
use compile::bind;
use validate::Checked;
use values::MAX_UTC_OFFSET;

/// The longest query, in bytes.
pub const MAX_QUERY_BYTES: usize = 4096;

/// The orders a search offers, its default first.
pub const ORDERS: [Order; 2] = [Order::AddedNewest, Order::AddedOldest];

/// What a search asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchRequest {
    pub query: String,
    pub scope: SearchScope,
    /// The client's offset from UTC in minutes, in which dates are read.
    pub utc_offset: i32,
    pub order: Order,
    pub offset: u32,
    /// 1 to [`MAX_LIMIT`].
    pub limit: u32,
    /// The snapshot of an earlier range of the same search.
    pub until: Option<i64>,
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

/// The `WHERE` clause of a search: untrashed, the sensitive filter, the scope and the
/// query, its values bound in `parameters`.
fn conditions(
    scope: Option<String>,
    checked: Option<&Checked>,
    actor: Actor,
    parameters: &mut Vec<Value>,
) -> String {
    let mut conditions = vec!["items.trashed_at IS NULL".to_owned()];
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

/// A range of the query's matches in the scope, as `actor` sees them: the sensitive filter
/// applies to the range, the total and the snapshot, which is the newest added date among
/// the matches at the first read.
///
/// Run it inside one read transaction, as `Database::read` does, so that the snapshot,
/// the total and the range are of one state.
pub fn search(
    connection: &Connection,
    request: &SearchRequest,
    actor: Actor,
) -> Result<GridRange, Error> {
    if !ORDERS.contains(&request.order) {
        return Err(Error::Invalid(
            "a search is in added_newest or added_oldest".into(),
        ));
    }
    if request.limit == 0 || request.limit > MAX_LIMIT {
        return Err(Error::Invalid(format!("limit is from 1 to {MAX_LIMIT}")));
    }
    let mut parameters = Vec::new();
    let scope = scope_condition(connection, request.scope, &mut parameters)?;
    let checked = check(connection, &request.query, request.utc_offset)?;
    let conditions = conditions(scope, checked.as_ref(), actor, &mut parameters);

    // The statements' text varies with the query, so they are not cached.
    let until = match request.until {
        Some(until) => Some(until),
        None => connection.query_row(
            &format!("SELECT max(items.added_at) FROM items WHERE {conditions}"),
            params_from_iter(&parameters),
            |row| row.get::<_, Option<i64>>(0),
        )?,
    };
    let bound = match until {
        Some(until) => format!(
            " AND items.added_at <= {}",
            bind(&mut parameters, until.into())
        ),
        None => String::new(),
    };
    let total: i64 = connection.query_row(
        &format!("SELECT count(*) FROM items WHERE {conditions}{bound}"),
        params_from_iter(&parameters),
        |row| row.get(0),
    )?;
    let direction = if request.order == Order::AddedNewest {
        "DESC"
    } else {
        "ASC"
    };
    let limit = bind(&mut parameters, i64::from(request.limit).into());
    let offset = bind(&mut parameters, i64::from(request.offset).into());
    let rows = connection
        .prepare(&format!(
            "SELECT items.id, items.title, items.added_at FROM items \
             WHERE {conditions}{bound} \
             ORDER BY items.added_at {direction}, items.id {direction} \
             LIMIT {limit} OFFSET {offset}"
        ))?
        .query_map(params_from_iter(&parameters), |row| {
            Ok((id_from(row, 0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    Ok(GridRange {
        total: u64::try_from(total).unwrap_or(0),
        offset: request.offset,
        order: request.order,
        orders: ORDERS.to_vec(),
        until,
        items: grid_items(connection, rows)?,
    })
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
