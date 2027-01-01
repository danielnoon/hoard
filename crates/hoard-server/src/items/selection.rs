//! A change over many items in one write (docs/design/server.md, "Many items at once"): a
//! selection resolved to a condition over `items`, the change made where it holds, and
//! what that did, for the answer and the notices; and what a selection has in common.
//!
//! What a grid or a search holds is asked of [`super::grid`] and [`crate::search`], whose
//! ranges are made of the same conditions, so that "everything" cannot come to differ
//! from what the range showed.

use std::fmt;

use hoard_api::{
    ErrorCode, Everything, GridOrder, ItemId, Place, SELECTION_IDS, SearchScope, SearchWithin,
    Selection, SelectionSummary, Sort, Within,
};
use rusqlite::types::Value;
use rusqlite::{Connection, Transaction, params, params_from_iter};

use super::grid::{self, id_from};
use super::{Actor, State, places_of};
use crate::accounts::now;
use crate::api::ApiFailure;
use crate::events::{ItemsChange, MOST_NAMED};
use crate::search::compile::bind;
use crate::{collections, fields, search, tags};

/// Why a selection was refused, or a change over one failed.
#[derive(Debug)]
pub enum Error {
    /// As the grid it names would refuse, or the selection is not valid.
    Items(super::Error),
    /// As the search it names, or its smart collection's, would refuse.
    Search(search::Error),
    /// The smart collection has another query than the one named.
    ResultChanged,
    /// The Trash, for a caller who may not see it.
    Trash,
    /// As an edit of tags refuses.
    Tags(tags::Error),
    /// As an edit of fields refuses.
    Fields(fields::Error),
    /// As a filing refuses.
    Collections(collections::Error),
}

impl From<collections::Error> for Error {
    fn from(error: collections::Error) -> Self {
        Error::Collections(error)
    }
}

impl From<tags::Error> for Error {
    fn from(error: tags::Error) -> Self {
        Error::Tags(error)
    }
}

impl From<fields::Error> for Error {
    fn from(error: fields::Error) -> Self {
        Error::Fields(error)
    }
}

impl From<super::Error> for Error {
    fn from(error: super::Error) -> Self {
        Error::Items(error)
    }
}

