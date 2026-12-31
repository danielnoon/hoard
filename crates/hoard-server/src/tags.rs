//! Tags: a forest with aliases, and which items carry them (docs/design/data-model.md,
//! "Tags"). The queries run inside `Database::read` and `Database::write`, as
//! docs/design/server.md describes, and every one that counts or changes items applies
//! the sensitive filter (docs/design/auth.md#sensitive-items).
//!
//! A tag implies its ancestors, which is computed when items are matched
//! ([`carries_sql`]) and never copied onto items, so a move takes effect at once.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;

use hoard_api::{
    ErrorCode, ItemId, ItemTagsChange, MatchedRun, SELECTION_IDS, Tag, TagChange, TagChoice, TagId,
    TagPlace, TagRange, TagRef, TagSuggestion, TagSummary, TagsDelete, TagsInUse, TagsMerge,
    TagsMove, TakenBy,
};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Transaction, params, params_from_iter};

use crate::api::ApiFailure;
use crate::items::selection::{Changed, Edited, Resolved};
use crate::items::{self, Actor};
use crate::names::{Invalid as InvalidName, MAX_NAME_CHARS, base, fold, is_mark, valid_name};
use crate::search::compile::bind;
use crate::search::names;

/// The greatest `limit` of a range of tags.
pub const MAX_LIMIT: u32 = 500;

/// The greatest `limit` of a list of suggestions.
pub const MAX_SUGGESTIONS: u32 = 50;

/// Why a change to tags was refused, or failed.
#[derive(Debug)]
pub enum Error {
    /// No such tag, or no such parent as the operation names.
    NotFound,
    /// No such item, or one the caller does not see.
    NoSuchItem,
    /// The change is not valid, as the message says.
    Invalid(String),
    /// Another tag has the name or alias, ignoring case.
    NameTaken(Box<Taken>),
    /// The tags to delete only if unused are in use.
    InUse(TagsInUse),
    /// The change needs a capability the caller lacks.
    Forbidden(&'static str),
    Database(rusqlite::Error),
}

/// Who has a refused name, and the text that was refused.
#[derive(Debug)]
pub struct Taken {
    pub taken_by: TakenBy,
    /// As the request gave it.
    pub refused: String,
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
            Error::NotFound => f.write_str("no such tag"),
            Error::NoSuchItem => f.write_str("no such item"),
            Error::Invalid(why) => f.write_str(why),
            Error::NameTaken(_) => f.write_str("another tag has that name or alias"),
            Error::InUse(_) => f.write_str("the tags are in use"),
            Error::Forbidden(why) => f.write_str(why),
            Error::Database(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<Error> for ApiFailure {
    fn from(error: Error) -> Self {
        let message = error.to_string();
        match error {
            Error::NotFound | Error::NoSuchItem => ApiFailure::new(ErrorCode::NotFound, message),
            Error::Invalid(_) => ApiFailure::new(ErrorCode::InvalidRequest, message),
            Error::NameTaken(taken) => ApiFailure::new(ErrorCode::NameTaken, message)
                .with_taken(taken.taken_by, taken.refused),
            Error::InUse(in_use) => {
                ApiFailure::new(ErrorCode::TagsInUse, message).with_in_use(in_use)
            }
            Error::Forbidden(_) => ApiFailure::new(ErrorCode::Forbidden, message),
            Error::Database(error) => error.into(),
        }
    }
}

/// The tag whose name or alias is `name`, ignoring case.
pub fn resolve(connection: &Connection, name: &str) -> rusqlite::Result<Option<TagId>> {
    connection
        .prepare_cached("SELECT tag_id FROM tag_names WHERE folded = ?1")?
        .query_row([fold(name)], |row| row.get(0).map(TagId))
        .optional()
}

/// Puts on `item` the tags there are that `keywords`, a file's, name by name or alias,
/// and answers how many it added. A keyword written as a path, `Animals|Birds|Heron`,
/// that names none counts by its last name. A keyword that is no name or no tag is
/// ignored, and no tag is made. The pairs are recorded as added by who added the item,
/// whose row stays as it was: reading a file is not an edit.
pub(crate) fn add_named(
    tx: &Transaction<'_>,
    item: ItemId,
    keywords: &[String],
) -> rusqlite::Result<usize> {
    let now = crate::accounts::now();
    let mut added = 0;
    for keyword in keywords {
        let named = |text: &str| match valid_name(text) {
            Ok(name) => resolve(tx, &name),
            Err(_) => Ok(None),
        };
        let mut found = named(keyword)?;
        if found.is_none()
            && let Some((_, last)) = keyword.rsplit_once('|')
        {
            found = named(last)?;
        }
        if let Some(tag) = found {
            added += tx
                .prepare_cached(
                    "INSERT INTO item_tags (tag_id, item_id, added_at, added_by) \
                     SELECT ?1, id, ?3, added_by FROM items WHERE id = ?2 \
                     ON CONFLICT (tag_id, item_id) DO NOTHING",
                )?
                .execute(params![tag.0, item.as_bytes().as_slice(), now])?;
        }
    }
    Ok(added)
}

/// The tag and every tag beneath it, by ID: what a search's tag term matches, resolved
/// before the statement so that each term costs no recursive query of its own.
pub fn subtree(connection: &Connection, id: TagId) -> rusqlite::Result<Vec<i64>> {
    connection
        .prepare_cached(
            "WITH RECURSIVE sub(id) AS ( \
                 SELECT ?1 UNION SELECT tags.id FROM tags JOIN sub ON tags.parent_id = sub.id) \
             SELECT id FROM sub",
        )?
        .query_map([id.0], |row| row.get(0))?
        .collect()
}

/// SQL that is true when the item in `item_column` carries the tag bound to
/// `tag_parameter` or any tag beneath it: ancestors are implied here, never copied.
pub fn carries_sql(item_column: &str, tag_parameter: &str) -> String {
    format!(
        "{item_column} IN (SELECT item_tags.item_id FROM item_tags \
         WHERE item_tags.tag_id IN (WITH RECURSIVE sub(id) AS ( \
             SELECT {tag_parameter} UNION SELECT tags.id FROM tags \
             JOIN sub ON tags.parent_id = sub.id) SELECT id FROM sub))"
    )
}

/// Whether a tag has the ID.
pub fn exists(connection: &Connection, id: TagId) -> rusqlite::Result<bool> {
    connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM tags WHERE id = ?1)",
        [id.0],
        |row| row.get(0),
    )
}

/// The refusal of the text `refused`, which `holder` has as its `name`, an alias when
/// `alias`.
fn taken(
    tx: &Connection,
    holder: i64,
    name: String,
    alias: bool,
    refused: &str,
) -> Result<Error, Error> {
    let holder = TagId(holder);
    Ok(Error::NameTaken(Box::new(Taken {
        taken_by: TakenBy {
            id: holder,
            name: name_of(tx, holder)?,
            alias: alias.then_some(name),
            path: path_of(tx, holder)?,
        },
        refused: refused.to_owned(),
    })))
}

/// The tag that has `folded` as a name or alias, that name, and whether it is an alias.
fn holder_of(tx: &Connection, folded: &str) -> rusqlite::Result<Option<(i64, String, bool)>> {
    tx.query_row(
        "SELECT tag_id, name, alias FROM tag_names WHERE folded = ?1",
        [folded],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .optional()
}

/// Refuses `folded` when a tag other than `except` has it as a name or alias; `given` is
/// the text as the request gave it.
fn refuse_taken(
    tx: &Connection,
    folded: &str,
    except: Option<TagId>,
    given: &str,
) -> Result<(), Error> {
    match holder_of(tx, folded)? {
        Some((holder, name, alias)) if Some(holder) != except.map(|tag| tag.0) => {
            Err(taken(tx, holder, name, alias, given)?)
        }
        _ => Ok(()),
    }
}

/// Makes a tag named `name` under `parent`, or at the root.
pub fn create(
    tx: &Transaction<'_>,
    name: &str,
    parent: Option<TagId>,
    now: i64,
) -> Result<TagId, Error> {
    let given = name;
    let name = valid_name(name)?;
    if let Some(parent) = parent
        && !exists(tx, parent)?
    {
        return Err(Error::Invalid("the parent is no tag".into()));
    }
    refuse_taken(tx, &fold(&name), None, given)?;
    tx.execute(
        "INSERT INTO tags (parent_id, created_at) VALUES (?1, ?2)",
        params![parent.map(|tag| tag.0), now],
    )?;
    let id = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO tag_names (folded, name, tag_id, alias) VALUES (?1, ?2, ?3, 0)",
        params![fold(&name), name, id],
    )?;
    Ok(TagId(id))
}

fn aliases(connection: &Connection, id: TagId) -> rusqlite::Result<Vec<String>> {
    connection
        .prepare_cached(
            "SELECT name FROM tag_names WHERE tag_id = ?1 AND alias = 1 ORDER BY folded",
        )?
        .query_map([id.0], |row| row.get(0))?
        .collect()
}

/// How many items carry the tag or any tag beneath it, each once, among those not in the
/// Trash that `actor` sees.
fn item_count(connection: &Connection, id: TagId, actor: Actor) -> rusqlite::Result<u64> {
    let count: i64 = connection
        .prepare_cached(
            "WITH RECURSIVE sub(id) AS ( \
                 SELECT ?1 UNION SELECT tags.id FROM tags JOIN sub ON tags.parent_id = sub.id) \
             SELECT count(DISTINCT item_tags.item_id) FROM item_tags \
             JOIN items ON items.id = item_tags.item_id \
             WHERE item_tags.tag_id IN (SELECT id FROM sub) \
               AND items.trashed_at IS NULL AND items.processing = 0 \
               AND (?2 OR NOT items.sensitive)",
        )?
        .query_row(params![id.0, actor.sees_sensitive], |row| row.get(0))?;
    Ok(u64::try_from(count).unwrap_or(0))
}

/// How many pairs in `item_tags` each of `ids` has itself, not its descendants, read by
/// the key of `item_tags` whatever the items' state. A tag with none has 0.
fn own_pair_counts(
    connection: &Connection,
    ids: &[i64],
) -> rusqlite::Result<std::collections::HashMap<i64, u64>> {
    let list = serde_json::to_string(ids).expect("a list of integers is JSON");
    let mut statement = connection.prepare_cached(
        "SELECT tag_id, count(*) FROM item_tags \
         WHERE tag_id IN (SELECT value FROM json_each(?1)) GROUP BY tag_id",
    )?;
    let rows = statement.query_map([list], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
    })?;
    let mut counts: std::collections::HashMap<i64, u64> = ids.iter().map(|&id| (id, 0)).collect();
    for row in rows {
        let (id, count) = row?;
        counts.insert(id, u64::try_from(count).unwrap_or(0));
    }
    Ok(counts)
}