impl From<search::Error> for Error {
    fn from(error: search::Error) -> Self {
        Error::Search(error)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Error::Items(error.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Items(error) => error.fmt(f),
            Error::Search(error) => error.fmt(f),
            Error::ResultChanged => f.write_str("the smart collection has another query by now"),
            Error::Trash => f.write_str("everything in the Trash needs the triage capability"),
            Error::Tags(error) => error.fmt(f),
            Error::Fields(error) => error.fmt(f),
            Error::Collections(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<Error> for ApiFailure {
    fn from(error: Error) -> Self {
        match error {
            Error::Items(error) => error.into(),
            Error::Search(error) => error.into(),
            Error::ResultChanged => ApiFailure::new(ErrorCode::ResultChanged, error.to_string()),
            Error::Trash => ApiFailure::new(ErrorCode::Forbidden, error.to_string()),
            Error::Tags(error) => error.into(),
            Error::Fields(error) => error.into(),
            Error::Collections(error) => error.into(),
        }
    }
}

fn invalid(why: impl Into<String>) -> Error {
    Error::Items(super::Error::Invalid(why.into()))
}

/// A selection as SQL: a condition over `items` that holds for exactly its items that
/// are there and that the actor sees, and the values it binds, the first parameters of
/// the statement it is put in.
#[derive(Clone, Debug)]
pub struct Resolved {
    pub condition: String,
    pub parameters: Vec<Value>,
}

/// Resolves `of` as `actor` sees it, trashed items only when `may_triage`: everything in
/// the Trash is refused otherwise. It only reads, so it serves a read as well as a write;
/// run it in the transaction of the statement that uses it.
pub fn resolve(
    connection: &Connection,
    of: &Selection,
    actor: Actor,
    may_triage: bool,
) -> Result<Resolved, Error> {
    let mut parameters = Vec::new();
    let condition = match of {
        Selection::Items(items) => {
            let mut condition = format!("items.id IN {}", list("items", items, &mut parameters)?);
            condition.push_str(seen(actor, may_triage));
            condition
        }
        Selection::All(all) => {
            let mut condition = everything(connection, all, actor, may_triage, &mut parameters)?;
            if !all.except.is_empty() {
                let except = list("except", &all.except, &mut parameters)?;
                condition.push_str(&format!(" AND items.id NOT IN {except}"));
            }
            condition
        }
    };
    Ok(Resolved {
        condition,
        parameters,
    })
}

/// What narrows a condition over `items` to those `actor` sees.
pub(crate) fn seen(actor: Actor, may_triage: bool) -> &'static str {
    match (actor.sees_sensitive, may_triage) {
        (true, true) => "",
        (false, true) => " AND items.sensitive = 0",
        (true, false) => " AND items.trashed_at IS NULL",
        (false, false) => " AND items.sensitive = 0 AND items.trashed_at IS NULL",
    }
}

/// The set of `ids`, bound as one JSON array of their hex digits.
fn list(name: &str, ids: &[ItemId], parameters: &mut Vec<Value>) -> Result<String, Error> {
    if ids.len() > SELECTION_IDS {
        return Err(invalid(format!("{name} takes at most {SELECTION_IDS} IDs")));
    }
    let hex: Vec<_> = ids.iter().map(|id| id.0.simple()).collect();
    let json = serde_json::to_string(&hex).expect("strings are written as JSON");
    let placeholder = bind(parameters, Value::Text(json));
    Ok(format!(
        "(SELECT unhex(value) FROM json_each({placeholder}))"
    ))
}

/// What the grid `all` names holds, `except` aside.
fn everything(
    connection: &Connection,
    all: &Everything,
    actor: Actor,
    may_triage: bool,
    parameters: &mut Vec<Value>,
) -> Result<String, Error> {
    let (grid, sort) = named(connection, &all.r#in, all.sort.as_deref(), may_triage)?;
    let (sort, until) = (sort.as_ref(), all.until);
    Ok(match grid {
        Grid::Place(place) => grid::holds(connection, place, sort, until, actor, parameters)?,
        Grid::Search { within, .. } => {
            search::holds(connection, &within, sort, until, actor, parameters)?
        }
    })
}

/// The items of `temp.edited` that the grid `within` holds in `sort` for `actor` within the
/// snapshot `until`, in its order. The grid is refused as [`resolve`] refuses everything in
/// it.
pub(crate) fn edited_in_order(
    connection: &Connection,
    within: &Within,
    sort: Option<&str>,
    until: i64,
    actor: Actor,
    may_triage: bool,
) -> Result<Vec<ItemId>, Error> {
    let among = "items.id IN (SELECT id FROM temp.edited)";
    let (grid, sort) = named(connection, within, sort, may_triage)?;
    let sort = sort.as_ref();
    Ok(match grid {
        Grid::Place(place) => grid::ids_among(connection, place, sort, until, actor, among)?,
        Grid::Search { within, saved_sort } => {
            let saved = saved_sort.as_deref();
            search::ids_among(connection, &within, sort, saved, until, actor, among)?
        }
    })
}

/// [`edited_in_order`] of the grid that the `order` of a filing names, whenever it was
/// read. A grid the library cannot read by now, or never could, holds none of the items: a
/// tag or a collection that is no more, a smart collection whose query is another, one of
/// another kind than named, a search that is no longer valid, a sort by a field that is no
/// more. Refused all the same: a `sort` that is no sort's text, the Trash unless
/// `may_triage`, and a database's error.
pub(crate) fn edited_in_named_order(
    connection: &Connection,
    order: &GridOrder,
    actor: Actor,
    may_triage: bool,
) -> Result<Vec<ItemId>, Error> {
    let sort = order.sort.as_deref();
    sort.map(str::parse::<Sort>).transpose().map_err(invalid)?;
    let held = edited_in_order(connection, &order.r#in, sort, i64::MAX, actor, may_triage);
    match held {
        Err(
            Error::ResultChanged
            | Error::Items(
                super::Error::NoSuchTag | super::Error::NoSuchCollection | super::Error::Invalid(_),
            )
            | Error::Search(
                search::Error::NotFound(_) | search::Error::Invalid(_) | search::Error::Mistakes(_),
            ),
        ) => Ok(Vec::new()),
        held => held,
    }
}

/// What a [`Within`] names.
enum Grid {
    Place(grid::Place),
    /// A search, or a smart collection with its saved sort.
    Search {
        within: SearchWithin,
        saved_sort: Option<String>,
    },
}

/// The grid `within` names and the sort `sort` spells, which is checked where it is used.
/// The Trash is refused unless `may_triage`.
fn named(
    connection: &Connection,
    within: &Within,
    sort: Option<&str>,
    may_triage: bool,
) -> Result<(Grid, Option<Sort>), Error> {
    let trash = Within::Place {
        place: Place::Trash,
    };
    if *within == trash && !may_triage {
        return Err(Error::Trash);
    }
    let sort = sort.map(str::parse::<Sort>).transpose().map_err(invalid)?;
    let place = match within {
        Within::Place { place } => match place {
            Place::All => grid::Place::All,
            Place::Inbox => grid::Place::Inbox,
            Place::Trash => grid::Place::Trash,
            Place::Unknown => return Err(invalid("no such place")),
        },
        Within::Tag { tag } => grid::Place::Tag(*tag),
        Within::Collection {
            collection,
            query,
            utc_offset,
        } => match (collections::smart_query(connection, *collection)?, query) {
            (Some((stored, saved_sort)), Some(query)) => {
                if stored != *query {
                    return Err(Error::ResultChanged);
                }
                let within = SearchWithin {
                    q: stored,
                    scope: SearchScope::All,
                    utc_offset: *utc_offset,
                };
                return Ok((Grid::Search { within, saved_sort }, sort));
            }
            (Some(_), None) => {
                return Err(invalid(
                    "a smart collection is named with the query its grid was read by",
                ));
            }
            (None, None) => grid::Place::Collection(*collection),
            (None, Some(_)) => {
                let place = grid::Place::Collection(*collection);
                grid::check(connection, place, sort.as_ref())?;
                return Err(invalid("a regular collection has no query"));
            }
        },
        Within::Search { search } => {
            let grid = Grid::Search {
                within: search.clone(),
                saved_sort: None,
            };
            return Ok((grid, sort));
        }
    };
    Ok((Grid::Place(place), sort))
}

/// A change of state to every item of a selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Into the Inbox, or out of it.
    Inbox(bool),
    /// Marked sensitive, or not.
    Sensitive(bool),
    /// Into the Trash, or out of it.
    Trashed(bool),
}

impl Change {
    /// The state an item was in that this change left in `after`: it changes only items
    /// that differ.
    fn undone(self, after: State) -> State {
        match self {
            Change::Inbox(inbox) => State {
                inbox: !inbox,
                ..after
            },
            Change::Sensitive(sensitive) => State {
                sensitive: !sensitive,
                ..after
            },
            Change::Trashed(trashed) => State {
                // Only whether it was there is known, which is all a place depends on.
                trashed_at: (!trashed).then_some(0),
                ..after
            },
        }
    }
}

/// Makes `change` to every item of the selection that is not already as asked, setting
/// its changed date and changed by.
pub fn change_state(
    tx: &Transaction<'_>,
    selection: Resolved,
    change: Change,
    actor: Actor,
) -> rusqlite::Result<Changed> {
    change_state_naming(tx, selection, change, actor, SELECTION_IDS)
}

/// [`change_state`], its answer naming at most `limit` items.
fn change_state_naming(
    tx: &Transaction<'_>,
    selection: Resolved,
    change: Change,
    actor: Actor,
    limit: usize,
) -> rusqlite::Result<Changed> {
    let (sql, parameters) = change_sql(selection, change, actor, now());
    let mut changed = Changed::new(limit);
    let mut statement = tx.prepare(&sql)?;
    let mut rows = statement.query(params_from_iter(&parameters))?;
    while let Some(row) = rows.next()? {
        let after = State {
            inbox: row.get(1)?,
            sensitive: row.get(2)?,
            trashed_at: row.get(3)?,
            processing: row.get(4)?,
        };
        changed.add(id_from(row, 0)?, &change.undone(after), &after);
    }
    Ok(changed)
}

/// The statement that makes `change` at the moment `at`, and its parameters.
fn change_sql(selection: Resolved, change: Change, actor: Actor, at: i64) -> (String, Vec<Value>) {
    let Resolved {
        condition,
        mut parameters,
    } = selection;
    let at = bind(&mut parameters, at.into());
    let by = bind(&mut parameters, actor.user.into());
    let (set, differs) = match change {
        Change::Inbox(inbox) => {
            let value = bind(&mut parameters, inbox.into());
            (
                format!("inbox = {value}"),
                format!("items.inbox <> {value}"),
            )
        }
        Change::Sensitive(sensitive) => {
            let value = bind(&mut parameters, sensitive.into());
            (
                format!("sensitive = {value}"),
                format!("items.sensitive <> {value}"),
            )
        }
        Change::Trashed(true) => (
            format!("trashed_at = {at}"),
            "items.trashed_at IS NULL".into(),
        ),
        Change::Trashed(false) => (
            "trashed_at = NULL".into(),
            "items.trashed_at IS NOT NULL".into(),
        ),
    };
    let sql = format!(
        "UPDATE items SET {set}, changed_at = {at}, changed_by = {by} \
         WHERE {condition} AND {differs} \
         RETURNING id, inbox, sensitive, trashed_at, processing"
    );
    (sql, parameters)
}

/// The items an edit over a selection changes, read once, before it writes anything: what
/// it writes (a tag, a value, the changed date) may be what its selection's condition
/// reads. They are the rows of `temp.edited`, by which the edit then writes, until
/// [`Edited::changed`] ends it; a write that fails takes the table back with it.
pub(crate) struct Edited<'t> {
    tx: &'t Transaction<'t>,
    actor: Actor,
    /// The moment of the edit.
    pub at: i64,
    /// How many items it changes.
    pub count: usize,
    /// The most items its answer names.
    pub limit: usize,
}

/// SQL of the value of [`Edited::named`] for the row of `items`. A join would have SQLite
/// go through every item.
pub(crate) const OWN_VALUE: &str =
    "(SELECT edited.value FROM temp.edited WHERE edited.id = items.id)";

impl<'t> Edited<'t> {
    fn begin(tx: &'t Transaction<'t>, actor: Actor, limit: usize) -> rusqlite::Result<Self> {
        tx.execute_batch(
            "CREATE TEMP TABLE edited (id BLOB PRIMARY KEY, value ANY, \
             moved INTEGER NOT NULL DEFAULT 0) STRICT, WITHOUT ROWID",
        )?;
        Ok(Edited {
            tx,
            actor,
            at: now(),
            count: 0,
            limit,
        })
    }

    /// Those of `selection` for which the condition `differs` writes, binding its values,
    /// holds. An answer names at most `limit` of them.
    pub fn of(
        tx: &'t Transaction<'t>,
        selection: Resolved,
        actor: Actor,
        limit: usize,
        differs: impl FnOnce(&mut Vec<Value>) -> String,
    ) -> rusqlite::Result<Self> {
        let mut edited = Edited::begin(tx, actor, limit)?;
        let Resolved {
            condition,
            mut parameters,
        } = selection;
        let differs = differs(&mut parameters);
        edited.count = tx.execute(
            &format!(
                "INSERT INTO temp.edited (id) \
                 SELECT items.id FROM items WHERE {condition} AND {differs}"
            ),
            params_from_iter(&parameters),
        )?;
        Ok(edited)
    }

    /// Those of the items named with a value each, in `edited.value`, that `actor` sees
    /// and where `held`, over `items`, is another. No item is named twice.
    pub fn named(
        tx: &'t Transaction<'t>,
        named: &[(Value, &[ItemId])],
        actor: Actor,
        may_triage: bool,
        held: &str,
    ) -> rusqlite::Result<Self> {
        let mut edited = Edited::begin(tx, actor, SELECTION_IDS)?;
        let mut insert = tx.prepare("INSERT INTO temp.edited (id, value) VALUES (?1, ?2)")?;
        for (value, items) in named {
            for item in *items {
                edited.count += insert.execute(params![item.as_bytes().as_slice(), value])?;
            }
        }
        drop(insert);
        let seen = seen(actor, may_triage);
        edited.count -= tx.execute(
            &format!(
                "DELETE FROM temp.edited WHERE NOT EXISTS (SELECT 1 FROM items \
                 WHERE items.id = edited.id AND {held} IS NOT edited.value{seen})"
            ),
            [],
        )?;
        Ok(edited)
    }

    /// The items a change has written already, each once and with whether it was only moved
    /// in an order, which is no edit of the item: its changed date and changed by stay.
    pub fn written(
        tx: &'t Transaction<'t>,
        items: impl IntoIterator<Item = (ItemId, bool)>,
        actor: Actor,
    ) -> rusqlite::Result<Self> {
        let mut edited = Edited::begin(tx, actor, SELECTION_IDS)?;
        let mut insert = tx.prepare("INSERT INTO temp.edited (id, moved) VALUES (?1, ?2)")?;
        for (item, moved) in items {
            edited.count += insert.execute(params![item.as_bytes().as_slice(), moved])?;
        }
        Ok(edited)
    }

    /// Ends the edit: sets the changed date and changed by of the items but those only
    /// moved, and with them `set`, assignments that each end in a comma, given what binds
    /// their values.
    pub fn changed(self, set: impl FnOnce(&mut Vec<Value>) -> String) -> rusqlite::Result<Changed> {
        let (sql, parameters) = self.changed_sql(set);
        let mut changed = Changed::new(self.limit);
        let moved = "SELECT id, inbox, sensitive, trashed_at, processing FROM items \
                     WHERE id IN (SELECT id FROM temp.edited WHERE moved)";
        for (sql, parameters) in [(sql.as_str(), parameters), (moved, vec![])] {
            let mut statement = self.tx.prepare(sql)?;
            let mut rows = statement.query(params_from_iter(&parameters))?;
            while let Some(row) = rows.next()? {
                let state = State {
                    inbox: row.get(1)?,
                    sensitive: row.get(2)?,
                    trashed_at: row.get(3)?,
                    processing: row.get(4)?,
                };
                changed.add(id_from(row, 0)?, &state, &state);
            }
        }
        self.tx.execute_batch("DROP TABLE temp.edited")?;
        Ok(changed)
    }

    fn changed_sql(&self, set: impl FnOnce(&mut Vec<Value>) -> String) -> (String, Vec<Value>) {
        let mut parameters = vec![self.at.into(), self.actor.user.into()];
        let set = set(&mut parameters);
        let sql = format!(
            "UPDATE items SET {set}changed_at = ?1, changed_by = ?2 \
             WHERE id IN (SELECT id FROM temp.edited WHERE NOT moved) \
             RETURNING id, inbox, sensitive, trashed_at, processing"
        );
        (sql, parameters)
    }
}

/// What the items of `selection` have in common. It reads by the selection's condition
/// more than once, so run it in one transaction, as `Database::read` does.
pub fn summarise(
    connection: &Connection,
    selection: &Resolved,
) -> rusqlite::Result<SelectionSummary> {
    let Resolved {
        condition,
        parameters,
    } = selection;
    let (count, first, built_in) = connection.query_row(
        &format!(
            "SELECT count(*), min(items.id), {} FROM items WHERE {condition}",
            fields::built_in_spreads()
        ),
        params_from_iter(parameters),
        |row| {
            let count: i64 = row.get(0)?;
            let first = (count > 0).then(|| id_from(row, 1)).transpose()?;
            Ok((count, first, fields::built_in_summary(row, 2, count)?))
        },
    )?;
    let selected = format!(
        "WITH selected (id) AS MATERIALIZED (SELECT items.id FROM items WHERE {condition})"
    );
    let mut fields = built_in;
    fields.extend(fields::custom_summary(
        connection, &selected, parameters, count,
    )?);
    let tags = match first {
        Some(first) => tags::on_all(connection, &selected, parameters, count, first)?,
        None => vec![],
    };
    Ok(SelectionSummary {
        count: count.unsigned_abs(),
        tags,
        fields,
    })
}

/// What a change over a selection did, gathered item by item.
#[derive(Clone, Debug)]
pub struct Changed {
    /// How many items it changed.
    pub count: u64,
    /// Those items, `None` once they are more than an answer names.
    pub ids: Option<Vec<ItemId>>,
    /// The most items `ids` names.
    limit: usize,
    /// What to tell every stream of.
    told: Touched,
    /// What to tell only the streams that see sensitive items of.
    hidden: Touched,
}

/// The items one notice is about.
#[derive(Clone, Debug, Default)]
struct Touched {
    /// The items, one more than a notice names at most.
    items: Vec<ItemId>,
    places: Vec<Place>,
}

impl Changed {
    pub(crate) fn new(limit: usize) -> Changed {
        Changed {
            count: 0,
            ids: Some(Vec::new()),
            limit,
            told: Touched::default(),
            hidden: Touched::default(),
        }
    }

    /// Adds an item that was changed from `before` to `after`.
    pub(crate) fn add(&mut self, id: ItemId, before: &State, after: &State) {
        self.count += 1;
        match &mut self.ids {
            Some(ids) if ids.len() < self.limit => ids.push(id),
            ids => *ids = None,
        }
        // A processing item is announced once it is ready.
        if after.processing {
            return;
        }
        let touched = if before.sensitive && after.sensitive {
            &mut self.hidden
        } else {
            &mut self.told
        };
        if touched.items.len() <= MOST_NAMED {
            touched.items.push(id);
        }
        for place in places_of(before, after) {
            if !touched.places.contains(&place) {
                touched.places.push(place);
            }
        }
    }

    /// The notices of the change `device` made: one of the items sensitive before and
    /// after, for the streams that see them, and one of the others; none of no items.
    pub fn notices(&self, device: i64) -> Vec<ItemsChange> {
        [(&self.told, false), (&self.hidden, true)]
            .into_iter()
            .filter(|(touched, _)| !touched.items.is_empty())
            .map(|(touched, hidden)| {
                let many = touched.items.len() > MOST_NAMED;
                ItemsChange {
                    items: if many { vec![] } else { touched.items.clone() },
                    many,
                    places: [Place::All, Place::Inbox, Place::Trash]
                        .into_iter()
                        .filter(|place| touched.places.contains(place))
                        .collect(),
                    device: Some(device),
                    hidden,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::new_database;
    use crate::items::grid::GridRequest;
    use crate::search::SearchRequest;
    use hoard_api::{CollectionId, GridAnswer, GridOnly, TagId};
    use std::collections::BTreeSet;

    const SEES: Actor = Actor {
        user: 1,
        sees_sensitive: true,
    };
    const BLIND: Actor = Actor {
        user: 1,
        sees_sensitive: false,
    };

    const TAG: TagId = TagId(1);
    const BOX: CollectionId = CollectionId(1);
    const SMART: CollectionId = CollectionId(2);

    /// 40 items added a millisecond apart: a third in the Inbox, a fifth sensitive, a
    /// quarter trashed, two processing, half of them carrying the tag and in the regular
    /// collection, there in the opposite order; and a smart collection of the tag.
    fn filled() -> Connection {
        let db = new_database();
        db.execute_batch(
            "INSERT INTO tags (id, created_at) VALUES (1, 0);
             INSERT INTO tag_names (folded, name, tag_id, alias) VALUES ('cat', 'cat', 1, 0);
             INSERT INTO collections (id, name, folded, position, smart, created_at)
                 VALUES (1, 'box', 'box', 0, 0, 0);
             INSERT INTO collections (id, name, folded, position, smart, query, created_at)
                 VALUES (2, 'cats', 'cats', 1, 1, 'cat', 0);
             WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < 40)
             INSERT INTO items (id, title, inbox, sensitive, trashed_at, processing, added_at,
                                changed_at)
                 SELECT unhex(printf('%032x', n)), 'item ' || n, n % 3 = 0, n % 5 = 0,
                        CASE WHEN n % 4 = 0 THEN 1000 - n END, n IN (7, 8), n, n
                 FROM seq;
             INSERT INTO item_tags (item_id, tag_id, added_at)
                 SELECT id, 1, 0 FROM items WHERE added_at % 2 = 1;
             INSERT INTO collection_items (collection_id, item_id, position, added_at)
                 SELECT 1, id, 100 - added_at, 0 FROM items WHERE added_at % 2 = 1;",
        )
        .unwrap();
        db
    }

    /// The items of the selection, read by its condition alone.
    fn held(db: &Connection, of: &Selection, actor: Actor) -> Result<BTreeSet<ItemId>, Error> {
        let resolved = resolve(db, of, actor, true)?;
        let mut statement = db
            .prepare(&format!(
                "SELECT items.id FROM items WHERE {}",
                resolved.condition
            ))
            .unwrap();
        let ids = statement
            .query_map(params_from_iter(&resolved.parameters), |row| {
                id_from(row, 0)
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        Ok(ids)
    }

    fn all(within: Within, sort: Option<&str>, until: i64) -> Selection {
        Selection::All(Everything {
            r#in: within,
            sort: sort.map(str::to_owned),
            until,
            except: vec![],
        })
    }

    /// The IDs the range of the same grid answers.
    fn ranged(
        db: &Connection,
        within: &Within,
        sort: Option<&str>,
        until: Option<i64>,
        actor: Actor,
    ) -> (BTreeSet<ItemId>, Option<i64>) {
        let sort = sort.map(|sort| sort.parse().unwrap());
        let grid = |place| {
            let request = GridRequest {
                place,
                sort: sort.clone(),
                offset: 0,
                limit: None,
                until,
                only: Some(GridOnly::Ids),
            };
            grid::grid(db, &request, actor).unwrap()
        };
        let search = |query: &str, scope, utc_offset| {
            let request = SearchRequest {
                query: query.into(),
                scope,
                utc_offset,
                sort: sort.clone(),
                saved_sort: None,
                offset: 0,
                limit: None,
                until,
                only: Some(GridOnly::Ids),
            };
            search::search(db, &request, actor).unwrap()
        };
        let answer = match within {
            Within::Place { place } => grid(match place {
                Place::All => grid::Place::All,
                Place::Inbox => grid::Place::Inbox,
                _ => grid::Place::Trash,
            }),
            Within::Tag { tag } => grid(grid::Place::Tag(*tag)),
            Within::Collection {
                query: Some(query),
                utc_offset,
                ..
            } => search(query, SearchScope::All, *utc_offset),
            Within::Collection { collection, .. } => grid(grid::Place::Collection(*collection)),
            Within::Search { search: within } => search(&within.q, within.scope, within.utc_offset),
        };
        match answer {
            GridAnswer::Ids(ids) => (ids.ids.into_iter().collect(), ids.until),
            GridAnswer::Range(range) => panic!("items answered: {range:?}"),
        }
    }

    fn smart(query: Option<&str>) -> Within {
        Within::Collection {
            collection: SMART,
            query: query.map(str::to_owned),
            utc_offset: 0,
        }
    }

    fn regular() -> Within {
        Within::Collection {
            collection: BOX,
            query: None,
            utc_offset: 0,
        }
    }

    fn searched(q: &str, scope: SearchScope) -> Within {
        Within::Search {
            search: SearchWithin {
                q: q.into(),
                scope,
                utc_offset: 0,
            },
        }
    }

    #[test]
    fn everything_in_a_grid_is_what_its_range_answers_within_the_snapshot() {
        let db = filled();
        for (within, sorts) in [
            (
                Within::Place { place: Place::All },
                &[None, Some("title:asc"), Some("random:3")][..],
            ),
            (
                Within::Place {
                    place: Place::Inbox,
                },
                &[None, Some("added:asc")],
            ),
            (
                Within::Place {
                    place: Place::Trash,
                },
                &[None, Some("title:asc"), Some("trashed:asc")],
            ),
            (Within::Tag { tag: TAG }, &[None, Some("title:desc")]),
            (
                regular(),
                &[
                    None,
                    Some("collection"),
                    Some("added:desc"),
                    Some("title:asc"),
                ],
            ),
            (smart(Some("cat")), &[None, Some("title:asc")]),
            (searched("", SearchScope::All), &[None, Some("title:asc")]),
            (searched("title:item", SearchScope::Inbox), &[None]),
            (searched("title:1", SearchScope::Tag(TAG)), &[None]),
            (searched("-title:1", SearchScope::Collection(BOX)), &[None]),
        ] {
            for sort in sorts {
                for actor in [SEES, BLIND] {
                    let what = format!("{within:?} by {sort:?} as {actor:?}");
                    let (whole, until) = ranged(&db, &within, *sort, None, actor);
                    let newest = until.expect("the grid holds something");
                    assert!(whole.len() > 1, "{what}");
                    let selected = all(within.clone(), *sort, newest);
                    assert_eq!(held(&db, &selected, actor).unwrap(), whole, "{what}");
                    // A snapshot that leaves some out.
                    let (part, _) = ranged(&db, &within, *sort, Some(newest - 8), actor);
                    assert!(!part.is_empty() && part.len() < whole.len(), "{what}");
                    let selected = all(within.clone(), *sort, newest - 8);
                    assert_eq!(held(&db, &selected, actor).unwrap(), part, "{what}");
                }
            }
        }
    }

    #[test]
    fn a_selection_a_grid_would_refuse_is_refused() {
        let db = filled();
        let refused = |within, sort| held(&db, &all(within, sort, 50), SEES).unwrap_err();
        for (within, sort) in [
            (
                Within::Place {
                    place: Place::Unknown,
                },
                None,
            ),
            (Within::Place { place: Place::All }, Some("nonsense")),
            (Within::Place { place: Place::All }, Some("collection")),
            (Within::Place { place: Place::All }, Some("nokey:asc")),
            (Within::Tag { tag: TAG }, Some("trashed:asc")),
            (smart(None), None),
            (
                Within::Collection {
                    collection: BOX,
                    query: Some("cat".into()),
                    utc_offset: 0,
                },
                None,
            ),
        ] {
            let error = refused(within.clone(), sort);
            assert!(
                matches!(error, Error::Items(super::super::Error::Invalid(_))),
                "{within:?} by {sort:?}: {error:?}"
            );
        }
        for (within, sort) in [
            (smart(Some("cat")), Some("collection")),
            (searched("", SearchScope::All), Some("trashed:asc")),
            (searched("", SearchScope::Collection(SMART)), None),
        ] {
            let error = refused(within.clone(), sort);
            assert!(
                matches!(error, Error::Search(search::Error::Invalid(_))),
                "{within:?} by {sort:?}: {error:?}"
            );
        }
        assert!(matches!(
            refused(smart(Some("dog")), None),
            Error::ResultChanged
        ));
        assert!(matches!(
            refused(Within::Tag { tag: TagId(9) }, None),
            Error::Items(super::super::Error::NoSuchTag)
        ));
        for query in [None, Some("cat".to_owned())] {
            let gone = Within::Collection {
                collection: CollectionId(9),
                query,
                utc_offset: 0,
            };
            assert!(matches!(
                refused(gone, None),
                Error::Items(super::super::Error::NoSuchCollection)
            ));
        }
        assert!(matches!(
            refused(searched("rating:x", SearchScope::All), None),
            Error::Search(search::Error::Mistakes(_))
        ));
    }

    /// A change that names more items than an answer may counts them all and names none.
    #[test]
    fn a_change_of_more_than_the_limit_counts_and_names_none() {
        let everything = all(Within::Place { place: Place::All }, None, 50);
        let mut db = filled();
        let whole = held(&db, &everything, SEES).unwrap();
        for (limit, named) in [(whole.len(), true), (whole.len() - 1, false)] {
            let tx = db.transaction().unwrap();
            let resolved = resolve(&tx, &everything, SEES, true).unwrap();
            let changed =
                change_state_naming(&tx, resolved, Change::Trashed(true), SEES, limit).unwrap();
            assert_eq!(changed.count, whole.len() as u64);
            assert_eq!(
                changed.ids.map(|ids| ids.into_iter().collect()),
                named.then(|| whole.clone())
            );
            tx.rollback().unwrap();
        }
    }

    /// No role edits without `triage`, so what one who may not triage reaches is checked
    /// here and not through the API.
    #[test]
    fn the_trash_is_only_for_who_may_triage() {
        let db = filled();
        let trash = all(
            Within::Place {
                place: Place::Trash,
            },
            None,
            1_000,
        );
        assert!(matches!(
            resolve(&db, &trash, SEES, false),
            Err(Error::Trash)
        ));
        // Items 1 to 5: the fourth is trashed, the fifth sensitive.
        let id = |n: u128| ItemId::from_bytes(n.to_be_bytes());
        let of = Selection::Items((1..=5).map(id).collect());
        for (actor, may_triage, expected) in [
            (SEES, true, vec![1, 2, 3, 4, 5]),
            (SEES, false, vec![1, 2, 3, 5]),
            (BLIND, true, vec![1, 2, 3, 4]),
            (BLIND, false, vec![1, 2, 3]),
        ] {
            let resolved = resolve(&db, &of, actor, may_triage).unwrap();
            let summary = summarise(&db, &resolved).unwrap();
            assert_eq!(summary.count, expected.len() as u64);
            let restore = hoard_api::FieldRestore {
                key: "rating".into(),
                was: vec![hoard_api::FieldWas {
                    value: Some(hoard_api::FieldValue::Integer(2)),
                    items: (1..=5).map(id).collect(),
                }],
            };
            let tx = db.unchecked_transaction().unwrap();
            let changed = fields::restore_over(&tx, &restore, actor, may_triage).unwrap();
            assert_eq!(
                changed.ids.unwrap().into_iter().collect::<BTreeSet<_>>(),
                expected.into_iter().map(id).collect()
            );
        }
    }

    /// An edit writes by the items it read, each looked up by its key.
    #[test]
    fn an_edit_writes_by_the_items_it_read() {
        let db = filled();
        let tx = db.unchecked_transaction().unwrap();
        let of = Selection::Items(vec![ItemId::from_bytes([1; 16])]);
        let resolved = resolve(&tx, &of, SEES, true).unwrap();
        let edited = Edited::of(&tx, resolved, SEES, 1, |_| "1".into()).unwrap();
        let (sql, parameters) = edited.changed_sql(|_| format!("rating = {OWN_VALUE}, "));
        let plan: Vec<String> = tx
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .query_map(params_from_iter(&parameters), |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            plan.iter()
                .any(|line| line.starts_with("SEARCH items USING")),
            "{plan:?}"
        );
        // The next edit of the connection has a table of its own.
        edited.changed(|_| String::new()).unwrap();
        let resolved = resolve(&tx, &of, SEES, true).unwrap();
        Edited::of(&tx, resolved, SEES, 1, |_| "1".into()).unwrap();
    }

    /// A change of named items looks each up by its key, however many the library holds.
    #[test]
    fn a_change_of_named_items_looks_them_up_by_key() {
        let db = filled();
        let of = Selection::Items(vec![ItemId::from_bytes([1; 16])]);
        for actor in [SEES, BLIND] {
            for change in [
                Change::Inbox(true),
                Change::Inbox(false),
                Change::Sensitive(true),
                Change::Sensitive(false),
                Change::Trashed(true),
                Change::Trashed(false),
            ] {
                let resolved = resolve(&db, &of, actor, true).unwrap();
                let (sql, parameters) = change_sql(resolved, change, actor, 1);
                let plan: Vec<String> = db
                    .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                    .unwrap()
                    .query_map(params_from_iter(&parameters), |row| row.get(3))
                    .unwrap()
                    .collect::<Result<_, _>>()
                    .unwrap();
                assert!(
                    plan.iter().any(|line| line
                        .starts_with("SEARCH items USING INDEX sqlite_autoindex_items_1 (id=?)")),
                    "{sql}\n{plan:?}"
                );
                assert!(
                    !plan.iter().any(|line| line.starts_with("SCAN items")),
                    "{sql}\n{plan:?}"
                );
            }
        }
    }
}