/// [`item_count`] of each of `ids` in one query: the subtrees of all of them are walked
/// together, and the items counted per tag asked about. A tag no item carries has 0.
fn item_counts(
    connection: &Connection,
    ids: &[i64],
    actor: Actor,
) -> rusqlite::Result<std::collections::HashMap<i64, u64>> {
    let list = serde_json::to_string(ids).expect("a list of integers is JSON");
    let mut statement = connection.prepare_cached(
        "WITH RECURSIVE sub(root, id) AS ( \
             SELECT value, value FROM json_each(?1) \
             UNION SELECT sub.root, tags.id FROM tags JOIN sub ON tags.parent_id = sub.id) \
         SELECT sub.root, count(DISTINCT item_tags.item_id) FROM sub \
         JOIN item_tags ON item_tags.tag_id = sub.id \
         JOIN items ON items.id = item_tags.item_id \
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

/// How many items carry the tag itself, among those [`item_count`] counts.
fn own_item_count(connection: &Connection, id: TagId, actor: Actor) -> rusqlite::Result<u64> {
    let count: i64 = connection
        .prepare_cached(
            "SELECT count(*) FROM item_tags JOIN items ON items.id = item_tags.item_id \
             WHERE item_tags.tag_id = ?1 \
               AND items.trashed_at IS NULL AND items.processing = 0 \
               AND (?2 OR NOT items.sensitive)",
        )?
        .query_row(params![id.0, actor.sees_sensitive], |row| row.get(0))?;
    Ok(u64::try_from(count).unwrap_or(0))
}

/// How many tags are directly beneath each of `ids`; one with none is left out.
fn child_counts(connection: &Connection, ids: &[i64]) -> rusqlite::Result<HashMap<i64, u64>> {
    let list = serde_json::to_string(ids).expect("a list of integers is JSON");
    connection
        .prepare_cached(
            "SELECT parent_id, count(*) FROM tags \
             WHERE parent_id IN (SELECT value FROM json_each(?1)) GROUP BY parent_id",
        )?
        .query_map([list], |row| {
            let count: i64 = row.get(1)?;
            Ok((row.get(0)?, u64::try_from(count).unwrap_or(0)))
        })?
        .collect()
}

fn name_of(connection: &Connection, id: TagId) -> rusqlite::Result<String> {
    connection.query_row(
        "SELECT name FROM tag_names WHERE tag_id = ?1 AND alias = 0",
        [id.0],
        |row| row.get(0),
    )
}

/// The tag's ancestors from the root, nearest last; empty at the root.
fn path_of(connection: &Connection, id: TagId) -> rusqlite::Result<Vec<TagRef>> {
    connection
        .prepare_cached(
            "WITH RECURSIVE up(id, parent_id, depth) AS ( \
                 SELECT id, parent_id, 0 FROM tags WHERE id = ?1 \
                 UNION ALL SELECT tags.id, tags.parent_id, up.depth + 1 \
                 FROM tags JOIN up ON tags.id = up.parent_id) \
             SELECT up.id, tag_names.name FROM up \
             JOIN tag_names ON tag_names.tag_id = up.id AND tag_names.alias = 0 \
             WHERE up.depth > 0 ORDER BY up.depth DESC",
        )?
        .query_map([id.0], |row| {
            Ok(TagRef {
                id: TagId(row.get(0)?),
                name: row.get(1)?,
            })
        })?
        .collect()
}

/// The tag, with its aliases, path and item count as `actor` sees it.
pub fn find(connection: &Connection, id: TagId, actor: Actor) -> Result<Option<Tag>, Error> {
    let parent: Option<Option<i64>> = connection
        .query_row("SELECT parent_id FROM tags WHERE id = ?1", [id.0], |row| {
            row.get(0)
        })
        .optional()?;
    let Some(parent) = parent else {
        return Ok(None);
    };
    let path = path_of(connection, id)?;
    Ok(Some(Tag {
        id,
        name: name_of(connection, id)?,
        aliases: aliases(connection, id)?,
        parent: parent.map(TagId),
        path,
        item_count: item_count(connection, id, actor)?,
        own_item_count: own_item_count(connection, id, actor)?,
        in_use: connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM item_tags WHERE tag_id = ?1)",
            [id.0],
            |row| row.get(0),
        )?,
        child_count: child_counts(connection, &[id.0])?
            .get(&id.0)
            .copied()
            .unwrap_or(0),
    }))
}

/// What a range of tags asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChildrenRequest {
    /// The tag whose children to list; the top-level tags if `None`.
    pub parent: Option<TagId>,
    pub offset: u32,
    /// 1 to [`MAX_LIMIT`].
    pub limit: u32,
    /// The snapshot of an earlier range of the same list.
    pub until: Option<i64>,
}

/// A range of a tag's children, or of the top-level tags, ordered by lowercase name and
/// then ID. The snapshot is the greatest tag ID among them when first read; with it,
/// tags made later are left out of the range and the total.
///
/// Run it inside one read transaction, as `Database::read` does.
pub fn children(
    connection: &Connection,
    request: &ChildrenRequest,
    actor: Actor,
) -> Result<TagRange, Error> {
    check_limit(request.limit)?;
    let parent = request.parent.map(|tag| tag.0);
    if let Some(parent) = request.parent
        && !exists(connection, parent)?
    {
        return Err(Error::NotFound);
    }
    let until = match request.until {
        Some(until) => Some(until),
        None => connection.query_row(
            "SELECT max(id) FROM tags WHERE parent_id IS ?1",
            [parent],
            |row| row.get::<_, Option<i64>>(0),
        )?,
    };
    let bound = until.unwrap_or(0);
    let total: i64 = connection.query_row(
        "SELECT count(*) FROM tags WHERE parent_id IS ?1 AND id <= ?2",
        params![parent, bound],
        |row| row.get(0),
    )?;
    let rows = connection
        .prepare(
            "SELECT tags.id, tag_names.name FROM tags \
             JOIN tag_names ON tag_names.tag_id = tags.id AND tag_names.alias = 0 \
             WHERE tags.parent_id IS ?1 AND tags.id <= ?2 \
             ORDER BY tag_names.folded, tags.id LIMIT ?3 OFFSET ?4",
        )?
        .query_map(
            params![parent, bound, request.limit, request.offset],
            |row| Ok((TagId(row.get(0)?), row.get::<_, String>(1)?)),
        )?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(TagRange {
        total: u64::try_from(total).unwrap_or(0),
        offset: request.offset,
        until,
        tags: summaries(connection, rows, actor)?,
    })
}

/// The tags of a list, with neither path nor matched alias, in the order given.
fn summaries(
    connection: &Connection,
    rows: Vec<(TagId, String)>,
    actor: Actor,
) -> rusqlite::Result<Vec<TagSummary>> {
    let ids: Vec<i64> = rows.iter().map(|(id, _)| id.0).collect();
    let counts = item_counts(connection, &ids, actor)?;
    let children = child_counts(connection, &ids)?;
    rows.into_iter()
        .map(|(id, name)| {
            Ok(TagSummary {
                id,
                name,
                aliases: aliases(connection, id)?,
                item_count: counts[&id.0],
                child_count: children.get(&id.0).copied().unwrap_or(0),
                path: Vec::new(),
                alias: None,
            })
        })
        .collect()
}

/// A range of the tags, anywhere in the tree, with a name or alias that matches `text`
/// as [`suggestions`] match it, ordered by folded name and then ID, each with its path,
/// and the best alias that matched when the name did not. The snapshot is as
/// [`children`]'s, over the matches. Blank text, and marks alone, is an empty range.
///
/// Run it inside one read transaction, as `Database::read` does.
pub fn text_range(
    connection: &Connection,
    text: &str,
    offset: u32,
    limit: u32,
    until: Option<i64>,
    actor: Actor,
) -> Result<TagRange, Error> {
    check_limit(limit)?;
    let found = match typed(text)? {
        Some(typed) => matches(connection, &typed)?,
        None => BTreeMap::new(),
    };
    // The IDs are the map's keys, in order.
    let until = until.or_else(|| found.keys().next_back().copied());
    let mut found: Vec<(i64, Match)> = found
        .into_iter()
        .filter(|(id, _)| until.is_some_and(|until| *id <= until))
        .collect();
    found.sort_by(|a, b| (&a.1.canonical, a.0).cmp(&(&b.1.canonical, b.0)));
    let total = found.len() as u64;
    let mut rows = Vec::new();
    let mut aliases = Vec::new();
    for (id, found) in found.into_iter().skip(offset as usize).take(limit as usize) {
        let id = TagId(id);
        rows.push((id, name_of(connection, id)?));
        aliases.push((!found.by_name).then_some(found.shown));
    }
    let mut tags = summaries(connection, rows, actor)?;
    for (tag, alias) in tags.iter_mut().zip(aliases) {
        tag.path = path_of(connection, tag.id)?;
        tag.alias = alias;
    }
    Ok(TagRange {
        total,
        offset,
        until,
        tags,
    })
}

fn check_limit(limit: u32) -> Result<(), Error> {
    if limit == 0 || limit > MAX_LIMIT {
        return Err(Error::Invalid(format!("limit is from 1 to {MAX_LIMIT}")));
    }
    Ok(())
}

/// How well a name or alias matches the typed text; the lesser is the better. Compared as
/// a tuple: an exact name first, then a start of the name or alias before the start of a
/// later word, then a name before an alias, then a match that holds with its accents.
type Rank = (bool, bool, bool, bool);

/// Whether `c` is part of a word: alphanumeric, or a combining mark (general category M),
/// which folding can leave on its own, as the dot of "İ" lowercased.
fn in_word(c: char) -> bool {
    c.is_alphanumeric() || is_mark(c)
}

/// Whether `folded` starts, accents aside, with `base_text` at its beginning, or at the
/// start of a word: after a character that is not part of a word ([`in_word`]). `typed`
/// is the text with its accents. Answers the rank's second part, whether it is a later
/// word, and whether the match fails with the accents, of the best such start.
fn word_match(folded: &str, base_text: &str, typed: &str) -> Option<(bool, bool)> {
    let mut previous: Option<char> = None;
    let mut best: Option<(bool, bool)> = None;
    for (at, c) in folded.char_indices() {
        let starts_word = previous.is_none_or(|p| !in_word(p));
        if starts_word && base(&folded[at..]).starts_with(base_text) {
            // With the accents typed: no mark follows that the text does not have.
            let accented = folded[at..]
                .strip_prefix(typed)
                .is_some_and(|rest| !rest.starts_with(is_mark));
            let found = (previous.is_some(), !accented);
            if best.is_none_or(|best| found < best) {
                best = Some(found);
            }
        }
        previous = Some(c);
    }
    best
}

/// A name as it is folded, but not trimmed: what a run of a shown name is compared as.
fn fold_run(run: &str) -> String {
    loose(&run.to_uppercase().to_lowercase())
}

/// A folded text as matching reads it: a final sigma `ς`, which folding gives a sigma
/// that ends a word, is read as `σ`, so that a prefix ending in one matches.
fn loose(folded: &str) -> String {
    folded.replace('ς', "σ")
}

/// The run of `shown` that the folded `text`, without accents, matched, in bytes: from the
/// start of a word, the shortest run that folds to the text accents aside, with the marks
/// that follow it, or when none does (folding changed the length, as "ß" and "ss") the
/// rest of the word.
fn matched_run(shown: &str, text: &str) -> MatchedRun {
    let mut previous: Option<char> = None;
    for (start, c) in shown.char_indices() {
        let starts_word = previous.is_none_or(|p| !in_word(p));
        previous = Some(c);
        if !starts_word || !base(&fold_run(&shown[start..])).starts_with(text) {
            continue;
        }
        let rest = &shown[start..];
        let ends = rest
            .char_indices()
            .map(|(at, c)| at + c.len_utf8())
            .collect::<Vec<_>>();
        let end = ends
            .iter()
            .copied()
            .find(|&end| base(&fold_run(&rest[..end])) == text)
            .map(|end| {
                let marks = rest[end..].find(|c| !is_mark(c));
                marks.map_or(rest.len(), |marks| end + marks)
            })
            .unwrap_or_else(|| {
                rest.char_indices()
                    .find(|&(at, c)| at > 0 && !in_word(c))
                    .map_or(rest.len(), |(at, _)| at)
            });
        return run(start, start + end);
    }
    run(0, shown.len())
}

fn run(start: usize, end: usize) -> MatchedRun {
    MatchedRun {
        start: u32::try_from(start).unwrap_or(u32::MAX),
        end: u32::try_from(end).unwrap_or(u32::MAX),
    }
}

/// The text typed, as matching reads it: folded, and that without its accents.
struct Typed {
    folded: String,
    base: String,
}

/// `text` as matching reads it; `None` for blank text and marks alone, which match
/// nothing.
fn typed(text: &str) -> Result<Option<Typed>, Error> {
    if text.trim().chars().count() > MAX_NAME_CHARS {
        return Err(Error::Invalid(format!(
            "text is at most {MAX_NAME_CHARS} characters"
        )));
    }
    let folded = loose(&fold(text));
    let base = base(&folded).into_owned();
    Ok((!base.is_empty()).then_some(Typed { folded, base }))
}

/// How one tag matches the text.
struct Match {
    /// Its folded name.
    canonical: String,
    /// Its best row: the rank, the name or alias, and whether it is an alias.
    rank: Rank,
    shown: String,
    alias: bool,
    /// Whether its name matched, whatever its best row is.
    by_name: bool,
}

/// The tags whose name or an alias, or any word in one, starts with the text, ignoring
/// case and accents, by ID: what suggestions and a text range both match.
fn matches(connection: &Connection, typed: &Typed) -> rusqlite::Result<BTreeMap<i64, Match>> {
    let mut best: BTreeMap<i64, Match> = BTreeMap::new();
    let mut statement = connection.prepare_cached(
        "SELECT names.tag_id, names.folded, names.name, names.alias, canonical.folded \
         FROM tag_names AS names \
         JOIN tag_names AS canonical ON canonical.tag_id = names.tag_id AND canonical.alias = 0 \
         WHERE instr(hoard_base(names.folded), ?1) > 0",
    )?;
    let rows = statement.query_map([&typed.base], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, bool>(3)?,
            row.get::<_, String>(4)?,
        ))
    })?;
    for row in rows {
        let (id, folded, name, alias, canonical) = row?;
        let folded = loose(&folded);
        let Some((later, unaccented)) = word_match(&folded, &typed.base, &typed.folded) else {
            continue;
        };
        let exact = !alias && base(&folded) == typed.base;
        let rank = (!exact, later, alias, unaccented);
        let found = best.entry(id).or_insert_with(|| Match {
            canonical,
            rank,
            shown: name.clone(),
            alias,
            by_name: false,
        });
        found.by_name |= !alias;
        if rank < found.rank {
            found.rank = rank;
            found.shown = name;
            found.alias = alias;
        }
    }
    Ok(best)
}

/// The tags whose name or an alias, or any word in one, starts with `text`, ignoring case
/// and accents, best first: an exact name, then a name or alias starting with the text,
/// then one with a later word that does, a name before an alias at each, and at each of
/// those a match that holds with the accents typed before one that does not; then by the pairs the tag
/// has itself (`item_tags`, whatever its items' state), descending, and the folded name. One entry per tag, by its best match; at most `limit`.
/// Blank text, and marks alone, answer nothing.
pub fn suggestions(
    connection: &Connection,
    text: &str,
    limit: u32,
    actor: Actor,
) -> Result<Vec<TagSuggestion>, Error> {
    if limit == 0 || limit > MAX_SUGGESTIONS {
        return Err(Error::Invalid(format!(
            "limit is from 1 to {MAX_SUGGESTIONS}"
        )));
    }
    let Some(typed) = typed(text)? else {
        return Ok(Vec::new());
    };
    let mut ranked: Vec<(i64, String, Rank, String, bool)> = matches(connection, &typed)?
        .into_iter()
        .map(|(id, found)| (id, found.canonical, found.rank, found.shown, found.alias))
        .collect();
    // Ties on the match go to the tag carrying more items itself, counted from its own
    // pairs by key (no read of `items`: the Trash, readiness and sensitivity are not
    // looked at), so only the candidates of the ranks that fit in `limit` are counted.
    ranked.sort_by(|a, b| (a.2, &a.1, a.0).cmp(&(b.2, &b.1, b.0)));
    let cut = ranked
        .get(limit as usize - 1)
        .map(|last| last.2)
        .unwrap_or((true, true, true, true));
    ranked.retain(|candidate| candidate.2 <= cut);
    let own = own_pair_counts(
        connection,
        &ranked
            .iter()
            .map(|candidate| candidate.0)
            .collect::<Vec<_>>(),
    )?;
    ranked.sort_by(|a, b| {
        a.2.cmp(&b.2)
            .then(own[&b.0].cmp(&own[&a.0]))
            .then_with(|| a.1.cmp(&b.1))
            .then(a.0.cmp(&b.0))
    });
    ranked.truncate(limit as usize);
    // The item counts shown are those a tag's tile shows, read for the tags answered.
    let counts = item_counts(
        connection,
        &ranked
            .iter()
            .map(|candidate| candidate.0)
            .collect::<Vec<_>>(),
        actor,
    )?;
    let counted: Vec<(i64, String, Rank, String, bool, u64)> = ranked
        .into_iter()
        .map(|(id, canonical, rank, name, alias)| (id, canonical, rank, name, alias, counts[&id]))
        .collect();
    let mut answer = Vec::with_capacity(counted.len());
    for (id, _, _, shown, alias, item_count) in counted {
        let id = TagId(id);
        let name = if alias {
            name_of(connection, id)?
        } else {
            shown.clone()
        };
        let parent = connection
            .query_row(
                "SELECT parent.id, parent_name.name FROM tags \
                 JOIN tags AS parent ON parent.id = tags.parent_id \
                 JOIN tag_names AS parent_name \
                   ON parent_name.tag_id = parent.id AND parent_name.alias = 0 \
                 WHERE tags.id = ?1",
                [id.0],
                |row| {
                    Ok(TagRef {
                        id: TagId(row.get(0)?),
                        name: row.get(1)?,
                    })
                },
            )
            .optional()?;
        answer.push(TagSuggestion {
            id,
            name,
            alias: alias.then(|| shown.clone()),
            parent,
            item_count,
            matched: matched_run(&shown, &typed.base),
        });
    }
    Ok(answer)
}

/// Applies `change` to the tag: aliases removed, then the name, then aliases added, then
/// the move. Smart collections' queries follow a changed name or a removed alias; answers
/// whether any was rewritten. The caller's transaction makes it all or none.
pub fn change(tx: &Transaction<'_>, id: TagId, change: &TagChange) -> Result<bool, Error> {
    if !exists(tx, id)? {
        return Err(Error::NotFound);
    }
    let renames = change.name.is_some() || !change.remove_aliases.is_empty();
    let named = if renames {
        names::named(tx)?
    } else {
        Vec::new()
    };
    for alias in &change.remove_aliases {
        tx.execute(
            "DELETE FROM tag_names WHERE folded = ?1 AND tag_id = ?2 AND alias = 1",
            params![fold(alias), id.0],
        )?;
    }
    if let Some(new_name) = &change.name {
        rename(tx, id, new_name)?;
    }
    for given in &change.add_aliases {
        let alias = valid_name(given)?;
        let folded = fold(&alias);
        refuse_taken(tx, &folded, Some(id), given)?;
        tx.execute(
            "INSERT INTO tag_names (folded, name, tag_id, alias) VALUES (?1, ?2, ?3, 1) \
             ON CONFLICT (folded) DO NOTHING",
            params![folded, alias, id.0],
        )?;
    }
    if let Some(parent) = change.parent {
        if let Some(parent) = parent {
            if !exists(tx, parent)? {
                return Err(Error::Invalid("the parent is no tag".into()));
            }
            let beneath: bool = tx.query_row(
                "WITH RECURSIVE sub(id) AS ( \
                     SELECT ?1 UNION SELECT tags.id FROM tags JOIN sub ON tags.parent_id = sub.id) \
                 SELECT EXISTS (SELECT 1 FROM sub WHERE id = ?2)",
                params![id.0, parent.0],
                |row| row.get(0),
            )?;
            if beneath {
                return Err(Error::Invalid(
                    "a tag cannot be moved under itself or a tag beneath it".into(),
                ));
            }
        }
        tx.execute(
            "UPDATE tags SET parent_id = ?2 WHERE id = ?1",
            params![id.0, parent.map(|tag| tag.0)],
        )?;
    }
    Ok(names::follow(tx, named)?)
}

fn rename(tx: &Transaction<'_>, id: TagId, new_name: &str) -> Result<(), Error> {
    let name = valid_name(new_name)?;
    let folded = fold(&name);
    match holder_of(tx, &folded)? {
        Some((holder, held, alias)) if holder != id.0 => {
            Err(taken(tx, holder, held, alias, new_name)?)
        }
        // One of its own aliases: the alias becomes the name, and the old name goes.
        Some((_, _, true)) => {
            tx.execute(
                "DELETE FROM tag_names WHERE tag_id = ?1 AND alias = 0",
                [id.0],
            )?;
            tx.execute(
                "UPDATE tag_names SET alias = 0, name = ?2 WHERE folded = ?1",
                params![folded, name],
            )?;
            Ok(())
        }
        // Its own name, perhaps in another case.
        Some((_, _, false)) => {
            tx.execute(
                "UPDATE tag_names SET name = ?2 WHERE folded = ?1",
                params![folded, name],
            )?;
            Ok(())
        }
        None => {
            tx.execute(
                "UPDATE tag_names SET folded = ?2, name = ?3 WHERE tag_id = ?1 AND alias = 0",
                params![id.0, folded, name],
            )?;
            Ok(())
        }
    }
}

/// The parent of every tag.
type Tree = HashMap<i64, Option<i64>>;

fn tree(connection: &Connection) -> rusqlite::Result<Tree> {
    connection
        .prepare_cached("SELECT id, parent_id FROM tags")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

/// The nearest ancestor of `id` that is not among `named`, or `None` for the root. What
/// it finds of the ancestors it passes is kept in `found`, so that a long chain is walked
/// once.
fn surviving(tree: &Tree, named: &HashSet<i64>, found: &mut Tree, id: i64) -> Option<i64> {
    let mut passed = vec![id];
    let mut next = tree[&id];
    while let Some(at) = next.filter(|at| named.contains(at)) {
        if let Some(known) = found.get(&at) {
            next = *known;
            break;
        }
        passed.push(at);
        next = tree[&at];
    }
    found.extend(passed.into_iter().map(|at| (at, next)));
    next
}

/// Whether an ancestor of `id` is among `named`; `found` as for [`surviving`].
fn beneath_named(
    tree: &Tree,
    named: &HashSet<i64>,
    found: &mut HashMap<i64, bool>,
    id: i64,
) -> bool {
    let mut passed = vec![id];
    let mut next = tree[&id];
    let beneath = loop {
        let Some(at) = next else { break false };
        if named.contains(&at) {
            break true;
        }
        if let Some(known) = found.get(&at) {
            break *known;
        }
        passed.push(at);
        next = tree[&at];
    };
    found.extend(passed.into_iter().map(|at| (at, beneath)));
    beneath
}

fn check_count(count: usize) -> Result<(), Error> {
    if count > SELECTION_IDS {
        return Err(Error::Invalid(format!("at most {SELECTION_IDS} tags")));
    }
    Ok(())
}

/// Carries out a move of several tags, or the `restore` of one, all or none; answers
/// where each tag was whose parent changed. The caller's transaction makes it all or none.
pub fn arrange(tx: &Transaction<'_>, request: &TagsMove) -> Result<Vec<TagPlace>, Error> {
    let tree;
    let mut changes: Vec<(i64, Option<i64>)> = Vec::new();
    match request {
        TagsMove {
            tags: Some(tags),
            parent: Some(parent),
            restore: None,
        } => {
            check_count(tags.len())?;
            tree = self::tree(tx)?;
            let parent = parent.map(|tag| tag.0);
            let mut named = HashSet::new();
            let ordered: Vec<i64> = tags
                .iter()
                .map(|tag| tag.0)
                .filter(|id| named.insert(*id))
                .collect();
            if ordered
                .iter()
                .chain(&parent)
                .any(|id| !tree.contains_key(id))
            {
                return Err(Error::NotFound);
            }
            let mut found = HashMap::new();
            changes.extend(
                ordered
                    .into_iter()
                    .filter(|id| !beneath_named(&tree, &named, &mut found, *id))
                    .filter(|id| tree[id] != parent)
                    .map(|id| (id, parent)),
            );
        }
        TagsMove {
            tags: None,
            parent: None,
            restore: Some(places),
        } => {
            check_count(places.len())?;
            let mut named = HashSet::new();
            if !places.iter().all(|place| named.insert(place.id)) {
                return Err(Error::Invalid("a tag is named twice in `restore`".into()));
            }
            tree = self::tree(tx)?;
            for place in places {
                let parent = place.parent.map(|tag| tag.0);
                if !tree.contains_key(&place.id.0)
                    || parent.is_some_and(|parent| !tree.contains_key(&parent))
                {
                    return Err(Error::NotFound);
                }
                if tree[&place.id.0] != parent {
                    changes.push((place.id.0, parent));
                }
            }
        }
        _ => {
            return Err(Error::Invalid(
                "either `tags` and `parent`, or `restore` alone".into(),
            ));
        }
    }

    // Only a changed parent can close a circle, in the tree as the whole request leaves
    // it. Those found to reach the root are not walked again.
    let new: Tree = changes.iter().copied().collect();
    let mut clear = HashSet::new();
    for (id, _) in &changes {
        let mut walked = HashSet::new();
        let mut next = Some(*id);
        while let Some(at) = next.filter(|at| !clear.contains(at)) {
            if !walked.insert(at) {
                return Err(Error::Invalid(
                    "a tag cannot be moved under itself or a tag beneath it".into(),
                ));
            }
            next = *new.get(&at).unwrap_or_else(|| &tree[&at]);
        }
        clear.extend(walked);
    }

    let mut put = tx.prepare("UPDATE tags SET parent_id = ?2 WHERE id = ?1")?;
    let mut was = Vec::with_capacity(changes.len());
    for (id, parent) in changes {
        put.execute(params![id, parent])?;
        was.push(TagPlace {
            id: TagId(id),
            parent: tree[&id].map(TagId),
        });
    }
    Ok(was)
}

/// Merges each tag named into `into`, in one write. An item that carries one, seen by the
/// caller or not, carries `into` instead: its pair with `into` stays when it has one, and
/// is otherwise the earliest of those merged. The names of the tags merged become aliases
/// of `into`, so that a query that uses one finds what `into` does, and their children its
/// children. Answers the items whose pairs changed, or `None` when no tag is named.
pub fn merge(
    tx: &Transaction<'_>,
    request: &TagsMerge,
    actor: Actor,
) -> Result<Option<Changed>, Error> {
    check_count(request.tags.len())?;
    let tree = tree(tx)?;
    let into = request.into.0;
    let named: HashSet<i64> = request.tags.iter().map(|tag| tag.0).collect();
    if named.iter().chain([&into]).any(|id| !tree.contains_key(id)) {
        return Err(Error::NotFound);
    }
    if named.contains(&into) || beneath_named(&tree, &named, &mut HashMap::new(), into) {
        return Err(Error::Invalid(
            "a tag cannot be merged into itself or a tag beneath it".into(),
        ));
    }
    if named.is_empty() {
        return Ok(None);
    }

    let list = serde_json::to_string(&named).expect("a set of integers is JSON");
    let carrying = Resolved {
        condition: "items.id IN (SELECT item_id FROM item_tags \
                    WHERE tag_id IN (SELECT value FROM json_each(?1)))"
            .into(),
        parameters: vec![list.clone().into()],
    };
    let edited = Edited::of(tx, carrying, actor, 0, |_| "TRUE".into())?;
    // The first pair written for an item is the one it keeps. They go item by item, as the
    // index of pairs by item has them: by date alone, 100,000 took 2 s longer.
    tx.execute(
        "INSERT INTO item_tags (tag_id, item_id, added_at, added_by) \
         SELECT ?2, item_id, added_at, added_by FROM item_tags \
         WHERE tag_id IN (SELECT value FROM json_each(?1)) \
         ORDER BY item_id, added_at, tag_id \
         ON CONFLICT DO NOTHING",
        params![list, into],
    )?;
    tx.execute(
        "UPDATE tag_names SET tag_id = ?2, alias = 1 \
         WHERE tag_id IN (SELECT value FROM json_each(?1))",
        params![list, into],
    )?;
    // The tags merged are among the children moved, so that none is left holding another,
    // which `tags.parent_id` would not let go.
    tx.execute(
        "UPDATE tags SET parent_id = ?2 \
         WHERE parent_id IN (SELECT value FROM json_each(?1))",
        params![list, into],
    )?;
    // What is left of their pairs goes with them.
    tx.execute(
        "DELETE FROM tags WHERE id IN (SELECT value FROM json_each(?1))",
        [list],
    )?;
    Ok(Some(edited.changed(|_| String::new())?))
}

/// Deletes each tag named, in one write: it is removed from every item, and its children
/// go to its nearest ancestor that is not deleted, or the root. Items' changed dates
/// stay. An ID that is no tag is passed over. Answers the items that lost a tag, none of
/// them written, or `None` when no tag was deleted.
pub fn delete_many(
    tx: &Transaction<'_>,
    request: &TagsDelete,
    actor: Actor,
) -> Result<Option<Changed>, Error> {
    check_count(request.tags.len())?;
    let tree = tree(tx)?;
    let mut named = HashSet::new();
    let ordered: Vec<i64> = request
        .tags
        .iter()
        .map(|tag| tag.0)
        .filter(|id| tree.contains_key(id) && named.insert(*id))
        .collect();
    if ordered.is_empty() {
        return Ok(None);
    }

    let list = serde_json::to_string(&ordered).expect("a list of integers is JSON");
    let mut carried = tx.prepare(
        "SELECT id, inbox, sensitive, trashed_at, processing FROM items WHERE id IN \
             (SELECT item_id FROM item_tags \
              WHERE tag_id IN (SELECT value FROM json_each(?1)))",
    )?;
    let carried = carried
        .query_map([list], |row| {
            let state = items::State {
                inbox: row.get(1)?,
                sensitive: row.get(2)?,
                trashed_at: row.get(3)?,
                processing: row.get(4)?,
            };
            Ok((ItemId::from_bytes(row.get(0)?), state))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    if request.if_unused {
        let children = tree
            .iter()
            .filter(|(id, parent)| {
                !named.contains(id) && parent.is_some_and(|parent| named.contains(&parent))
            })
            .count() as u64;
        if children > 0 || !carried.is_empty() {
            let items = carried
                .iter()
                .filter(|(_, state)| {
                    state.trashed_at.is_none()
                        && !state.processing
                        && (actor.sees_sensitive || !state.sensitive)
                })
                .count();
            return Err(Error::InUse(TagsInUse {
                items: items as u64,
                more: items < carried.len(),
                children,
            }));
        }
    }

    // No named tag is left holding another, which `tags.parent_id` would not let go.
    let mut lift = tx.prepare("UPDATE tags SET parent_id = ?2 WHERE parent_id = ?1")?;
    let mut found = Tree::new();
    for id in &ordered {
        lift.execute(params![id, surviving(&tree, &named, &mut found, *id)])?;
    }
    // A tag's names and its item pairs go with it.
    let mut delete = tx.prepare("DELETE FROM tags WHERE id = ?1")?;
    for id in &ordered {
        delete.execute([id])?;
    }

    let mut changed = Changed::new(0);
    for (item, state) in &carried {
        changed.add(*item, state, state);
    }
    Ok(Some(changed))
}

/// Deletes the tag as [`delete_many`] does; no such tag is `NotFound`.
pub fn delete(tx: &Transaction<'_>, id: TagId, actor: Actor) -> Result<Changed, Error> {
    let request = TagsDelete {
        tags: vec![id],
        if_unused: false,
    };
    delete_many(tx, &request, actor)?.ok_or(Error::NotFound)
}

/// The tags an item carries itself, ordered by lowercase name.
pub fn of_item(connection: &Connection, item: ItemId) -> rusqlite::Result<Vec<TagRef>> {
    connection
        .prepare_cached(
            "SELECT item_tags.tag_id, tag_names.name FROM item_tags \
             JOIN tag_names ON tag_names.tag_id = item_tags.tag_id AND tag_names.alias = 0 \
             WHERE item_tags.item_id = ?1 ORDER BY tag_names.folded, item_tags.tag_id",
        )?
        .query_map([item.as_bytes().as_slice()], |row| {
            Ok(TagRef {
                id: TagId(row.get(0)?),
                name: row.get(1)?,
            })
        })?
        .collect()
}

/// The tags an item carries itself, each with its path, ordered by lowercase name.
pub fn of_item_with_paths(
    connection: &Connection,
    item: ItemId,
) -> rusqlite::Result<Vec<hoard_api::ItemTag>> {
    with_paths(connection, of_item(connection, item)?)
}

fn with_paths(
    connection: &Connection,
    tags: Vec<TagRef>,
) -> rusqlite::Result<Vec<hoard_api::ItemTag>> {
    tags.into_iter()
        .map(|tag| {
            Ok(hoard_api::ItemTag {
                path: path_of(connection, tag.id)?,
                id: tag.id,
                name: tag.name,
            })
        })
        .collect()
}

/// The tag `choice` names, made at the root when it is a name no tag has and `may_create`,
/// and whether it was made. An ID of no tag is `NotFound`.
fn choose(
    tx: &Transaction<'_>,
    choice: &TagChoice,
    may_create: bool,
    now: i64,
) -> Result<(TagId, bool), Error> {
    match choice {
        TagChoice::Id(id) if exists(tx, *id)? => Ok((*id, false)),
        TagChoice::Id(_) => Err(Error::NotFound),
        TagChoice::Name(name) => {
            let name = valid_name(name)?;
            match resolve(tx, &name)? {
                Some(id) => Ok((id, false)),
                None if may_create => Ok((create(tx, &name, None, now)?, true)),
                None => Err(Error::Forbidden(
                    "making a tag needs the capability to create tags",
                )),
            }
        }
    }
}

/// Gives the tag `choice` names to every item of the selection that does not carry it
/// itself. Answers what that changed, the tag, and whether it was made.
pub fn add_over(
    tx: &Transaction<'_>,
    selection: Resolved,
    choice: &TagChoice,
    actor: Actor,
    may_create: bool,
) -> Result<(Changed, TagRef, bool), Error> {
    let (id, made) = choose(tx, choice, may_create, crate::accounts::now())?;
    let edited = Edited::of(tx, selection, actor, SELECTION_IDS, |parameters| {
        format!("NOT {}", carried_itself(id, parameters))
    })?;
    tx.execute(
        "INSERT INTO item_tags (tag_id, item_id, added_at, added_by) \
         SELECT ?1, id, ?2, ?3 FROM temp.edited",
        params![id.0, edited.at, actor.user],
    )?;
    let changed = edited.changed(|_| String::new())?;
    let name = name_of(tx, id)?;
    Ok((changed, TagRef { id, name }, made))
}

/// Takes the tag off every item of the selection that carries it itself.
pub fn remove_over(
    tx: &Transaction<'_>,
    selection: Resolved,
    id: TagId,
    actor: Actor,
) -> Result<Changed, Error> {
    if !exists(tx, id)? {
        return Err(Error::NotFound);
    }
    let edited = Edited::of(tx, selection, actor, SELECTION_IDS, |parameters| {
        carried_itself(id, parameters)
    })?;
    tx.execute(
        "DELETE FROM item_tags WHERE tag_id = ?1 AND item_id IN (SELECT id FROM temp.edited)",
        [id.0],
    )?;
    Ok(edited.changed(|_| String::new())?)
}

/// SQL that is true when the row of `items` carries the tag itself.
fn carried_itself(id: TagId, parameters: &mut Vec<Value>) -> String {
    let id = bind(parameters, id.0.into());
    format!(
        "EXISTS (SELECT 1 FROM item_tags \
         WHERE item_tags.tag_id = {id} AND item_tags.item_id = items.id)"
    )
}

/// The tags every one of the `count` items of `selected` carries itself, each with its
/// path, by lowercase name. `selected` is a `WITH` clause that makes the table of that
/// name, binding `parameters`, and `first` one of its items, whose tags are the only ones it
/// can be.
pub(crate) fn on_all(
    connection: &Connection,
    selected: &str,
    parameters: &[Value],
    count: i64,
    first: ItemId,
) -> rusqlite::Result<Vec<hoard_api::ItemTag>> {
    let mut tags = of_item(connection, first)?;
    if tags.is_empty() {
        return Ok(vec![]);
    }
    let mut parameters = parameters.to_vec();
    let first = bind(&mut parameters, Value::Blob(first.as_bytes().to_vec()));
    let count = bind(&mut parameters, count.into());
    let on_all: BTreeSet<i64> = connection
        .prepare(&format!(
            "{selected} SELECT item_tags.tag_id \
             FROM selected CROSS JOIN item_tags ON item_tags.item_id = selected.id \
             WHERE item_tags.tag_id IN (SELECT tag_id FROM item_tags WHERE item_id = {first}) \
             GROUP BY item_tags.tag_id HAVING count(*) = {count}"
        ))?
        .query_map(params_from_iter(&parameters), |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    tags.retain(|tag| on_all.contains(&tag.id.0));
    with_paths(connection, tags)
}

/// Applies `add` then `remove` to the item's tags, making tags for unknown names when
/// `may_create`; answers whether the item's tags changed. When they did, the item's
/// changed date and changed by are set.
///
/// The item must be one `actor` sees. The caller's transaction makes it all or none.
pub fn change_item(
    tx: &Transaction<'_>,
    item: ItemId,
    change: &ItemTagsChange,
    actor: Actor,
    may_create: bool,
) -> Result<bool, Error> {
    Ok(change_item_noting(tx, item, change, actor, may_create)?.0)
}

/// As [`change_item`], and also answers whether it made a tag: the tag tree changed,
/// which the event streams are told whether or not the item's tags did.
pub fn change_item_noting(
    tx: &Transaction<'_>,
    item: ItemId,
    change: &ItemTagsChange,
    actor: Actor,
    may_create: bool,
) -> Result<(bool, bool), Error> {
    let mut made = false;
    let now = crate::accounts::now();
    if items::state(tx, item, actor)?.is_none() {
        return Err(Error::NoSuchItem);
    }
    let key = item.as_bytes().as_slice();
    let before: BTreeSet<i64> = of_item(tx, item)?.into_iter().map(|tag| tag.id.0).collect();

    let mut wanted = Vec::new();
    for choice in &change.add {
        let (id, made_now) =
            choose(tx, choice, may_create, now).map_err(|error| match (error, choice) {
                (Error::NotFound, TagChoice::Id(id)) => Error::Invalid(format!("no tag {id}")),
                (error, _) => error,
            })?;
        made |= made_now;
        if !wanted.contains(&id) {
            wanted.push(id);
        }
    }
    for id in wanted {
        tx.execute(
            "INSERT INTO item_tags (tag_id, item_id, added_at, added_by) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (tag_id, item_id) DO NOTHING",
            params![id.0, key, now, actor.user],
        )?;
    }
    for id in &change.remove {
        tx.execute(
            "DELETE FROM item_tags WHERE tag_id = ?1 AND item_id = ?2",
            params![id.0, key],
        )?;
    }

    let after: BTreeSet<i64> = of_item(tx, item)?.into_iter().map(|tag| tag.id.0).collect();
    let changed = before != after;
    if changed {
        tx.execute(
            "UPDATE items SET changed_at = ?2, changed_by = ?3 WHERE id = ?1",
            params![key, now, actor.user],
        )?;
    }
    Ok((changed, made))
}

#[cfg(test)]
mod tests {
    use hoard_api::Kind;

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

    #[test]
    fn a_combining_mark_is_part_of_the_word_it_follows() {
        let dotted = fold("\u{130}stanbul");
        assert_eq!(word_match(&dotted, "stanbul", "stanbul"), None);
        assert_eq!(
            word_match(&dotted, "ist", &fold("\u{130}st")),
            Some((false, false))
        );
        assert_eq!(word_match(&dotted, "ist", "ist"), Some((false, true)));
        let decomposed = "poke\u{301}mon";
        assert_eq!(word_match(decomposed, "mon", "mon"), None);
        assert_eq!(word_match("a-b", "b", "b"), Some((true, false)));
        // The run of "ist" on "İstanbul" is the İ and "st".
        assert_eq!(matched_run("\u{130}stanbul", "ist"), run(0, 4));
        // A mark that follows the last letter is part of its run.
        assert_eq!(matched_run("q\u{301}a", "q"), run(0, 3));
    }

    fn tag(connection: &mut Connection, name: &str, parent: Option<TagId>) -> TagId {
        let tx = connection.transaction().unwrap();
        let id = create(&tx, name, parent, 1).unwrap();
        tx.commit().unwrap();
        id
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

    fn tagged(connection: &mut Connection, item: ItemId, tags: &[TagId]) {
        let tx = connection.transaction().unwrap();
        let change = ItemTagsChange {
            add: tags.iter().map(|id| TagChoice::Id(*id)).collect(),
            remove: vec![],
        };
        change_item(&tx, item, &change, SEES, false).unwrap();
        tx.commit().unwrap();
    }

    fn patch(connection: &mut Connection, id: TagId, change: &TagChange) -> Result<(), Error> {
        let tx = connection.transaction().unwrap();
        self::change(&tx, id, change)?;
        tx.commit().unwrap();
        Ok(())
    }

    /// The items among `items` that match `tag` through [`carries_sql`].
    fn matching(connection: &Connection, tag: TagId) -> Vec<ItemId> {
        let sql = format!(
            "SELECT id FROM items WHERE {} ORDER BY id",
            carries_sql("items.id", "?1")
        );
        connection
            .prepare(&sql)
            .unwrap()
            .query_map([tag.0], |row| {
                let bytes: Vec<u8> = row.get(0)?;
                Ok(ItemId::from_bytes(bytes.try_into().unwrap()))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    /// Runs [`add_named`] with `keywords` on `item`.
    fn add_keywords(connection: &mut Connection, item: ItemId, keywords: &[&str]) -> usize {
        let keywords: Vec<String> = keywords.iter().map(|text| (*text).to_owned()).collect();
        let tx = connection.transaction().unwrap();
        let added = add_named(&tx, item, &keywords).unwrap();
        tx.commit().unwrap();
        added
    }

    fn carried(connection: &Connection, item: ItemId) -> Vec<TagId> {
        let mut ids: Vec<TagId> = of_item(connection, item)
            .unwrap()
            .into_iter()
            .map(|tag| tag.id)
            .collect();
        ids.sort_by_key(|id| id.0);
        ids
    }

    #[test]
    fn a_keyword_that_is_no_tag_or_no_name_is_ignored_and_no_tag_is_made() {
        let mut db = new_database();
        let cats = tag(&mut db, "Cats", None);
        let a = item(&mut db, 1);
        let long = "x".repeat(MAX_NAME_CHARS + 1);
        let gone = tag(&mut db, "Gone", None);
        let tx = db.transaction().unwrap();
        delete(&tx, gone, SEES).unwrap();
        tx.commit().unwrap();
        let keywords = ["Dogs", "  ", &long, "Ca\tts", "Gone", "Cats|", "cats"];
        assert_eq!(add_keywords(&mut db, a, &keywords), 1);
        assert_eq!(carried(&db, a), [cats]);
        let tags: i64 = db
            .query_row("SELECT count(*) FROM tags", [], |row| row.get(0))
            .unwrap();
        assert_eq!(tags, 1);
    }

    #[test]
    fn a_keyword_written_as_a_path_is_looked_up_whole_then_by_its_last_name() {
        let mut db = new_database();
        let heron = tag(&mut db, "Heron", None);
        let path = tag(&mut db, "Animals|Birds|Heron", None);
        let a = item(&mut db, 1);
        assert_eq!(add_keywords(&mut db, a, &["Animals|Birds|Heron"]), 1);
        assert_eq!(carried(&db, a), [path]);
        assert_eq!(add_keywords(&mut db, a, &["Places|Zoo| HERON "]), 1);
        assert_eq!(carried(&db, a), [heron, path]);
        // Also when the whole is no name: over-long, or a control character before it.
        let long = format!("{}|Heron", "x".repeat(MAX_NAME_CHARS));
        for (seed, keyword) in [(3, long.as_str()), (4, "Ani\tmals|Heron")] {
            let c = item(&mut db, seed);
            assert_eq!(add_keywords(&mut db, c, &[keyword]), 1, "{keyword:?}");
            assert_eq!(carried(&db, c), [heron]);
        }
        // Only the last name, and none of those before it.
        let b = item(&mut db, 2);
        assert_eq!(add_keywords(&mut db, b, &["Heron|Grey"]), 0);
    }

    #[test]
    fn a_parent_and_its_child_both_tag_and_two_keywords_of_one_tag_tag_once() {
        let mut db = new_database();
        let animals = tag(&mut db, "Animals", None);
        let heron = tag(&mut db, "Heron", Some(animals));
        patch(
            &mut db,
            heron,
            &TagChange {
                add_aliases: vec!["Ardea".into()],
                ..TagChange::default()
            },
        )
        .unwrap();
        let a = item(&mut db, 1);
        assert_eq!(add_keywords(&mut db, a, &["heron", "Ardea", "animals"]), 2);
        assert_eq!(carried(&db, a), [animals, heron]);
    }

    #[test]
    fn a_keywords_pair_is_the_adders_and_the_items_row_stays() {
        let mut db = new_database();
        tag(&mut db, "Cats", None);
        let a = item(&mut db, 1);
        // Another than the owner added it, and another changed it.
        db.execute_batch(
            "INSERT INTO users (id, name, role, created_at) VALUES (2, 'Bo', 'editor', 0); \
             UPDATE items SET added_by = 2, changed_at = 5;",
        )
        .unwrap();
        add_keywords(&mut db, a, &["Cats"]);
        let pair: i64 = db
            .query_row("SELECT added_by FROM item_tags", [], |row| row.get(0))
            .unwrap();
        assert_eq!(pair, 2);
        let row: (i64, i64) = db
            .query_row("SELECT changed_at, changed_by FROM items", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(row, (5, 1));
    }

    #[test]
    fn the_surviving_ancestor_is_the_nearest_one_not_named() {
        let tree = Tree::from([
            (1, None),
            (2, Some(1)),
            (3, Some(2)),
            (4, Some(3)),
            (5, None),
            (6, Some(5)),
        ]);
        let named = HashSet::from([2, 3, 5]);
        let mut found = Tree::new();
        for (id, survivor) in [
            (4, Some(1)),
            (3, Some(1)),
            (2, Some(1)),
            (6, None),
            (5, None),
        ] {
            assert_eq!(surviving(&tree, &named, &mut found, id), survivor, "{id}");
        }
    }

    #[test]
    fn a_restore_swaps_two_tags() {
        let mut db = new_database();
        let a = tag(&mut db, "A", None);
        let b = tag(&mut db, "B", Some(a));
        let tx = db.transaction().unwrap();
        let place = |id, parent| TagPlace { id, parent };
        let swap = TagsMove {
            restore: Some(vec![place(a, Some(b)), place(b, None)]),
            ..TagsMove::default()
        };
        assert_eq!(
            arrange(&tx, &swap).unwrap(),
            [place(a, None), place(b, Some(a))]
        );
        tx.commit().unwrap();
        assert_eq!(find(&db, a, SEES).unwrap().unwrap().parent, Some(b));
        assert_eq!(find(&db, b, SEES).unwrap().unwrap().parent, None);
    }

    #[test]
    fn a_merge_keeps_the_pair_there_is_or_the_earliest_and_the_lower_tags_of_a_tie() {
        let mut db = new_database();
        let into = tag(&mut db, "into", None);
        let a = tag(&mut db, "a", None);
        let b = tag(&mut db, "b", Some(a));
        let had = item(&mut db, 1);
        let earliest = item(&mut db, 2);
        let tie = item(&mut db, 3);
        for (item, tag, at, by) in [
            (had, into, 9, None),
            (had, a, 1, Some(1)),
            (earliest, a, 5, None),
            (earliest, b, 4, Some(1)),
            (tie, b, 7, None),
            (tie, a, 7, Some(1)),
        ] {
            db.execute(
                "INSERT INTO item_tags (item_id, tag_id, added_at, added_by) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![item.as_bytes().as_slice(), tag.0, at, by],
            )
            .unwrap();
        }

        let tx = db.transaction().unwrap();
        let request = TagsMerge {
            tags: vec![b, a],
            into,
        };
        let changed = merge(&tx, &request, BLIND).unwrap().unwrap();
        tx.commit().unwrap();
        assert_eq!(changed.count, 3);
        for (item, expected) in [
            (had, (9, None)),
            (earliest, (4, Some(1))),
            (tie, (7, Some(1))),
        ] {
            let pair: (i64, i64, Option<i64>) = db
                .query_row(
                    "SELECT tag_id, added_at, added_by FROM item_tags WHERE item_id = ?1",
                    [item.as_bytes().as_slice()],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .unwrap();
            assert_eq!(pair, (into.0, expected.0, expected.1));
        }
        let left: i64 = db
            .query_row("SELECT count(*) FROM item_tags", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 3);
    }

    #[test]
    fn a_text_range_gives_no_alias_to_a_tag_whose_name_matches() {
        let mut db = new_database();
        let big = tag(&mut db, "Big cat", None);
        let dog = tag(&mut db, "Dog", None);
        for (id, aliases) in [(big, vec!["cat"]), (dog, vec!["big catfish", "catnip"])] {
            let change = TagChange {
                add_aliases: aliases.into_iter().map(String::from).collect(),
                ..TagChange::default()
            };
            patch(&mut db, id, &change).unwrap();
        }
        let range = text_range(&db, "cat", 0, 10, None, SEES).unwrap();
        let found: Vec<_> = range
            .tags
            .iter()
            .map(|tag| (tag.id, tag.alias.as_deref()))
            .collect();
        assert_eq!(found, [(big, None), (dog, Some("catnip"))]);
    }

    #[test]
    fn names_and_aliases_share_one_namespace_compared_without_case() {
        let mut db = new_database();
        let cats = tag(&mut db, "Cats", None);
        patch(
            &mut db,
            cats,
            &TagChange {
                add_aliases: vec!["Felines".into()],
                ..TagChange::default()
            },
        )
        .unwrap();
        assert_eq!(resolve(&db, "cats").unwrap(), Some(cats));
        assert_eq!(resolve(&db, " FELINES ").unwrap(), Some(cats));
        assert_eq!(resolve(&db, "dogs").unwrap(), None);
        let tx = db.transaction().unwrap();
        for taken in ["CATS", "felines", " cats "] {
            let result = create(&tx, taken, None, 1);
            assert!(matches!(result, Err(Error::NameTaken(_))), "{taken}");
        }
        tx.rollback().unwrap();
        let dogs = tag(&mut db, "Dogs", None);
        for change in [
            TagChange {
                name: Some("felines".into()),
                ..TagChange::default()
            },
            TagChange {
                add_aliases: vec!["CATS".into()],
                ..TagChange::default()
            },
        ] {
            assert!(matches!(
                patch(&mut db, dogs, &change),
                Err(Error::NameTaken(_))
            ));
        }
    }

    #[test]
    fn an_item_carrying_a_grandchild_matches_every_ancestor_and_not_a_sibling() {
        let mut db = new_database();
        let animals = tag(&mut db, "Animals", None);
        let cats = tag(&mut db, "Cats", Some(animals));
        let kittens = tag(&mut db, "Kittens", Some(cats));
        let dogs = tag(&mut db, "Dogs", Some(animals));
        let a = item(&mut db, 1);
        let b = item(&mut db, 2);
        tagged(&mut db, a, &[kittens]);
        tagged(&mut db, b, &[dogs]);
        assert_eq!(matching(&db, kittens), [a]);
        assert_eq!(matching(&db, cats), [a]);
        let mut both = vec![a, b];
        both.sort();
        assert_eq!(matching(&db, animals), both);
        assert_eq!(matching(&db, dogs), [b]);
    }

    #[test]
    fn after_a_move_the_new_ancestors_match_and_the_old_ones_do_not() {
        let mut db = new_database();
        let animals = tag(&mut db, "Animals", None);
        let things = tag(&mut db, "Things", None);
        let cats = tag(&mut db, "Cats", Some(animals));
        let a = item(&mut db, 1);
        tagged(&mut db, a, &[cats]);
        assert_eq!(matching(&db, animals), [a]);
        assert!(matching(&db, things).is_empty());
        patch(
            &mut db,
            cats,
            &TagChange {
                parent: Some(Some(things)),
                ..TagChange::default()
            },
        )
        .unwrap();
        assert!(matching(&db, animals).is_empty());
        assert_eq!(matching(&db, things), [a]);
        // To the root, it implies nothing.
        patch(
            &mut db,
            cats,
            &TagChange {
                parent: Some(None),
                ..TagChange::default()
            },
        )
        .unwrap();
        assert!(matching(&db, things).is_empty());
        assert_eq!(find(&db, cats, SEES).unwrap().unwrap().parent, None);
    }

    #[test]
    fn a_move_under_itself_or_beneath_or_to_no_tag_is_refused() {
        let mut db = new_database();
        let a = tag(&mut db, "A", None);
        let b = tag(&mut db, "B", Some(a));
        let c = tag(&mut db, "C", Some(b));
        for (id, parent) in [(a, a), (a, c), (a, b), (b, c), (a, TagId(999))] {
            let result = patch(
                &mut db,
                id,
                &TagChange {
                    parent: Some(Some(parent)),
                    ..TagChange::default()
                },
            );
            assert!(
                matches!(result, Err(Error::Invalid(_))),
                "{id:?} {parent:?}"
            );
        }
        assert!(matches!(
            patch(&mut db, TagId(999), &TagChange::default()),
            Err(Error::NotFound)
        ));
        assert_eq!(find(&db, c, SEES).unwrap().unwrap().parent, Some(b));
    }

    #[test]
    fn renaming_to_an_own_alias_makes_it_the_name_and_a_failure_changes_nothing() {
        let mut db = new_database();
        let cats = tag(&mut db, "Cats", None);
        tag(&mut db, "Dogs", None);
        patch(
            &mut db,
            cats,
            &TagChange {
                add_aliases: vec!["Felines".into(), "Kitties".into()],
                ..TagChange::default()
            },
        )
        .unwrap();
        patch(
            &mut db,
            cats,
            &TagChange {
                name: Some("felines".into()),
                ..TagChange::default()
            },
        )
        .unwrap();
        let found = find(&db, cats, SEES).unwrap().unwrap();
        assert_eq!(
            (found.name.as_str(), found.aliases),
            ("felines", vec!["Kitties".to_owned()])
        );
        assert_eq!(resolve(&db, "cats").unwrap(), None);
        // Another case of its own name changes the spelling.
        patch(
            &mut db,
            cats,
            &TagChange {
                name: Some("Felines".into()),
                ..TagChange::default()
            },
        )
        .unwrap();
        assert_eq!(find(&db, cats, SEES).unwrap().unwrap().name, "Felines");
        // A change with one bad part applies none of it.
        let result = patch(
            &mut db,
            cats,
            &TagChange {
                name: Some("Moggies".into()),
                add_aliases: vec!["dogs".into()],
                ..TagChange::default()
            },
        );
        assert!(matches!(result, Err(Error::NameTaken(_))));
        assert_eq!(find(&db, cats, SEES).unwrap().unwrap().name, "Felines");
    }

    #[test]
    fn adding_an_alias_it_has_or_its_name_and_removing_one_it_lacks_change_nothing() {
        let mut db = new_database();
        let cats = tag(&mut db, "Cats", None);
        let change = TagChange {
            add_aliases: vec!["Felines".into(), "felines".into(), "CATS".into()],
            remove_aliases: vec!["nothing".into(), "Cats".into()],
            ..TagChange::default()
        };
        patch(&mut db, cats, &change).unwrap();
        patch(&mut db, cats, &change).unwrap();
        let found = find(&db, cats, SEES).unwrap().unwrap();
        assert_eq!(
            (found.name.as_str(), found.aliases),
            ("Cats", vec!["Felines".to_owned()])
        );
        patch(
            &mut db,
            cats,
            &TagChange {
                remove_aliases: vec!["FELINES".into()],
                ..TagChange::default()
            },
        )
        .unwrap();
        assert!(find(&db, cats, SEES).unwrap().unwrap().aliases.is_empty());
    }

    #[test]
    fn deleting_moves_the_children_up_and_removes_the_tag_from_items() {
        let mut db = new_database();
        let a = tag(&mut db, "A", None);
        let b = tag(&mut db, "B", Some(a));
        let c = tag(&mut db, "C", Some(b));
        let d = tag(&mut db, "D", Some(b));
        let x = item(&mut db, 1);
        tagged(&mut db, x, &[b, c]);
        db.execute("UPDATE items SET changed_at = 5", []).unwrap();
        let tx = db.transaction().unwrap();
        delete(&tx, b, SEES).unwrap();
        tx.commit().unwrap();
        assert!(find(&db, b, SEES).unwrap().is_none());
        for child in [c, d] {
            assert_eq!(find(&db, child, SEES).unwrap().unwrap().parent, Some(a));
        }
        assert_eq!(
            of_item(&db, x)
                .unwrap()
                .iter()
                .map(|t| t.id)
                .collect::<Vec<_>>(),
            [c]
        );
        assert_eq!(resolve(&db, "b").unwrap(), None);
        let changed: i64 = db
            .query_row("SELECT changed_at FROM items", [], |row| row.get(0))
            .unwrap();
        assert_eq!(changed, 5);
        // A root tag's children go to the root.
        let tx = db.transaction().unwrap();
        delete(&tx, a, SEES).unwrap();
        tx.commit().unwrap();
        assert_eq!(find(&db, c, SEES).unwrap().unwrap().parent, None);
        let tx = db.transaction().unwrap();
        assert!(matches!(delete(&tx, a, SEES), Err(Error::NotFound)));
    }

    #[test]
    fn a_tag_id_is_not_given_again() {
        let mut db = new_database();
        let a = tag(&mut db, "A", None);
        let tx = db.transaction().unwrap();
        delete(&tx, a, SEES).unwrap();
        tx.commit().unwrap();
        let b = tag(&mut db, "B", None);
        assert!(b > a);
    }

    #[test]
    fn counts_leave_out_trashed_and_unseen_items_and_count_each_item_once() {
        let mut db = new_database();
        let animals = tag(&mut db, "Animals", None);
        let cats = tag(&mut db, "Cats", Some(animals));
        let both = item(&mut db, 1);
        let plain = item(&mut db, 2);
        let trashed = item(&mut db, 3);
        let sensitive = item(&mut db, 4);
        tagged(&mut db, both, &[animals, cats]);
        tagged(&mut db, plain, &[cats]);
        tagged(&mut db, trashed, &[cats]);
        tagged(&mut db, sensitive, &[animals]);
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
        let count = |tag, actor| find(&db, tag, actor).unwrap().unwrap().item_count;
        assert_eq!((count(animals, SEES), count(cats, SEES)), (3, 2));
        assert_eq!((count(animals, BLIND), count(cats, BLIND)), (2, 2));
    }

    /// The batch counts equal each tag's own `item_count`, for a caller who sees
    /// sensitive items and one who does not, over trashed, processing and sensitive
    /// items and a nested subtree.
    #[test]
    fn counts_of_a_batch_equal_the_counts_one_by_one() {
        let mut db = new_database();
        let animals = tag(&mut db, "Animals", None);
        let cats = tag(&mut db, "Cats", Some(animals));
        let kittens = tag(&mut db, "Kittens", Some(cats));
        let dogs = tag(&mut db, "Dogs", Some(animals));
        let empty = tag(&mut db, "Empty", None);
        let items: Vec<ItemId> = (1..=8).map(|seed| item(&mut db, seed)).collect();
        tagged(&mut db, items[0], &[animals, cats]);
        tagged(&mut db, items[1], &[kittens]);
        tagged(&mut db, items[2], &[kittens, cats]);
        tagged(&mut db, items[3], &[dogs]);
        tagged(&mut db, items[4], &[dogs, kittens]);
        tagged(&mut db, items[5], &[cats]);
        tagged(&mut db, items[6], &[animals]);
        for (position, column) in [
            (2, "trashed_at = 9"),
            (4, "sensitive = 1"),
            (5, "processing = 1"),
        ] {
            db.execute(
                &format!("UPDATE items SET {column} WHERE id = ?1"),
                [items[position].as_bytes().as_slice()],
            )
            .unwrap();
        }
        let all = [animals, cats, kittens, dogs, empty];
        let ids: Vec<i64> = all.iter().map(|tag| tag.0).collect();
        for actor in [SEES, BLIND] {
            let batch = item_counts(&db, &ids, actor).unwrap();
            for tag in all {
                assert_eq!(
                    batch[&tag.0],
                    item_count(&db, tag, actor).unwrap(),
                    "{tag:?} {actor:?}"
                );
            }
            // A subset is counted the same as within the whole.
            let some = item_counts(&db, &[cats.0, empty.0], actor).unwrap();
            assert_eq!(some[&cats.0], batch[&cats.0]);
            assert_eq!(some[&empty.0], 0);
        }
        assert_eq!(item_count(&db, animals, SEES).unwrap(), 5);
    }

    /// With a limit of 2, one exact match and three tied starts: the own pairs decide
    /// which tied tag is answered.
    #[test]
    fn own_pairs_decide_which_tied_suggestion_fits_the_limit() {
        let mut db = new_database();
        let exact = tag(&mut db, "Bird", None);
        let few = tag(&mut db, "Birdie", None);
        let most = tag(&mut db, "Birdy", None);
        let middle = tag(&mut db, "Birdzone", None);
        let items: Vec<ItemId> = (1..=3).map(|seed| item(&mut db, seed)).collect();
        tagged(&mut db, items[0], &[few, most, middle]);
        tagged(&mut db, items[1], &[most, middle]);
        tagged(&mut db, items[2], &[most]);
        let found = suggestions(&db, "bird", 2, SEES).unwrap();
        assert_eq!(
            found.iter().map(|s| s.id).collect::<Vec<_>>(),
            [exact, most]
        );
        let found = suggestions(&db, "bird", 3, SEES).unwrap();
        assert_eq!(
            found.iter().map(|s| s.id).collect::<Vec<_>>(),
            [exact, most, middle]
        );
    }

    /// A scope's tag condition reads the tag's pairs by key and looks the items up.
    #[test]
    fn a_tags_scope_reads_its_pairs_by_key() {
        let db = new_database();
        let sql = format!(
            "EXPLAIN QUERY PLAN SELECT id FROM items WHERE {}",
            carries_sql("items.id", "?1")
        );
        let plan: Vec<String> = db
            .prepare(&sql)
            .unwrap()
            .query_map([1], |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            plan.iter().any(|line| line.starts_with("SEARCH item_tags")),
            "{plan:?}"
        );
        assert!(
            !plan.iter().any(|line| line.starts_with("SCAN items")),
            "{plan:?}"
        );
    }

    /// Ties on the match go by the pairs a tag has itself, whatever state their items are
    /// in, and the count shown is the filtered one.
    #[test]
    fn suggestions_tied_on_the_match_go_by_the_tags_own_pairs() {
        let mut db = new_database();
        let few = tag(&mut db, "Bird a", None);
        let many = tag(&mut db, "Bird b", None);
        let child = tag(&mut db, "Bird c", Some(many));
        let one = item(&mut db, 1);
        let two = item(&mut db, 2);
        let three = item(&mut db, 3);
        tagged(&mut db, one, &[few]);
        tagged(&mut db, two, &[many]);
        tagged(&mut db, three, &[many, child]);
        db.execute(
            "UPDATE items SET trashed_at = 9 WHERE id != ?1",
            [one.as_bytes().as_slice()],
        )
        .unwrap();
        let found = suggestions(&db, "bird", 8, SEES).unwrap();
        // "Bird b" has two pairs of its own though both its items are trashed.
        assert_eq!(
            found
                .iter()
                .map(|s| (s.id, s.item_count))
                .collect::<Vec<_>>(),
            [(many, 0), (few, 1), (child, 0)]
        );
    }

    #[test]
    fn a_tag_has_its_path_from_the_root() {
        let mut db = new_database();
        let a = tag(&mut db, "A", None);
        let b = tag(&mut db, "B", Some(a));
        let c = tag(&mut db, "C", Some(b));
        let found = find(&db, c, SEES).unwrap().unwrap();
        let path: Vec<_> = found
            .path
            .iter()
            .map(|step| (step.id, step.name.as_str()))
            .collect();
        assert_eq!(path, [(a, "A"), (b, "B")]);
        assert!(find(&db, a, SEES).unwrap().unwrap().path.is_empty());
    }

    fn ask(parent: Option<TagId>, offset: u32, limit: u32, until: Option<i64>) -> ChildrenRequest {
        ChildrenRequest {
            parent,
            offset,
            limit,
            until,
        }
    }

    fn names(range: &TagRange) -> Vec<&str> {
        range.tags.iter().map(|tag| tag.name.as_str()).collect()
    }

    #[test]
    fn children_are_by_lowercase_name_with_a_snapshot_that_leaves_out_later_tags() {
        let mut db = new_database();
        tag(&mut db, "banana", None);
        tag(&mut db, "Apple", None);
        let cherry = tag(&mut db, "cherry", None);
        let under = tag(&mut db, "inner", Some(cherry));
        let first = children(&db, &ask(None, 0, 2, None), SEES).unwrap();
        assert_eq!((names(&first), first.total), (vec!["Apple", "banana"], 3));
        assert_eq!(first.until, Some(cherry.0));
        tag(&mut db, "Avocado", None);
        let later = children(&db, &ask(None, 2, 5, first.until), SEES).unwrap();
        assert_eq!((names(&later), later.total), (vec!["cherry"], 3));
        let reload = children(&db, &ask(None, 0, 10, None), SEES).unwrap();
        assert_eq!(names(&reload), ["Apple", "Avocado", "banana", "cherry"]);
        let inner = children(&db, &ask(Some(cherry), 0, 10, None), SEES).unwrap();
        assert_eq!((names(&inner), inner.until), (vec!["inner"], Some(under.0)));
        let none = children(&db, &ask(Some(under), 0, 10, None), SEES).unwrap();
        assert_eq!((none.total, none.until), (0, None));
        assert!(matches!(
            children(&db, &ask(Some(TagId(999)), 0, 10, None), SEES),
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
    fn tagging_adds_and_removes_pairs_and_changes_nothing_when_nothing_differs() {
        let mut db = new_database();
        let cats = tag(&mut db, "Cats", None);
        let dogs = tag(&mut db, "Dogs", None);
        let x = item(&mut db, 1);
        db.execute("UPDATE items SET changed_at = 5, changed_by = NULL", [])
            .unwrap();
        let apply = |db: &mut Connection, change: &ItemTagsChange, may_create: bool| {
            let tx = db.transaction().unwrap();
            let changed = change_item(&tx, x, change, SEES, may_create);
            if changed.is_ok() {
                tx.commit().unwrap();
            }
            changed
        };
        let add = |choices: Vec<TagChoice>| ItemTagsChange {
            add: choices,
            remove: vec![],
        };
        // A name matches an alias, ignoring case; the same tag twice counts once.
        let changed = apply(
            &mut db,
            &add(vec![
                TagChoice::Id(cats),
                TagChoice::Name("CATS".into()),
                TagChoice::Name("Birds".into()),
            ]),
            true,
        )
        .unwrap();
        assert!(changed);
        let names: Vec<_> = of_item(&db, x)
            .unwrap()
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, ["Birds", "Cats"]);
        let (at, by): (i64, i64) = db
            .query_row("SELECT changed_at, changed_by FROM items", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert!(at > 5);
        assert_eq!(by, 1);
        // Again: nothing differs, the pair is as it was, the date does not move.
        db.execute("UPDATE items SET changed_at = 5, changed_by = NULL", [])
            .unwrap();
        db.execute("UPDATE item_tags SET added_at = 7, added_by = NULL", [])
            .unwrap();
        let again = ItemTagsChange {
            add: vec![TagChoice::Id(cats)],
            remove: vec![dogs, TagId(999)],
        };
        assert!(!apply(&mut db, &again, true).unwrap());
        let (at, by): (i64, Option<i64>) = db
            .query_row("SELECT changed_at, changed_by FROM items", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!((at, by), (5, None));
        let pair: (i64, Option<i64>) = db
            .query_row(
                "SELECT added_at, added_by FROM item_tags WHERE tag_id = ?1",
                [cats.0],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(pair, (7, None));
        // Removing.
        let remove = ItemTagsChange {
            add: vec![],
            remove: vec![cats],
        };
        assert!(apply(&mut db, &remove, false).unwrap());
        assert_eq!(of_item(&db, x).unwrap().len(), 1);
        // A new pair records who and when.
        assert!(apply(&mut db, &add(vec![TagChoice::Id(dogs)]), false).unwrap());
        let by: Option<i64> = db
            .query_row(
                "SELECT added_by FROM item_tags WHERE tag_id = ?1",
                [dogs.0],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(by, Some(1));
    }

    #[test]
    fn a_name_without_a_tag_needs_permission_to_make_one_and_a_bad_choice_applies_nothing() {
        let mut db = new_database();
        let cats = tag(&mut db, "Cats", None);
        let x = item(&mut db, 1);
        let change = ItemTagsChange {
            add: vec![TagChoice::Id(cats), TagChoice::Name("Birds".into())],
            remove: vec![],
        };
        let tx = db.transaction().unwrap();
        let result = change_item(&tx, x, &change, SEES, false);
        assert!(matches!(result, Err(Error::Forbidden(_))));
        drop(tx);
        assert!(of_item(&db, x).unwrap().is_empty());
        assert_eq!(resolve(&db, "birds").unwrap(), None);
        for bad in [TagChoice::Id(TagId(999)), TagChoice::Name(" ".into())] {
            let tx = db.transaction().unwrap();
            let change = ItemTagsChange {
                add: vec![bad],
                remove: vec![],
            };
            assert!(matches!(
                change_item(&tx, x, &change, SEES, true),
                Err(Error::Invalid(_))
            ));
        }
        let tx = db.transaction().unwrap();
        let missing = ItemId::new_v7(1, [0; 10]);
        assert!(matches!(
            change_item(&tx, missing, &ItemTagsChange::default(), SEES, true),
            Err(Error::NoSuchItem)
        ));
    }

    #[test]
    fn an_item_the_actor_does_not_see_is_not_found() {
        let mut db = new_database();
        let x = item(&mut db, 1);
        db.execute("UPDATE items SET sensitive = 1", []).unwrap();
        let tx = db.transaction().unwrap();
        assert!(matches!(
            change_item(&tx, x, &ItemTagsChange::default(), BLIND, true),
            Err(Error::NoSuchItem)
        ));
    }

    /// No role edits without the capability to create tags, so this is checked here and
    /// not through the API.
    #[test]
    fn a_name_no_tag_has_is_refused_over_a_selection_to_who_may_not_create_tags() {
        let mut db = new_database();
        let cats = tag(&mut db, "Cats", None);
        let a = item(&mut db, 1);
        let tx = db.transaction().unwrap();
        let add = |name: &str| {
            let of = hoard_api::Selection::Items(vec![a]);
            let selection = items::selection::resolve(&tx, &of, SEES, true).unwrap();
            add_over(&tx, selection, &TagChoice::Name(name.into()), SEES, false)
        };
        assert!(matches!(add("Dogs"), Err(Error::Forbidden(_))));
        assert_eq!(resolve(&tx, "Dogs").unwrap(), None);
        assert_eq!(of_item(&tx, a).unwrap(), []);
        let (changed, given, made) = add("cats").unwrap();
        assert_eq!((changed.count, given.id, made), (1, cats, false));
    }
}
